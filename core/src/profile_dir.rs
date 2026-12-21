use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::claude;
use crate::clock;
use crate::locate;
use crate::model::Source;
use crate::process;
use crate::profiles::PROFILE_FILE;

const STALE_PENDING_AGE: Duration = Duration::from_secs(600);
const PRIVATE_DIR_MODE: u32 = 0o700;

/// A folder verified to be a real, direct child of an accounts/<source> folder.
pub struct VerifiedProfileDir {
    given: PathBuf,
    canonical: PathBuf,
}

impl VerifiedProfileDir {
    /// The path as it was used for signing in. Claude tells its sign-ins apart by this exact text.
    pub fn as_given(&self) -> &Path {
        &self.given
    }
}

pub fn verify_profile_dir(base: &Path, dir: &Path) -> io::Result<VerifiedProfileDir> {
    let base_meta = fs::symlink_metadata(base)?;
    if base_meta.file_type().is_symlink() || !base_meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid profiles base directory",
        ));
    }
    let Some(parent) = dir.parent() else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "no parent"));
    };
    if !matches!(dir.components().next_back(), Some(Component::Normal(_))) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid directory name",
        ));
    }
    let dir_meta = fs::symlink_metadata(dir)?;
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing to use non-directory or symlink",
        ));
    }
    let canon_base = fs::canonicalize(base)?;
    let canon_parent = fs::canonicalize(parent)?;
    if canon_parent != canon_base {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "directory is not inside accounts directory",
        ));
    }
    let canon_dir = fs::canonicalize(dir)?;
    if canon_dir.parent() != Some(canon_base.as_path()) || canon_dir == canon_base {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "resolved path escapes accounts directory",
        ));
    }
    Ok(VerifiedProfileDir {
        given: dir.to_path_buf(),
        canonical: canon_dir,
    })
}

/// Deletes a folder nobody signed in to; verifies parent and refuses symlinks.
pub fn remove_profile_dir(base: &Path, dir: &Path) -> io::Result<()> {
    match verify_profile_dir(base, dir) {
        Ok(verified) => fs::remove_dir_all(verified.canonical),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Signs out what was signed in there, then deletes the folder.
pub(crate) fn discard(source: Source, dir: &VerifiedProfileDir) -> io::Result<()> {
    // Only Claude keeps its sign-in outside the folder, in the keychain.
    if source == Source::Claude
        && let Some(program) = locate::find("claude", "QUOTABAR_CLAUDE")
    {
        let _ = process::run(&claude::logout_command(&program, dir));
    }
    fs::remove_dir_all(&dir.canonical)
}

pub(crate) struct PendingDir {
    source: Source,
    base: PathBuf,
    pub(crate) dir: PathBuf,
    pub(crate) is_signed_in: bool,
    pub(crate) keep: bool,
}

impl Drop for PendingDir {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        if !self.is_signed_in || self.source != Source::Claude {
            let _ = remove_profile_dir(&self.base, &self.dir);
        } else if !process::is_cancelled()
            && let Ok(verified) = verify_profile_dir(&self.base, &self.dir)
        {
            let _ = discard(self.source, &verified);
        }
        // Cancelled right after signing in: too late to run the CLI, the next cleanup signs out.
    }
}

pub(crate) fn create_pending_dir(source: Source, base: &Path) -> io::Result<PendingDir> {
    let start_ms = clock::now_unix_ms();
    for offset in 0..1000i64 {
        let dir = base.join((start_ms + offset).to_string());
        match fs::create_dir(&dir) {
            Ok(()) => {
                fs::set_permissions(&dir, fs::Permissions::from_mode(PRIVATE_DIR_MODE))?;
                return Ok(PendingDir {
                    source,
                    base: base.to_path_buf(),
                    dir,
                    is_signed_in: false,
                    keep: false,
                });
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not allocate profile directory",
    ))
}

pub(crate) fn cleanup_stale(source: Source, base: &Path) {
    let Ok(entries) = fs::read_dir(base) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(meta) = fs::symlink_metadata(&dir) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() || dir.join(PROFILE_FILE).exists() {
            continue;
        }
        let Ok(modified) = meta.modified() else {
            continue;
        };
        if now.duration_since(modified).unwrap_or_default() >= STALE_PENDING_AGE
            && let Ok(verified) = verify_profile_dir(base, &dir)
        {
            let _ = discard(source, &verified);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::profiles::source_dir;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "quotabar-prof-{}-{}-{}",
            name,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn remove_profile_dir_rejects_symlinks_and_outside_paths() {
        let root = temp_dir("safe-delete");
        let base = source_dir(&root, Source::Gemini);
        let outside = root.join("outside");
        fs::create_dir_all(&base).expect("base");
        fs::create_dir_all(&outside).expect("outside");
        fs::write(outside.join("keep"), "ok").expect("keep");

        let link = base.join("link");
        symlink(&outside, &link).expect("symlink");

        assert!(remove_profile_dir(&base, &link).is_err());
        assert!(remove_profile_dir(&base, &outside).is_err());
        assert!(remove_profile_dir(&base, &base.join("..")).is_err());
        assert!(remove_profile_dir(&base, Path::new("")).is_err());
        assert!(outside.join("keep").exists());

        let valid = base.join("12345");
        fs::create_dir(&valid).expect("valid");
        remove_profile_dir(&base, &valid).expect("remove valid");
        assert!(!valid.exists());

        let _ = fs::remove_dir_all(&root);
    }
}
