use std::env;
use std::io;
use std::path::Path;

use serde_json::Value;

use crate::antigravity;
use crate::claude;
use crate::clock;
use crate::locate;
use crate::model::{Failure, Reading, Snapshot, Source, SourceStatus};
use crate::process;
use crate::profiles;
use crate::store::{Store, with_reading};

/// When the app quits it stops a running refresh: the CLI is ended and nothing is recorded.
pub fn refresh(store: &Store, source: Source) -> io::Result<Snapshot> {
    process::install_term_handler();
    match source {
        Source::Claude => {
            let result = fetch_claude();
            if process::is_cancelled() {
                return store.read();
            }
            let now = clock::now_unix();
            store.update(|snap| apply_claude_result(snap, result, now))
        }
        Source::Gemini => refresh_gemini(store),
        _ => store.read(),
    }
}

fn fetch_claude() -> Result<Reading, Failure> {
    let program = locate::find("claude", "QUOTABAR_CLAUDE").ok_or(Failure::NotInstalled)?;
    let started_at_ms = clock::now_unix_ms();
    let output = process::run(&claude::command(program))?;

    let min_fetched_ms = started_at_ms - claude::FRESHNESS_GRACE_MS;
    match claude::read_cache_with_fetched_at(|k| env::var(k).ok())? {
        Some((reading, fetched_at_ms)) if fetched_at_ms >= min_fetched_ms => Ok(reading),
        _ => Err(signed_out_or(&output, Failure::NotUpdated)),
    }
}

fn refresh_gemini(store: &Store) -> io::Result<Snapshot> {
    let Some(program) = locate::find("agy", "QUOTABAR_AGY") else {
        let now = clock::now_unix();
        return store.update(|snap| {
            with_source_status(snap, Source::Gemini, Some(Failure::NotInstalled), now)
        });
    };

    let managed = profiles::list_gemini(store.dir());
    let (default_res, managed_results) = std::thread::scope(|scope| {
        let default_handle = scope.spawn(|| fetch_gemini_env(&program, None, None));
        let handles: Vec<_> = managed
            .iter()
            .map(|p| scope.spawn(|| fetch_gemini_profile(&program, &p.dir, &p.id)))
            .collect();
        let default_res = default_handle.join().unwrap_or(Err(Failure::Failed));
        let managed_results: Vec<_> = handles
            .into_iter()
            .map(|h| h.join().unwrap_or(Err(Failure::Failed)))
            .collect();
        (default_res, managed_results)
    });

    if process::is_cancelled() {
        return store.read();
    }
    let managed: Vec<_> = managed
        .into_iter()
        .map(|p| p.id)
        .zip(managed_results)
        .collect();
    let now = clock::now_unix();
    store.update(|snap| apply_gemini_results(snap, default_res, managed, now))
}

pub(crate) fn fetch_gemini_profile(
    program: &Path,
    home: &Path,
    expected_id: &str,
) -> Result<Reading, Failure> {
    fetch_gemini_env(program, Some(home), Some(expected_id))
}

fn fetch_gemini_env(
    program: &Path,
    home: Option<&Path>,
    expected_id: Option<&str>,
) -> Result<Reading, Failure> {
    let account = signed_in_account(program, home)?;
    if let Some(expected) = expected_id {
        let actual = account.as_deref().map(antigravity::account_id);
        if actual.as_deref() != Some(expected) {
            return Err(Failure::NotUpdated);
        }
    }
    let output = process::run(&antigravity::usage_command(program, home))?;
    let json: Value = serde_json::from_str(&output.stdout).map_err(|_| Failure::Unreadable)?;
    let windows = antigravity::parse_usage(&json)
        .ok_or_else(|| signed_out_or(&output, Failure::Unreadable))?;
    // The usage does not say whose it is, so a switch in between makes it worthless.
    if signed_in_account(program, home)? != account {
        return Err(Failure::NotUpdated);
    }
    let mut reading = antigravity::reading(account, windows, clock::now_unix());
    reading.is_current = home.is_none();
    reading.is_managed = home.is_some();
    Ok(reading)
}

pub(crate) fn signed_in_account(
    program: &Path,
    home: Option<&Path>,
) -> Result<Option<String>, Failure> {
    let output = process::run(&antigravity::account_command(program, home))?;
    Ok(antigravity::parse_account(&output.stdout)
        .or_else(|| antigravity::parse_account(&output.stderr)))
}

/// Being signed out does not always come with an error code.
fn signed_out_or(output: &process::Output, failure: Failure) -> Failure {
    if process::is_signed_out(&output.stdout) || process::is_signed_out(&output.stderr) {
        Failure::SignedOut
    } else {
        failure
    }
}

fn apply_claude_result(snap: Snapshot, result: Result<Reading, Failure>, now: i64) -> Snapshot {
    match result {
        Ok(reading) => with_source_status(with_reading(snap, reading), Source::Claude, None, now),
        Err(err) => with_source_status(snap, Source::Claude, Some(err), now),
    }
}

/// One account that fails is marked on its own; the source only fails when nothing worked.
fn apply_gemini_results(
    snap: Snapshot,
    default_res: Result<Reading, Failure>,
    managed: Vec<(String, Result<Reading, Failure>)>,
    now: i64,
) -> Snapshot {
    let ids: Vec<String> = managed.iter().map(|(id, _)| id.clone()).collect();
    let default_error = default_res.as_ref().err().copied();
    let is_only_signed_out = default_error == Some(Failure::SignedOut) && !ids.is_empty();
    let has_success = default_res.is_ok() || managed.iter().any(|(_, r)| r.is_ok());
    let first_error = default_error
        .filter(|_| !is_only_signed_out)
        .or_else(|| managed.iter().find_map(|(_, r)| r.as_ref().err().copied()));

    let snap = managed
        .into_iter()
        .fold(snap, |snap, (id, result)| match result {
            Ok(reading) => with_reading(snap, reading),
            Err(err) => with_account_error(snap, |a| a.id == id, err),
        });
    let snap = match default_res {
        Ok(reading) => {
            let reading = Reading {
                is_managed: ids.contains(&reading.id),
                read_at: now,
                ..reading
            };
            let snap = if reading.label.is_some() {
                antigravity::drop_unnamed(snap)
            } else {
                snap
            };
            with_reading(snap, reading)
        }
        Err(_) if is_only_signed_out => without_current_gemini(snap),
        Err(err) => with_account_error(snap, |a| a.source == Source::Gemini && a.is_current, err),
    };
    let error = first_error.filter(|_| !has_success);
    with_source_status(snap, Source::Gemini, error, now)
}

pub(crate) fn with_account_error(
    snap: Snapshot,
    is_affected: impl Fn(&Reading) -> bool,
    error: Failure,
) -> Snapshot {
    map_accounts(snap, |a| {
        let last_error = if is_affected(&a) {
            Some(error)
        } else {
            a.last_error
        };
        Reading { last_error, ..a }
    })
}

fn without_current_gemini(snap: Snapshot) -> Snapshot {
    map_accounts(snap, |a| Reading {
        is_current: a.is_current && a.source != Source::Gemini,
        ..a
    })
}

pub(crate) fn map_accounts(snap: Snapshot, change: impl Fn(Reading) -> Reading) -> Snapshot {
    Snapshot {
        accounts: snap.accounts.into_iter().map(change).collect(),
        ..snap
    }
}

pub(crate) fn with_source_status(
    snap: Snapshot,
    source: Source,
    error: Option<Failure>,
    now: i64,
) -> Snapshot {
    let prev = snap.sources.iter().find(|s| s.source == source);
    let updated = match error {
        None => SourceStatus {
            source,
            is_installed: true,
            failures: 0,
            last_attempt_at: Some(now),
            last_success_at: Some(now),
            last_error: None,
        },
        Some(err) => SourceStatus {
            source,
            is_installed: err != Failure::NotInstalled,
            failures: prev.map_or(1, |s| s.failures.saturating_add(1)),
            last_attempt_at: Some(now),
            last_success_at: prev.and_then(|s| s.last_success_at),
            last_error: Some(err),
        },
    };

    let mut replaced = false;
    let mut sources: Vec<SourceStatus> = snap
        .sources
        .into_iter()
        .map(|s| {
            if s.source == source {
                replaced = true;
                updated.clone()
            } else {
                s
            }
        })
        .collect();
    if !replaced {
        sources.push(updated);
    }

    Snapshot {
        schema: snap.schema,
        accounts: snap.accounts,
        sources,
    }
}
