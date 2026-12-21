use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "quotabar-hook-int-{}-{}-{}",
            name,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn temp_dir(name: &str) -> TempDir {
    TempDir::new(name)
}

fn settings_path(home: &Path) -> PathBuf {
    home.join(".gemini/antigravity-cli/settings.json")
}

fn run_hook(bin: &Path, home: &Path, state_dir: &Path, action: &str) -> Value {
    let out = Command::new(bin)
        .args(["hook", action])
        .env("HOME", home)
        .env("QUOTABAR_HOME", state_dir)
        .output()
        .expect("run hook");
    assert!(
        out.status.success(),
        "hook {action} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("parse hook json")
}

#[test]
fn hook_install_then_remove_restores_file_byte_for_byte() {
    let cases = [
        (
            "empty-statusline",
            "{\n    \"zeta\": 1,\n    \"statusLine\": {\n        \"type\": \"\",\n        \"command\": \"\",\n        \"enabled\": true\n    },\n    \"alpha\": true\n}\n",
        ),
        (
            "with-command",
            "{\n  \"first\": \"keep\",\n  \"statusLine\": {\n    \"type\": \"command\",\n    \"command\": \"echo hello\",\n    \"enabled\": true,\n    \"custom\": 99\n  },\n  \"last\": [1, 2]\n}\n",
        ),
        (
            "no-statusline",
            "{\n  \"theme\": \"dark\",\n  \"autoUpdate\": false\n}\n",
        ),
    ];

    let bin = PathBuf::from(env!("CARGO_BIN_EXE_quotabar-core"));

    for (name, original) in cases {
        let root = temp_dir(name);
        let state_dir = root.path().join("state");
        let path = settings_path(root.path());
        fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
        fs::write(&path, original).expect("write original");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).expect("chmod");

        let before_status = run_hook(&bin, root.path(), &state_dir, "status");
        assert_eq!(before_status["state"], "notInstalled", "{name}");
        assert_eq!(before_status["settingsFound"], true, "{name}");

        let installed = run_hook(&bin, root.path(), &state_dir, "install");
        assert_eq!(installed["state"], "installed", "{name}");
        assert_eq!(installed["settingsFound"], true, "{name}");

        // Second install is idempotent.
        let after_first = fs::read(&path).expect("read after first");
        let installed_again = run_hook(&bin, root.path(), &state_dir, "install");
        assert_eq!(installed_again["state"], "installed", "{name}");
        assert_eq!(fs::read(&path).expect("read after second"), after_first);

        // Permissions preserved.
        let mode = fs::metadata(&path).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o640, "{name}");

        let status = run_hook(&bin, root.path(), &state_dir, "status");
        assert_eq!(status["state"], "installed", "{name}");

        let removed = run_hook(&bin, root.path(), &state_dir, "remove");
        assert_eq!(removed["state"], "notInstalled", "{name}");
        assert_eq!(removed["settingsFound"], true, "{name}");

        let restored = fs::read_to_string(&path).expect("read restored");
        assert_eq!(restored, original, "byte-for-byte mismatch for {name}");
    }
}

#[test]
fn hook_command_still_works_after_app_is_deleted() {
    let root = temp_dir("deleted-app");
    let state_dir = root.path().join("state");
    let copied_bin = root.path().join("quotabar-core");
    fs::copy(env!("CARGO_BIN_EXE_quotabar-core"), &copied_bin).expect("copy bin");

    let path = settings_path(root.path());
    fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
    fs::write(
        &path,
        r#"{"statusLine":{"type":"command","command":"printf 'orig:'; cat","enabled":true}}"#,
    )
    .expect("write settings");

    let res = run_hook(&copied_bin, root.path(), &state_dir, "install");
    assert_eq!(res["state"], "installed");

    let settings: Value =
        serde_json::from_str(&fs::read_to_string(&path).expect("read settings")).expect("json");
    let cmd = settings["statusLine"]["command"]
        .as_str()
        .expect("command str")
        .to_string();

    // Delete the binary to simulate QuotaBar being removed or moved.
    fs::remove_file(&copied_bin).expect("delete bin");

    let mut child = Command::new("/bin/sh")
        .args(["-c", &cmd])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn sh");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"payload")
        .expect("write stdin");
    let out = child.wait_with_output().expect("wait sh");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "orig:payload");
}

#[test]
fn hook_remove_leaves_foreign_command_alone() {
    let root = temp_dir("foreign");
    let state_dir = root.path().join("state");
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_quotabar-core"));

    let path = settings_path(root.path());
    fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
    fs::write(&path, "{}\n").expect("write settings");

    let installed = run_hook(&bin, root.path(), &state_dir, "install");
    assert_eq!(installed["state"], "installed");

    let foreign = r#"{"statusLine":{"type":"command","command":"my-other-tool","enabled":true}}"#;
    fs::write(&path, foreign).expect("overwrite with foreign");

    let status = run_hook(&bin, root.path(), &state_dir, "status");
    assert_eq!(status["state"], "changed");

    let removed = run_hook(&bin, root.path(), &state_dir, "remove");
    assert_eq!(removed["state"], "changed");
    assert_eq!(fs::read_to_string(&path).expect("read"), foreign);
}

#[test]
fn hook_quotes_paths_and_commands_with_single_quotes() {
    let root = temp_dir("single-quotes");
    let state_dir = root.path().join("state");
    let quoted_dir = root.path().join("it's a dir");
    fs::create_dir_all(&quoted_dir).expect("mkdir quoted");
    let copied_bin = quoted_dir.join("quotabar-core");
    fs::copy(env!("CARGO_BIN_EXE_quotabar-core"), &copied_bin).expect("copy bin");

    let path = settings_path(root.path());
    fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
    let orig_settings = serde_json::json!({
        "statusLine": {
            "type": "command",
            "command": "printf '%s' 'it'\\''s ok'",
            "enabled": true
        }
    });
    fs::write(&path, orig_settings.to_string()).expect("write settings");

    let res = run_hook(&copied_bin, root.path(), &state_dir, "install");
    assert_eq!(res["state"], "installed");

    let settings: Value =
        serde_json::from_str(&fs::read_to_string(&path).expect("read settings")).expect("json");
    let cmd = settings["statusLine"]["command"]
        .as_str()
        .expect("command str")
        .to_string();

    // Run with binary present: should capture and still print the original command's output.
    let payload = r#"{"email":"q@example.com","quota":{"gemini-5h":{"remaining_fraction":0.5}}}"#;
    let mut child = Command::new("/bin/sh")
        .args(["-c", &cmd])
        .env("HOME", root.path())
        .env("QUOTABAR_HOME", &state_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn sh");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(payload.as_bytes())
        .expect("write stdin");
    let out = child.wait_with_output().expect("wait sh");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "it's ok");

    // Delete binary and run again: else branch must also work.
    fs::remove_file(&copied_bin).expect("delete bin");
    let out2 = Command::new("/bin/sh")
        .args(["-c", &cmd])
        .output()
        .expect("run sh without bin");
    assert!(out2.status.success());
    assert_eq!(String::from_utf8_lossy(&out2.stdout), "it's ok");
}

#[test]
fn hook_follows_symlink_and_preserves_key_order() {
    let root = temp_dir("symlink");
    let state_dir = root.path().join("state");
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_quotabar-core"));

    let target = root.path().join("real-settings.json");
    let original = "{\n  \"zeta\": 1,\n  \"alpha\": 2\n}\n";
    fs::write(&target, original).expect("write target");
    fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).expect("chmod");

    let link = settings_path(root.path());
    fs::create_dir_all(link.parent().unwrap()).expect("mkdir");
    std::os::unix::fs::symlink(&target, &link).expect("symlink");

    let res = run_hook(&bin, root.path(), &state_dir, "install");
    assert_eq!(res["state"], "installed");
    assert!(
        fs::symlink_metadata(&link)
            .expect("lstat")
            .file_type()
            .is_symlink(),
        "settings.json must remain a symlink"
    );

    let after = fs::read_to_string(&target).expect("read target");
    let zeta_pos = after.find("\"zeta\"").expect("zeta");
    let alpha_pos = after.find("\"alpha\"").expect("alpha");
    assert!(zeta_pos < alpha_pos, "key order must be preserved");
    assert_eq!(
        fs::metadata(&target).expect("meta").permissions().mode() & 0o777,
        0o640
    );

    let removed = run_hook(&bin, root.path(), &state_dir, "remove");
    assert_eq!(removed["state"], "notInstalled");
    assert_eq!(fs::read_to_string(&target).expect("restored"), original);
}

fn write_settings(home: &Path, text: &str) -> PathBuf {
    let path = settings_path(home);
    fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
    fs::write(&path, text).expect("write settings");
    path
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("read json")).expect("json")
}

#[test]
fn hook_keeps_commands_that_end_in_a_separator_or_a_comment() {
    for original in ["printf hi;", "printf hi # note", "printf hi\n"] {
        let root = temp_dir("endings");
        let state_dir = root.path().join("state");
        let bin = root.path().join("quotabar-core");
        fs::copy(env!("CARGO_BIN_EXE_quotabar-core"), &bin).expect("copy bin");
        let settings = serde_json::json!({"statusLine": {"type": "command", "command": original}});
        let path = write_settings(root.path(), &settings.to_string());
        run_hook(&bin, root.path(), &state_dir, "install");
        let command = read_json(&path)["statusLine"]["command"].to_string();
        let command: String = serde_json::from_str(&command).expect("command");

        for app_exists in [true, false] {
            if !app_exists {
                fs::remove_file(&bin).expect("delete bin");
            }
            let out = Command::new("/bin/sh")
                .args(["-c", &command])
                .env("HOME", root.path())
                .env("QUOTABAR_HOME", &state_dir)
                .stdin(Stdio::null())
                .output()
                .expect("run");
            let shown = String::from_utf8_lossy(&out.stdout);
            assert_eq!(shown, "hi", "{original:?}, app exists: {app_exists}");
        }
    }
}

#[test]
fn hook_remove_keeps_edits_made_before_the_app_moved() {
    let root = temp_dir("moved-edit");
    let state_dir = root.path().join("state");
    let first = PathBuf::from(env!("CARGO_BIN_EXE_quotabar-core"));
    let moved = root.path().join("quotabar-core");
    fs::copy(&first, &moved).expect("copy bin");
    let path = write_settings(root.path(), "{\n  \"theme\": \"dark\"\n}\n");

    run_hook(&first, root.path(), &state_dir, "install");
    let edited = fs::read_to_string(&path).unwrap().replace("dark", "light");
    fs::write(&path, edited).expect("edit");
    run_hook(&moved, root.path(), &state_dir, "install");
    run_hook(&moved, root.path(), &state_dir, "remove");

    assert_eq!(read_json(&path), serde_json::json!({"theme": "light"}));
}

#[test]
fn hook_works_when_the_original_status_line_is_off() {
    let root = temp_dir("disabled");
    let state_dir = root.path().join("state");
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_quotabar-core"));
    let original = r#"{"statusLine":{"type":"command","command":"echo old","enabled":false}}"#;
    let path = write_settings(root.path(), original);

    run_hook(&bin, root.path(), &state_dir, "install");
    let line = read_json(&path)["statusLine"].clone();
    assert_eq!(line["enabled"], true);
    assert!(!line["command"].as_str().unwrap().contains("echo old"));

    run_hook(&bin, root.path(), &state_dir, "remove");
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
}

#[test]
fn hook_leaves_settings_alone_when_it_cannot_remember_the_original() {
    let root = temp_dir("no-record");
    let state_dir = root.path().join("state");
    let long = "x".repeat(200);
    let original = format!(r#"{{"statusLine":{{"type":"command","command":"echo {long}"}}}}"#);
    let path = write_settings(root.path(), &original);
    // The settings fit in 1024 bytes and the record does not, so writing the record is cut short.
    let out = Command::new("/bin/sh")
        .args(["-c", "ulimit -f 1; exec \"$0\" hook install"])
        .arg(env!("CARGO_BIN_EXE_quotabar-core"))
        .env("HOME", root.path())
        .env("QUOTABAR_HOME", &state_dir)
        .output()
        .expect("run");

    assert!(!out.status.success());
    assert!(!state_dir.join("hook.json").exists());
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
}
