use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::antigravity;
use crate::clock;
use crate::locate;
use crate::model::{Failure, Reading, Snapshot};
use crate::process;
use crate::refresh;
use crate::store::{self, Store};

const STALE_PENDING_AGE: Duration = Duration::from_secs(600);
const PROFILE_FILE: &str = "profile.json";
const PRIVATE_DIR_MODE: u32 = 0o700;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddError {
    AlreadyAdded,
    Cancelled,
    NotInstalled,
    Failed,
}

impl AddError {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AlreadyAdded => "alreadyAdded",
            Self::Cancelled => "cancelled",
            Self::NotInstalled => "notInstalled",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Profile {
    id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedProfile {
    pub id: String,
    pub dir: PathBuf,
}

pub fn gemini_dir(state_dir: &Path) -> PathBuf {
    state_dir.join("accounts").join("gemini")
}

pub fn list_gemini(state_dir: &Path) -> Vec<ManagedProfile> {
    let base = gemini_dir(state_dir);
    let Ok(entries) = fs::read_dir(&base) else {
        return Vec::new();
    };
    let mut profiles = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(meta) = fs::symlink_metadata(&dir) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        let Ok(bytes) = fs::read(dir.join(PROFILE_FILE)) else {
            continue;
        };
        let Ok(profile) = serde_json::from_slice::<Profile>(&bytes) else {
            continue;
        };
        if !profile.id.is_empty() {
            profiles.push(ManagedProfile {
                id: profile.id,
                dir,
            });
        }
    }
    profiles.sort_by(|a, b| a.dir.cmp(&b.dir));
    profiles
}

/// The only function that deletes a profile folder; verifies parent and refuses symlinks.
pub fn remove_profile_dir(base: &Path, dir: &Path) -> io::Result<()> {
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
    let is_normal_name = matches!(dir.components().next_back(), Some(Component::Normal(_)));
    if !is_normal_name {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid directory name",
        ));
    }
    let dir_meta = match fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing to remove non-directory or symlink",
        ));
    }
    let canon_base = fs::canonicalize(base)?;
    let canon_parent = fs::canonicalize(parent)?;
    if canon_parent != canon_base {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "directory is not inside accounts/gemini",
        ));
    }
    let canon_dir = fs::canonicalize(dir)?;
    if canon_dir.parent() != Some(canon_base.as_path()) || canon_dir == canon_base {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "resolved path escapes accounts/gemini",
        ));
    }
    fs::remove_dir_all(&canon_dir)
}

struct PendingDir {
    base: PathBuf,
    dir: PathBuf,
    keep: bool,
}

impl Drop for PendingDir {
    fn drop(&mut self) {
        if !self.keep {
            let _ = remove_profile_dir(&self.base, &self.dir);
        }
    }
}

fn create_pending_dir(base: &Path) -> io::Result<PendingDir> {
    let start_ms = clock::now_unix_ms();
    for offset in 0..1000i64 {
        let dir = base.join((start_ms + offset).to_string());
        match fs::create_dir(&dir) {
            Ok(()) => {
                fs::set_permissions(&dir, fs::Permissions::from_mode(PRIVATE_DIR_MODE))?;
                return Ok(PendingDir {
                    base: base.to_path_buf(),
                    dir,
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

fn cleanup_stale(base: &Path) {
    let Ok(entries) = fs::read_dir(base) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(meta) = fs::symlink_metadata(&dir) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        if dir.join(PROFILE_FILE).exists() {
            continue;
        }
        let Ok(modified) = meta.modified() else {
            continue;
        };
        if now.duration_since(modified).unwrap_or_default() >= STALE_PENDING_AGE {
            let _ = remove_profile_dir(base, &dir);
        }
    }
}

pub fn add_gemini(store: &Store) -> Result<Snapshot, AddError> {
    process::install_term_handler();
    let program = locate::find("agy", "QUOTABAR_AGY").ok_or(AddError::NotInstalled)?;
    let base = gemini_dir(store.dir());
    store::open_private_dir(&base).map_err(|_| AddError::Failed)?;
    cleanup_stale(&base);

    let mut pending = create_pending_dir(&base).map_err(|_| AddError::Failed)?;
    run_login(&program, &pending.dir)?;

    let email = confirm_email(&program, &pending.dir)?;
    let id = antigravity::account_id(&email);
    if is_already_live(store, &program, &id) {
        return Err(AddError::AlreadyAdded);
    }

    let bytes = serde_json::to_vec(&Profile { id: id.clone() }).map_err(|_| AddError::Failed)?;
    store::write_private(&pending.dir.join(PROFILE_FILE), &bytes).map_err(|_| AddError::Failed)?;
    if process::is_cancelled() {
        return Err(AddError::Cancelled);
    }
    // Signed in: from here on the account stays, even if its first reading fails.
    pending.keep = true;
    let result = refresh::fetch_gemini_profile(&program, &pending.dir, &id);
    store
        .update(|snap| {
            let reading = result.unwrap_or_else(|err| unread_account(&snap, email, err));
            store::with_reading(snap, reading)
        })
        .map_err(|_| AddError::Failed)
}

/// Keeps the numbers from an earlier sign-in, if there are any.
fn unread_account(snap: &Snapshot, email: String, error: Failure) -> Reading {
    let id = antigravity::account_id(&email);
    let known = snap.accounts.iter().find(|a| a.id == id).cloned();
    Reading {
        is_current: false,
        is_managed: true,
        last_error: Some(error),
        ..known.unwrap_or_else(|| antigravity::reading(Some(email), Vec::new(), clock::now_unix()))
    }
}

fn run_login(program: &Path, home: &Path) -> Result<(), AddError> {
    match process::run(&antigravity::login_command(program, home)) {
        Ok(_) => {
            if process::is_cancelled() {
                Err(AddError::Cancelled)
            } else {
                Ok(())
            }
        }
        Err(err) => {
            if process::is_cancelled() {
                return Err(AddError::Cancelled);
            }
            match err {
                Failure::NotInstalled => Err(AddError::NotInstalled),
                Failure::TimedOut | Failure::SignedOut => Err(AddError::Cancelled),
                _ => Err(AddError::Failed),
            }
        }
    }
}

fn confirm_email(program: &Path, home: &Path) -> Result<String, AddError> {
    match refresh::signed_in_account(program, Some(home)) {
        Ok(Some(email)) if !process::is_cancelled() => Ok(email),
        Ok(_) => Err(AddError::Cancelled),
        Err(Failure::SignedOut | Failure::TimedOut) => Err(AddError::Cancelled),
        Err(_) if process::is_cancelled() => Err(AddError::Cancelled),
        Err(_) => Err(AddError::Failed),
    }
}

/// An account that is only remembered from an earlier sign-in may be added to make it live.
fn is_already_live(store: &Store, program: &Path, id: &str) -> bool {
    list_gemini(store.dir()).iter().any(|p| p.id == id)
        || refresh::signed_in_account(program, None)
            .ok()
            .flatten()
            .is_some_and(|email| antigravity::account_id(&email) == id)
}

pub fn remove(store: &Store, id: &str) -> io::Result<Snapshot> {
    let base = gemini_dir(store.dir());
    // No `agy logout`: it could also end other sign-ins of the same account.
    for profile in list_gemini(store.dir()).iter().filter(|p| p.id == id) {
        remove_profile_dir(&base, &profile.dir)?;
    }
    store.update_if_changed(|snap| Snapshot {
        accounts: snap.accounts.into_iter().filter(|a| a.id != id).collect(),
        ..snap
    })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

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
        let base = gemini_dir(&root);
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
