use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::clock;
use crate::merge;
use crate::model::{Reading, Snapshot};

const PRIVATE_DIR_MODE: u32 = 0o700;
const PRIVATE_FILE_MODE: u32 = 0o600;

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn open(dir: PathBuf) -> io::Result<Store> {
        open_private_dir(&dir)?;
        Ok(Self { dir })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn read(&self) -> io::Result<Snapshot> {
        let _lock = self.lock()?;
        self.read_unlocked()
    }

    pub fn update(&self, change: impl FnOnce(Snapshot) -> Snapshot) -> io::Result<Snapshot> {
        let _lock = self.lock()?;
        let current = self.read_unlocked()?;
        let next = change(current);
        self.write_unlocked(&next)?;
        Ok(next)
    }

    pub fn update_if_changed(
        &self,
        change: impl FnOnce(Snapshot) -> Snapshot,
    ) -> io::Result<Snapshot> {
        let _lock = self.lock()?;
        let current = self.read_unlocked()?;
        let next = change(current.clone());
        if next != current {
            self.write_unlocked(&next)?;
        }
        Ok(next)
    }

    fn lock(&self) -> io::Result<File> {
        lock_file(&self.dir.join("state.lock"))
    }

    fn read_unlocked(&self) -> io::Result<Snapshot> {
        let path = self.dir.join("state.json");
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Snapshot::empty()),
            Err(e) => return Err(e),
        };
        match serde_json::from_slice::<Snapshot>(&bytes) {
            Ok(snap) => Ok(snap),
            Err(_) => {
                // Quarantine corrupted state file so recovery starts cleanly.
                let broken = self
                    .dir
                    .join(format!("state.broken-{}.json", clock::now_unix()));
                fs::rename(&path, broken)?;
                Ok(Snapshot::empty())
            }
        }
    }

    fn write_unlocked(&self, snapshot: &Snapshot) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(snapshot).map_err(io::Error::other)?;
        write_private(&self.dir.join("state.json"), &bytes)
    }
}

pub(crate) fn open_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    // Setting the same mode again would still wake the app, which watches this directory.
    if fs::metadata(dir)?.permissions().mode() & 0o777 != PRIVATE_DIR_MODE {
        fs::set_permissions(dir, fs::Permissions::from_mode(PRIVATE_DIR_MODE))?;
    }
    Ok(())
}

/// Waits until no other process holds the lock; dropping the file releases it.
pub(crate) fn lock_file(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .mode(PRIVATE_FILE_MODE)
        .open(path)?;
    file.lock()?;
    Ok(file)
}

/// Readers see either the old file or the complete new one.
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(PRIVATE_FILE_MODE)
        .open(&tmp)?;
    // Enforce the mode even if a leftover temporary file had wider permissions.
    file.set_permissions(fs::Permissions::from_mode(PRIVATE_FILE_MODE))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(tmp, path)
}

pub fn with_reading(snapshot: Snapshot, new: Reading) -> Snapshot {
    let existing = snapshot.accounts.iter().find(|a| a.id == new.id);
    let merged = merge::merge(existing, &new);

    let mut replaced = false;
    let mut accounts: Vec<Reading> = snapshot
        .accounts
        .into_iter()
        .map(|mut acc| {
            if acc.id == merged.id {
                replaced = true;
                merged.clone()
            } else {
                if merged.is_current && acc.source == merged.source {
                    acc.is_current = false;
                }
                acc
            }
        })
        .collect();
    if !replaced {
        accounts.push(merged);
    }

    Snapshot {
        schema: snapshot.schema,
        accounts,
        sources: snapshot.sources,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::model::{Kind, Source, Window};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "quotabar-core-test-{}-{}-{}",
            name,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn sample_reading(id: &str, source: Source, is_current: bool) -> Reading {
        Reading {
            id: id.to_string(),
            source,
            label: Some("a@b.com".to_string()),
            read_at: 1797844771,
            changed_at: 1797844771,
            is_current,
            is_managed: false,
            last_error: None,
            balance: None,
            region: None,
            windows: vec![Window {
                group: None,
                kind: Kind::FiveHour,
                used_percent: 45.2,
                resets_at: Some(1797846600),
            }],
        }
    }

    #[test]
    fn store_recovers_from_broken_file() {
        let dir = temp_dir("broken");
        let store = Store::open(dir.clone()).expect("open store");
        fs::write(dir.join("state.json"), "{not valid json").expect("write broken");

        let snap = store.read().expect("read recovers");
        assert_eq!(snap, Snapshot::empty());
        assert!(!dir.join("state.json").exists());

        let broken_files: Vec<_> = fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(|e| e.ok())
            .filter(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                name.starts_with("state.broken-") && name.ends_with(".json")
            })
            .collect();
        assert_eq!(broken_files.len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn simultaneous_updates_keep_every_account() {
        let dir = temp_dir("simultaneous");
        std::thread::scope(|scope| {
            for n in 0..12 {
                let dir = dir.clone();
                scope.spawn(move || {
                    let reading = sample_reading(&format!("gemini:{n}"), Source::Gemini, true);
                    let store = Store::open(dir).expect("open");
                    store.update(|s| with_reading(s, reading)).expect("update");
                });
            }
        });
        let snap = Store::open(dir.clone())
            .expect("open")
            .read()
            .expect("read");
        assert_eq!(snap.accounts.len(), 12);
        assert_eq!(snap.accounts.iter().filter(|a| a.is_current).count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn store_file_is_private() {
        let dir = temp_dir("private");
        let store = Store::open(dir.clone()).expect("open store");
        let reading = sample_reading("claude:u1", Source::Claude, true);
        store
            .update(|s| with_reading(s, reading))
            .expect("update store");

        let dir_mode = fs::metadata(&dir).expect("dir meta").permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);

        let file_mode = fs::metadata(dir.join("state.json"))
            .expect("file meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(file_mode, 0o600);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reopening_leaves_the_directory_untouched() {
        let dir = temp_dir("untouched");
        Store::open(dir.clone())
            .expect("open store")
            .read()
            .expect("read");
        let before = fs::metadata(&dir).expect("dir meta");

        std::thread::sleep(std::time::Duration::from_millis(20));
        Store::open(dir.clone())
            .expect("reopen store")
            .read()
            .expect("read");

        let after = fs::metadata(&dir).expect("dir meta");
        assert_eq!(
            (after.ctime(), after.ctime_nsec()),
            (before.ctime(), before.ctime_nsec())
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn with_reading_updates_is_current_for_same_source_only() {
        let snap = Snapshot::empty();
        let snap = with_reading(snap, sample_reading("claude:u1", Source::Claude, true));
        let snap = with_reading(snap, sample_reading("gemini:g1", Source::Gemini, true));
        let snap = with_reading(snap, sample_reading("claude:u2", Source::Claude, true));

        let c1 = snap.accounts.iter().find(|a| a.id == "claude:u1").unwrap();
        let c2 = snap.accounts.iter().find(|a| a.id == "claude:u2").unwrap();
        let g1 = snap.accounts.iter().find(|a| a.id == "gemini:g1").unwrap();
        assert!(!c1.is_current);
        assert!(c2.is_current);
        assert!(g1.is_current);
    }
}
