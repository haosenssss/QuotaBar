use std::env;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use quotabar_core::claude;
use quotabar_core::merge::Trust;
use quotabar_core::model::{Snapshot, Source};
use quotabar_core::refresh;
use quotabar_core::store::{Store, with_reading};

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["snapshot"] => run_snapshot(),
        ["refresh", "claude"] => run_refresh(Source::Claude),
        ["refresh", "gemini"] => run_refresh(Source::Gemini),
        _ => {
            eprintln!("usage: quotabar-core snapshot | refresh claude|gemini");
            return ExitCode::from(2);
        }
    };
    print_snapshot(result)
}

fn print_snapshot(result: io::Result<Snapshot>) -> ExitCode {
    match result {
        Ok(snap) => match serde_json::to_string(&snap) {
            Ok(json) => {
                println!("{json}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("quotabar-core: failed to encode snapshot: {err}");
                ExitCode::from(1)
            }
        },
        Err(err) => {
            eprintln!("quotabar-core: {err}");
            ExitCode::from(1)
        }
    }
}

fn state_dir() -> PathBuf {
    if let Some(dir) = env::var("QUOTABAR_HOME").ok().filter(|s| !s.is_empty()) {
        return PathBuf::from(dir);
    }
    let home = env::var("HOME").unwrap_or_default();
    PathBuf::from(home).join("Library/Application Support/QuotaBar")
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
