use std::env;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use serde::Serialize;

use quotabar_core::claude;
use quotabar_core::keys::{self, KeyError, KeyInput};
use quotabar_core::model::{Snapshot, Source};
use quotabar_core::profiles;
use quotabar_core::refresh;
use quotabar_core::store::{Store, with_reading};
use quotabar_core::usage;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["snapshot"] => print_json(run_snapshot()),
        ["refresh", name] => match Source::from_cli(name) {
            Some(source) if source.is_key_source() => print_json(run_refresh_keys(source)),
            Some(source) => print_json(run_refresh(source)),
            None => usage_exit(),
        },
        ["account", "add", name] => match Source::from_cli(name) {
            Some(source) if source.is_key_source() => run_account_add_key(source),
            Some(source) => run_account_add_cli(source),
            None => usage_exit(),
        },
        ["account", "remove", id] => print_json(run_account_remove(id)),
        ["usage"] => print_json(usage::run(&home_dir(), &state_dir())),
        _ => usage_exit(),
    }
}

fn usage_exit() -> ExitCode {
    eprintln!(
        "usage: quotabar-core snapshot | refresh <source> | account add <source> | account remove <id> | usage"
    );
    ExitCode::from(2)
}

fn print_json<T: Serialize>(result: io::Result<T>) -> ExitCode {
    match result {
        Ok(value) => match serde_json::to_string(&value) {
            Ok(json) => {
                println!("{json}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("quotabar-core: failed to encode output: {err}");
                ExitCode::from(1)
            }
        },
        Err(err) => {
            eprintln!("quotabar-core: {err}");
            ExitCode::from(1)
        }
    }
}

fn home_dir() -> PathBuf {
    PathBuf::from(env::var("HOME").unwrap_or_default())
}

fn state_dir() -> PathBuf {
    if let Some(dir) = env::var("QUOTABAR_HOME").ok().filter(|s| !s.is_empty()) {
        return PathBuf::from(dir);
    }
    PathBuf::from(env::var("HOME").unwrap_or_default()).join("Library/Application Support/QuotaBar")
}

fn run_snapshot() -> io::Result<Snapshot> {
    let store = Store::open(state_dir())?;
    // Claude Code may be writing the file right now; the next run reads it.
    if let Ok(Some((mut reading, _))) = claude::read_cache_with_fetched_at(|k| env::var(k).ok()) {
        store.update_if_changed(|snap| {
            reading.is_managed = snap
                .accounts
                .iter()
                .any(|a| a.id == reading.id && a.is_managed);
            with_reading(snap, reading)
        })
    } else {
        store.read()
    }
}

fn run_refresh(source: Source) -> io::Result<Snapshot> {
    let store = Store::open(state_dir())?;
    refresh::refresh(&store, source)
}

fn run_refresh_keys(source: Source) -> io::Result<Snapshot> {
    let bytes = keys::read_stdin_limited(io::stdin())?;
    let inputs: Vec<KeyInput> = serde_json::from_slice(&bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid key input"))?;
    let store = Store::open(state_dir())?;
    keys::refresh(&store, source, inputs)
}

fn run_account_add_key(source: Source) -> ExitCode {
    let store = match Store::open(state_dir()) {
        Ok(store) => store,
        Err(err) => {
            eprintln!("quotabar-core: {err}");
            return ExitCode::from(1);
        }
    };
    let input = match keys::read_stdin_limited(io::stdin())
        .ok()
        .and_then(|bytes| serde_json::from_slice::<KeyInput>(&bytes).ok())
    {
        Some(input) => input,
        None => {
            eprintln!("{}", KeyError::Failed.as_add_str());
            return ExitCode::from(3);
        }
    };
    match keys::add(&store, source, input) {
        Ok(snap) => print_json(Ok(snap)),
        Err(err) => {
            eprintln!("{}", err.as_add_str());
            ExitCode::from(3)
        }
    }
}

fn run_account_add_cli(source: Source) -> ExitCode {
    let store = match Store::open(state_dir()) {
        Ok(store) => store,
        Err(err) => {
            eprintln!("quotabar-core: {err}");
            return ExitCode::from(1);
        }
    };
    match profiles::add(&store, source) {
        Ok(snap) => print_json(Ok(snap)),
        Err(err) => {
            eprintln!("{}", err.as_str());
            ExitCode::from(3)
        }
    }
}

fn run_account_remove(id: &str) -> io::Result<Snapshot> {
    let store = Store::open(state_dir())?;
    profiles::remove(&store, id)
}
