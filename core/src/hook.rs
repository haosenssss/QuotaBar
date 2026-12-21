use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::clock;
use crate::store::Store;

const PRIVATE_DIR_MODE: u32 = 0o700;
const PRIVATE_FILE_MODE: u32 = 0o600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HookState {
    Installed,
    NotInstalled,
    Changed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HookStatus {
    pub state: HookState,
    pub settings_found: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HookRecord {
    command: String,
    previous_status_line: Option<Value>,
    backup_file: Option<String>,
    installed_bytes: Option<String>,
}

pub fn settings_path(home: &Path) -> PathBuf {
    home.join(".gemini/antigravity-cli/settings.json")
}

pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub fn build_command(exe: &Path, original: Option<&str>) -> String {
    let p = shell_quote(&exe.to_string_lossy());
    match original {
        Some(o) => {
            let q_o = shell_quote(o);
            format!("if [ -x {p} ]; then {p} capture agy --then {q_o}; else /bin/sh -c {q_o}; fi")
        }
        None => format!("if [ -x {p} ]; then {p} capture agy; else cat >/dev/null; fi"),
    }
}

pub fn status(home: &Path, state_dir: &Path) -> io::Result<HookStatus> {
    let link = settings_path(home);
    let Some(target) = resolve_existing(&link)? else {
        return Ok(HookStatus {
            state: HookState::NotInstalled,
            settings_found: false,
        });
    };
    let map = read_settings_map(&target)?;
    let current_cmd = current_command(&map);
    let record = read_record(state_dir)?;

    let state = match (record, current_cmd) {
        (Some(rec), Some(cmd)) if cmd == rec.command => HookState::Installed,
        (Some(_), _) => HookState::Changed,
        (None, _) => HookState::NotInstalled,
    };
    Ok(HookStatus {
        state,
        settings_found: true,
    })
}

struct LoadedSettings {
    target: PathBuf,
    original_bytes: Option<Vec<u8>>,
    mode: u32,
    map: Map<String, Value>,
}

pub fn install(home: &Path, state_dir: &Path, exe: &Path) -> io::Result<HookStatus> {
    let LoadedSettings {
        target,
        original_bytes,
        mode,
        mut map,
    } = load_or_init_settings(home)?;
    let record = read_record(state_dir)?;
    if let Some(rec) = &record
        && current_command(&map) == Some(rec.command.as_str())
    {
        let current = original_bytes.as_deref().unwrap_or_default();
        return reinstall_if_moved(&target, mode, current, &mut map, rec, state_dir, exe);
    }

    // Open store quietly so state_dir permissions are never needlessly touched.
    let _ = Store::open(state_dir.to_path_buf())?;
    let backup_file = match &original_bytes {
        Some(bytes) => Some(write_backup(state_dir, bytes)?),
        None => None,
    };
    let previous = map.get("statusLine").cloned();
    let cmd = build_command(exe, original_command(previous.as_ref()));
    map.insert(
        "statusLine".to_string(),
        build_status_line(previous.as_ref(), &cmd),
    );

    let trailing_nl = original_bytes.as_deref().is_none_or(|b| b.ends_with(b"\n"));
    let new_text = format_json(&map, trailing_nl)?;
    // The record comes first: without it the original could not be restored.
    write_record(
        state_dir,
        &HookRecord {
            command: cmd,
            previous_status_line: previous,
            backup_file,
            installed_bytes: Some(new_text.clone()),
        },
    )?;
    write_atomic(&target, new_text.as_bytes(), mode)?;

    Ok(HookStatus {
        state: HookState::Installed,
        settings_found: true,
    })
}

fn load_or_init_settings(home: &Path) -> io::Result<LoadedSettings> {
    let link = settings_path(home);
    match resolve_existing(&link)? {
        Some(target) => {
            let bytes = fs::read(&target)?;
            let mode = fs::metadata(&target)?.permissions().mode() & 0o777;
            let map = parse_settings_map(&bytes)?;
            Ok(LoadedSettings {
                target,
                original_bytes: Some(bytes),
                mode,
                map,
            })
        }
        None => {
            if let Some(parent) = link.parent() {
                fs::create_dir_all(parent)?;
            }
            Ok(LoadedSettings {
                target: link,
                original_bytes: None,
                mode: PRIVATE_FILE_MODE,
                map: Map::new(),
            })
        }
    }
}

pub fn remove(home: &Path, state_dir: &Path) -> io::Result<HookStatus> {
    let link = settings_path(home);
    let Some(target) = resolve_existing(&link)? else {
        return Ok(HookStatus {
            state: HookState::NotInstalled,
            settings_found: false,
        });
    };
    let current_bytes = fs::read(&target)?;
    let mode = fs::metadata(&target)?.permissions().mode() & 0o777;
    let mut map = parse_settings_map(&current_bytes)?;

    let Some(record) = read_record(state_dir)? else {
        return Ok(HookStatus {
            state: HookState::NotInstalled,
            settings_found: true,
        });
    };
    if current_command(&map) != Some(record.command.as_str()) {
        return Ok(HookStatus {
            state: HookState::Changed,
            settings_found: true,
        });
    }

    restore_settings(&target, mode, &current_bytes, &mut map, &record, state_dir)?;
    let _ = fs::remove_file(record_path(state_dir));
    Ok(HookStatus {
        state: HookState::NotInstalled,
        settings_found: true,
    })
}

fn reinstall_if_moved(
    target: &Path,
    mode: u32,
    current_bytes: &[u8],
    map: &mut Map<String, Value>,
    rec: &HookRecord,
    state_dir: &Path,
    exe: &Path,
) -> io::Result<HookStatus> {
    let new_cmd = build_command(exe, original_command(rec.previous_status_line.as_ref()));
    if new_cmd == rec.command {
        return Ok(HookStatus {
            state: HookState::Installed,
            settings_found: true,
        });
    }
    map.insert(
        "statusLine".to_string(),
        build_status_line(rec.previous_status_line.as_ref(), &new_cmd),
    );
    let new_text = format_json(map, current_bytes.ends_with(b"\n"))?;
    // Other settings changed since: restoring the backup would undo those edits.
    let is_untouched = rec.installed_bytes.as_deref().map(str::as_bytes) == Some(current_bytes);
    write_record(
        state_dir,
        &HookRecord {
            command: new_cmd,
            previous_status_line: rec.previous_status_line.clone(),
            backup_file: rec.backup_file.clone(),
            installed_bytes: is_untouched.then(|| new_text.clone()),
        },
    )?;
    write_atomic(target, new_text.as_bytes(), mode)?;
    Ok(HookStatus {
        state: HookState::Installed,
        settings_found: true,
    })
}

fn restore_settings(
    target: &Path,
    mode: u32,
    current_bytes: &[u8],
    map: &mut Map<String, Value>,
    record: &HookRecord,
    state_dir: &Path,
) -> io::Result<()> {
    // Restore the exact backup bytes when nothing else changed so formatting matches byte-for-byte.
    if let (Some(installed), Some(backup_name)) = (&record.installed_bytes, &record.backup_file)
        && current_bytes == installed.as_bytes()
    {
        let backup_path = state_dir.join("backups").join(backup_name);
        if let Ok(backup_bytes) = fs::read(backup_path) {
            return write_atomic(target, &backup_bytes, mode);
        }
    }

    match &record.previous_status_line {
        Some(prev) => {
            map.insert("statusLine".to_string(), prev.clone());
        }
        None => {
            map.shift_remove("statusLine");
        }
    }
    let text = format_json(map, current_bytes.ends_with(b"\n"))?;
    write_atomic(target, text.as_bytes(), mode)
}

fn build_status_line(previous: Option<&Value>, cmd: &str) -> Value {
    if original_command(previous).is_some()
        && let Some(Value::Object(map)) = previous
    {
        let mut next = map.clone();
        next.insert("command".to_string(), Value::String(cmd.to_string()));
        return Value::Object(next);
    }
    let mut map = Map::new();
    map.insert("type".to_string(), Value::String("command".to_string()));
    map.insert("command".to_string(), Value::String(cmd.to_string()));
    map.insert("enabled".to_string(), Value::Bool(true));
    map.insert("stack_with_default".to_string(), Value::Bool(true));
    Value::Object(map)
}

/// The command to keep running. One that is switched off stays off.
fn original_command(val: Option<&Value>) -> Option<&str> {
    let status_line = val?.as_object()?;
    if status_line.get("enabled") == Some(&Value::Bool(false)) {
        return None;
    }
    status_line
        .get("command")?
        .as_str()
        .filter(|s| !s.trim().is_empty())
}

fn current_command(map: &Map<String, Value>) -> Option<&str> {
    map.get("statusLine")?.as_object()?.get("command")?.as_str()
}

fn resolve_existing(link: &Path) -> io::Result<Option<PathBuf>> {
    match fs::canonicalize(link) {
        Ok(p) => Ok(Some(p)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn read_settings_map(path: &Path) -> io::Result<Map<String, Value>> {
    let bytes = fs::read(path)?;
    parse_settings_map(&bytes)
}

fn parse_settings_map(bytes: &[u8]) -> io::Result<Map<String, Value>> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?;
    match value {
        Value::Object(map) => Ok(map),
        _ => Err(io::Error::new(
            ErrorKind::InvalidData,
            "settings.json root is not an object",
        )),
    }
}

fn format_json(map: &Map<String, Value>, trailing_newline: bool) -> io::Result<String> {
    let mut s =
        serde_json::to_string_pretty(&Value::Object(map.clone())).map_err(io::Error::other)?;
    if trailing_newline {
        s.push('\n');
    }
    Ok(s)
}

fn record_path(state_dir: &Path) -> PathBuf {
    state_dir.join("hook.json")
}

fn read_record(state_dir: &Path) -> io::Result<Option<HookRecord>> {
    match fs::read(record_path(state_dir)) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| io::Error::new(ErrorKind::InvalidData, e)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn write_record(state_dir: &Path, record: &HookRecord) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(record).map_err(io::Error::other)?;
    write_atomic(&record_path(state_dir), &bytes, PRIVATE_FILE_MODE)
}

fn write_backup(state_dir: &Path, bytes: &[u8]) -> io::Result<String> {
    let dir = state_dir.join("backups");
    fs::create_dir_all(&dir)?;
    if fs::metadata(&dir)?.permissions().mode() & 0o777 != PRIVATE_DIR_MODE {
        fs::set_permissions(&dir, fs::Permissions::from_mode(PRIVATE_DIR_MODE))?;
    }
    let name = format!("agy-settings-{}.json", clock::now_unix());
    write_atomic(&dir.join(&name), bytes, PRIVATE_FILE_MODE)?;
    Ok(name)
}

fn write_atomic(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = parent.join(format!(".{file_name}.tmp-{}", std::process::id()));
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(mode)
        .open(&tmp)?;
    file.set_permissions(fs::Permissions::from_mode(mode))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_command_quotes_paths_and_original_command() {
        let exe = Path::new("/tmp/it's/quotabar-core");
        assert_eq!(
            build_command(exe, None),
            "if [ -x '/tmp/it'\\''s/quotabar-core' ]; then '/tmp/it'\\''s/quotabar-core' capture agy; else cat >/dev/null; fi"
        );
        assert_eq!(
            build_command(exe, Some("echo 'hi'")),
            "if [ -x '/tmp/it'\\''s/quotabar-core' ]; then '/tmp/it'\\''s/quotabar-core' capture agy --then 'echo '\\''hi'\\'''; else /bin/sh -c 'echo '\\''hi'\\'''; fi"
        );
    }
}
