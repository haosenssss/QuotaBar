use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::antigravity;
use crate::claude;
use crate::clock;
use crate::codex;
use crate::model::{Failure, Reading, Snapshot, Source};
use crate::process::{self, Command};
use crate::profile_dir::{cleanup_stale, create_pending_dir, discard, verify_profile_dir};
use crate::refresh;
use crate::store::{self, Store};

pub(crate) const PROFILE_FILE: &str = "profile.json";
const CLI_SOURCES: [Source; 3] = [Source::Claude, Source::Codex, Source::Gemini];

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

pub fn source_dir(state_dir: &Path, source: Source) -> PathBuf {
    state_dir.join("accounts").join(source.as_str())
}

pub fn list(state_dir: &Path, source: Source) -> Vec<ManagedProfile> {
    let base = source_dir(state_dir, source);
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

struct SignedIn {
    id: String,
    label: Option<String>,
    initial: Option<Result<Reading, Failure>>,
}

pub fn add(store: &Store, source: Source) -> Result<Snapshot, AddError> {
    process::install_term_handler();
    let program = refresh::locate_program(source).ok_or(AddError::NotInstalled)?;
    let base = source_dir(store.dir(), source);
    store::open_private_dir(&base).map_err(|_| AddError::Failed)?;
    cleanup_stale(source, &base);

    let mut pending = create_pending_dir(source, &base).map_err(|_| AddError::Failed)?;
    run_login(&login_command(source, &program, &pending.dir))?;
    pending.is_signed_in = true;

    let signed_in = confirm_after_login(source, &program, &pending.dir)?;
    let earlier: Vec<_> = list(store.dir(), source)
        .into_iter()
        .filter(|p| p.id == signed_in.id)
        .collect();
    let is_live = !earlier.is_empty() && !is_signed_out(store, &signed_in.id);
    if is_live || default_account_id(source, &program).as_deref() == Some(&signed_in.id) {
        return Err(AddError::AlreadyAdded);
    }

    let bytes = serde_json::to_vec(&Profile {
        id: signed_in.id.clone(),
    })
    .map_err(|_| AddError::Failed)?;
    store::write_private(&pending.dir.join(PROFILE_FILE), &bytes).map_err(|_| AddError::Failed)?;
    if process::is_cancelled() {
        return Err(AddError::Cancelled);
    }
    for profile in &earlier {
        discard_profile(source, &base, profile).map_err(|_| AddError::Failed)?;
    }
    // Signed in: from here on the account stays, even if its first reading fails.
    pending.keep = true;
    let result = signed_in
        .initial
        .unwrap_or_else(|| refresh::fetch_profile(source, &program, &pending.dir, &signed_in.id));
    store
        .update(|snap| {
            let reading = result.unwrap_or_else(|err| {
                unread_account(&snap, source, signed_in.id, signed_in.label, err)
            });
            store::with_reading(snap, reading)
        })
        .map_err(|_| AddError::Failed)
}

fn login_command(source: Source, program: &Path, dir: &Path) -> Command {
    match source {
        Source::Claude => claude::login_command(program, dir),
        Source::Codex => codex::login_command(program, dir),
        _ => antigravity::login_command(program, dir),
    }
}

fn confirm_after_login(source: Source, program: &Path, dir: &Path) -> Result<SignedIn, AddError> {
    match source {
        Source::Claude => confirm_claude(program, dir),
        Source::Codex => confirm_codex(program, dir),
        Source::Gemini => confirm_gemini(program, dir),
        _ => Err(AddError::Failed),
    }
}

fn confirm_claude(program: &Path, dir: &Path) -> Result<SignedIn, AddError> {
    match refresh::fetch_claude_env(program, Some(dir), None) {
        Ok(reading) if !process::is_cancelled() => Ok(SignedIn {
            id: reading.id.clone(),
            label: reading.label.clone(),
            initial: Some(Ok(reading)),
        }),
        Ok(_) => Err(AddError::Cancelled),
        Err(_) if process::is_cancelled() => Err(AddError::Cancelled),
        Err(err) => {
            let dir_str = dir.to_string_lossy().into_owned();
            let (id, label) =
                claude::read_oauth_account(|k| (k == "CLAUDE_CONFIG_DIR").then(|| dir_str.clone()))
                    .ok_or(AddError::Failed)?;
            Ok(SignedIn {
                id,
                label,
                initial: Some(Err(err)),
            })
        }
    }
}

fn confirm_codex(program: &Path, dir: &Path) -> Result<SignedIn, AddError> {
    match codex::query_for_add(program, dir) {
        Ok((id, email, reading)) if !process::is_cancelled() => Ok(SignedIn {
            id,
            label: Some(email),
            initial: Some(reading),
        }),
        Ok(_) => Err(AddError::Cancelled),
        Err(_) if process::is_cancelled() => Err(AddError::Cancelled),
        Err(Failure::SignedOut | Failure::TimedOut) => Err(AddError::Cancelled),
        Err(_) => Err(AddError::Failed),
    }
}

fn confirm_gemini(program: &Path, dir: &Path) -> Result<SignedIn, AddError> {
    match refresh::signed_in_account(program, Some(dir)) {
        Ok(Some(email)) if !process::is_cancelled() => Ok(SignedIn {
            id: antigravity::account_id(&email),
            label: Some(email),
            initial: None,
        }),
        Ok(_) => Err(AddError::Cancelled),
        Err(Failure::SignedOut | Failure::TimedOut) => Err(AddError::Cancelled),
        Err(_) if process::is_cancelled() => Err(AddError::Cancelled),
        Err(_) => Err(AddError::Failed),
    }
}

/// Keeps the numbers from an earlier sign-in, if there are any.
fn unread_account(
    snap: &Snapshot,
    source: Source,
    id: String,
    label: Option<String>,
    error: Failure,
) -> Reading {
    let known = snap.accounts.iter().find(|a| a.id == id).cloned();
    let now = clock::now_unix();
    Reading {
        is_current: false,
        is_managed: true,
        last_error: Some(error),
        ..known.unwrap_or_else(|| Reading {
            id,
            source,
            label,
            read_at: now,
            changed_at: now,
            is_current: false,
            is_managed: true,
            last_error: Some(error),
            balance: None,
            region: None,
            windows: Vec::new(),
        })
    }
}

fn run_login(cmd: &Command) -> Result<(), AddError> {
    match process::run(cmd) {
        Ok(_) if process::is_cancelled() => Err(AddError::Cancelled),
        Ok(_) => Ok(()),
        Err(_) if process::is_cancelled() => Err(AddError::Cancelled),
        Err(Failure::NotInstalled) => Err(AddError::NotInstalled),
        Err(Failure::TimedOut | Failure::SignedOut) => Err(AddError::Cancelled),
        Err(_) => Err(AddError::Failed),
    }
}

/// Only then may an added account be added again; its earlier folder is replaced.
fn is_signed_out(store: &Store, id: &str) -> bool {
    store.read().is_ok_and(|snap| {
        snap.accounts
            .iter()
            .any(|a| a.id == id && a.last_error == Some(Failure::SignedOut))
    })
}

fn default_account_id(source: Source, program: &Path) -> Option<String> {
    match source {
        Source::Claude => claude::read_oauth_account(|k| env::var(k).ok()).map(|(id, _)| id),
        Source::Codex => codex::default_account_id(program),
        Source::Gemini => refresh::signed_in_account(program, None)
            .ok()
            .flatten()
            .map(|email| antigravity::account_id(&email)),
        _ => None,
    }
}

fn discard_profile(source: Source, base: &Path, profile: &ManagedProfile) -> io::Result<()> {
    match verify_profile_dir(base, &profile.dir) {
        Ok(verified) => discard(source, &verified),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

pub fn remove(store: &Store, id: &str) -> io::Result<Snapshot> {
    for source in CLI_SOURCES {
        let base = source_dir(store.dir(), source);
        for profile in list(store.dir(), source).iter().filter(|p| p.id == id) {
            discard_profile(source, &base, profile)?;
        }
    }
    store.update_if_changed(|snap| Snapshot {
        accounts: snap.accounts.into_iter().filter(|a| a.id != id).collect(),
        ..snap
    })
}
