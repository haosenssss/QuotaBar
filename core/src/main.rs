use std::env;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use serde::Serialize;

use quotabar_core::capture;
use quotabar_core::claude;
use quotabar_core::hook;
use quotabar_core::merge::Trust;
use quotabar_core::model::{Snapshot, Source};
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
        ["refresh", "claude"] => print_json(run_refresh(Source::Claude)),
        ["refresh", "gemini"] => print_json(run_refresh(Source::Gemini)),
        ["capture", "agy"] => capture::run(&state_dir(), None),
        ["capture", "agy", "--then", cmd] => capture::run(&state_dir(), Some(cmd)),
        ["hook", "status"] => print_json(hook::status(&home_dir(), &state_dir())),
        ["hook", "install"] => print_json(run_hook_install()),
        ["hook", "remove"] => print_json(hook::remove(&home_dir(), &state_dir())),
        ["usage"] => print_json(usage::run(&home_dir(), &state_dir())),
        _ => {
            eprintln!(
                "usage: quotabar-core snapshot | refresh claude|gemini | capture agy [--then <cmd>] | hook install|remove|status | usage"
            );
            ExitCode::from(2)
        }
    }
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
    home_dir().join("Library/Application Support/QuotaBar")
}

fn run_snapshot() -> io::Result<Snapshot> {
    let store = Store::open(state_dir())?;
    // Claude Code may be writing the file right now; the next run reads it.
    if let Ok(Some((reading, _))) = claude::read_cache_with_fetched_at(|k| env::var(k).ok()) {
        store.update_if_changed(|snap| with_reading(snap, reading, Trust::Official))
    } else {
        store.read()
    }
}

fn run_refresh(source: Source) -> io::Result<Snapshot> {
    let store = Store::open(state_dir())?;
    refresh::refresh(&store, source)
}

fn run_hook_install() -> io::Result<hook::HookStatus> {
    let raw = env::current_exe()?;
    let exe = fs::canonicalize(&raw).unwrap_or(raw);
    hook::install(&home_dir(), &state_dir(), &exe)
}
