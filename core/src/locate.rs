use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub fn find(program: &str, override_var: &str) -> Option<PathBuf> {
    find_with_env(program, override_var, |k| env::var(k).ok())
}

fn find_with_env(
    program: &str,
    override_var: &str,
    get_env: impl Fn(&str) -> Option<String>,
) -> Option<PathBuf> {
    if let Some(override_path) = get_env(override_var).filter(|s| !s.is_empty()) {
        // Explicit override never falls back to system paths.
        let path = PathBuf::from(override_path);
        return is_executable(&path).then_some(path);
    }

    if let Some(path_var) = get_env("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join(program);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }

    let home = get_env("HOME").filter(|s| !s.is_empty()).map(PathBuf::from);
    for dir in fallback_dirs(home.as_deref()) {
        let candidate = dir.join(program);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn fallback_dirs(home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(h) = home {
        dirs.push(h.join(".local/bin"));
    }
    dirs.push(PathBuf::from("/opt/homebrew/bin"));
    dirs.push(PathBuf::from("/usr/local/bin"));
    if let Some(h) = home {
        dirs.push(h.join(".bun/bin"));
        dirs.push(h.join(".claude/local"));
        dirs.extend(nvm_bins(h));
    }
    dirs
}

fn nvm_bins(home: &Path) -> Vec<PathBuf> {
    let node_dir = home.join(".nvm/versions/node");
    let Ok(entries) = fs::read_dir(node_dir) else {
        return Vec::new();
    };
    let mut versions: Vec<((u64, u64, u64), PathBuf)> = entries
        .filter_map(|e| e.ok())
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (parse_version(&name), e.path().join("bin"))
        })
        .collect();
    versions.sort_by(|a, b| b.0.cmp(&a.0));
    versions.into_iter().map(|(_, p)| p).collect()
}

fn parse_version(name: &str) -> (u64, u64, u64) {
    let trimmed = name.strip_prefix('v').unwrap_or(name);
    let mut parts = trimmed.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path)
        .map(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "quotabar-locate-{}-{}-{}",
            name,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn make_exec(path: &Path) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(path, "#!/bin/sh\nexit 0\n").expect("write script");
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod");
    }

    #[test]
    fn find_prefers_override_and_picks_newest_nvm_version() {
        let root = temp_dir("nvm");
        let old_nvm = root.join(".nvm/versions/node/v18.20.0/bin/qb-tool");
        let new_nvm = root.join(".nvm/versions/node/v22.10.0/bin/qb-tool");
        let mid_nvm = root.join(".nvm/versions/node/v22.2.0/bin/qb-tool");
        let override_bin = root.join("custom/qb-tool");
        make_exec(&old_nvm);
        make_exec(&new_nvm);
        make_exec(&mid_nvm);
        make_exec(&override_bin);

        let home_str = root.to_string_lossy().into_owned();
        let override_str = override_bin.to_string_lossy().into_owned();

        let from_nvm = find_with_env("qb-tool", "QUOTABAR_TOOL", |k| match k {
            "HOME" => Some(home_str.clone()),
            "PATH" => Some(String::new()),
            _ => None,
        });
        assert_eq!(from_nvm, Some(new_nvm));

        let from_override = find_with_env("qb-tool", "QUOTABAR_TOOL", |k| match k {
            "HOME" => Some(home_str.clone()),
            "QUOTABAR_TOOL" => Some(override_str.clone()),
            _ => None,
        });
        assert_eq!(from_override, Some(override_bin));

        let missing_override = find_with_env("qb-tool", "QUOTABAR_TOOL", |k| match k {
            "HOME" => Some(home_str.clone()),
            "QUOTABAR_TOOL" => Some(root.join("missing").to_string_lossy().into_owned()),
            _ => None,
        });
        assert_eq!(missing_override, None);

        let _ = fs::remove_dir_all(&root);
    }
}
