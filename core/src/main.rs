use std::env;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use quotabar_core::claude;
use quotabar_core::merge::Trust;
use quotabar_core::model::{Reading, Snapshot};
use quotabar_core::store::{Store, with_reading};

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("snapshot") if args.len() == 1 => match run_snapshot() {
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
        },
        _ => {
            eprintln!("usage: quotabar-core snapshot");
            ExitCode::from(2)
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

fn read_claude_cache() -> Option<Reading> {
    let path = claude::config_file(|k| env::var(k).ok());
    let bytes = fs::read(path).ok()?;
    let json: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    claude::parse_cache(&json)
}

fn run_snapshot() -> io::Result<Snapshot> {
    let store = Store::open(state_dir())?;
    if let Some(reading) = read_claude_cache() {
        store.update_if_changed(|snap| with_reading(snap, reading, Trust::Official))
    } else {
        store.read()
    }
}
