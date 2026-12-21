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
use crate::store::{Store, with_reading};

pub fn refresh(store: &Store, source: Source) -> io::Result<Snapshot> {
    let result = match source {
        Source::Claude => fetch_claude(),
        Source::Gemini => fetch_gemini(),
    };
    let now = clock::now_unix();
    store.update(|snap| apply_result(snap, source, result, now))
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

fn fetch_gemini() -> Result<Reading, Failure> {
    let program = locate::find("agy", "QUOTABAR_AGY").ok_or(Failure::NotInstalled)?;
    let account = signed_in_account(&program)?;
    let output = process::run(&antigravity::usage_command(&program))?;
    let json: Value = serde_json::from_str(&output.stdout).map_err(|_| Failure::Unreadable)?;
    let windows = antigravity::parse_usage(&json)
        .ok_or_else(|| signed_out_or(&output, Failure::Unreadable))?;
    // The usage does not say whose it is, so a switch in between makes it worthless.
    if signed_in_account(&program)? != account {
        return Err(Failure::NotUpdated);
    }
    Ok(antigravity::reading(account, windows, clock::now_unix()))
}

fn signed_in_account(program: &Path) -> Result<Option<String>, Failure> {
    let output = process::run(&antigravity::account_command(program))?;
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

fn apply_result(
    snap: Snapshot,
    source: Source,
    result: Result<Reading, Failure>,
    now: i64,
) -> Snapshot {
    match result {
        Ok(reading) => {
            let is_named_gemini = source == Source::Gemini && reading.label.is_some();
            let snap = if is_named_gemini {
                antigravity::drop_unnamed(snap)
            } else {
                snap
            };
            with_source_status(with_reading(snap, reading), source, None, now)
        }
        Err(err) => with_source_status(snap, source, Some(err), now),
    }
}

fn with_source_status(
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
