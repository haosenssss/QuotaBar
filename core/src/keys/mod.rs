pub mod engine;
pub mod opencode;

use std::collections::HashSet;
use std::io::{self, Read};
use std::path::Path;

use serde::Deserialize;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::clock;
use crate::model::{Failure, Reading, Snapshot, Source};
use crate::process;
use crate::refresh;
use crate::store::{self, Store};

const MAX_STDIN_BYTES: usize = 1024 * 1024;
const MIN_KEY_LEN: usize = 8;
const MAX_KEY_LEN: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    Cn,
    Global,
}

impl Region {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "cn" => Some(Self::Cn),
            "global" => Some(Self::Global),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cn => "cn",
            Self::Global => "global",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyError {
    Rejected,
    Unreachable,
    NoPlan,
    TimedOut,
    NotInstalled,
    Failed,
}

impl KeyError {
    pub fn as_add_str(self) -> &'static str {
        match self {
            Self::Rejected => "rejected",
            Self::Unreachable | Self::TimedOut => "unreachable",
            Self::NoPlan => "noPlan",
            Self::NotInstalled | Self::Failed => "failed",
        }
    }

    pub fn as_refresh_failure(self) -> Failure {
        match self {
            Self::Rejected => Failure::SignedOut,
            Self::TimedOut => Failure::TimedOut,
            Self::NotInstalled => Failure::NotInstalled,
            Self::Unreachable | Self::NoPlan | Self::Failed => Failure::Failed,
        }
    }
}

// Intentionally omits Debug so secrets cannot be printed by accident.
#[derive(Deserialize)]
pub struct KeyInput {
    pub id: String,
    pub label: Option<String>,
    pub key: String,
    #[serde(default)]
    pub region: Option<String>,
}

pub fn read_stdin_limited(mut reader: impl Read) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    reader
        .by_ref()
        .take((MAX_STDIN_BYTES + 1) as u64)
        .read_to_end(&mut buf)?;
    if buf.len() > MAX_STDIN_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "input exceeds 1 MiB",
        ));
    }
    Ok(buf)
}

pub fn refresh(store: &Store, source: Source, inputs: Vec<KeyInput>) -> io::Result<Snapshot> {
    process::install_term_handler();
    let engine_path = if source == Source::OpenCodeGo {
        None
    } else {
        match engine::locate_engine() {
            Some(path) => Some(path),
            None => {
                let now = clock::now_unix();
                return store.update(|snap| {
                    refresh::with_source_status(snap, source, Some(Failure::NotInstalled), now)
                });
            }
        }
    };

    let results: Vec<(String, Result<Reading, Failure>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = inputs
            .iter()
            .map(|input| {
                let engine = engine_path.as_deref();
                scope.spawn(move || query_one(source, engine, input))
            })
            .collect();
        handles
            .into_iter()
            .zip(&inputs)
            .map(|(handle, input)| {
                let result = handle.join().unwrap_or(Err(KeyError::Failed));
                (
                    input.id.clone(),
                    result.map_err(KeyError::as_refresh_failure),
                )
            })
            .collect()
    });

    if process::is_cancelled() {
        return store.read();
    }
    let now = clock::now_unix();
    store.update(|snap| apply_refresh_results(snap, source, results, now))
}

pub fn add(store: &Store, source: Source, input: KeyInput) -> Result<Snapshot, KeyError> {
    if !is_valid_id(source, &input.id) || !is_valid_key(&input.key) {
        return Err(KeyError::Failed);
    }
    let region = parse_region(source, input.region.as_deref())?;
    process::install_term_handler();

    let reading = if source == Source::OpenCodeGo {
        opencode::query(&input)?
    } else {
        let program = engine::locate_engine().ok_or(KeyError::NotInstalled)?;
        query_engine_with_regions(&program, source, &input, region)?
    };
    if process::is_cancelled() {
        return Err(KeyError::Failed);
    }
    let now = clock::now_unix();
    store
        .update(|snap| {
            refresh::with_source_status(store::with_reading(snap, reading), source, None, now)
        })
        .map_err(|_| KeyError::Failed)
}

fn query_one(
    source: Source,
    engine_path: Option<&Path>,
    input: &KeyInput,
) -> Result<Reading, KeyError> {
    if !is_valid_id(source, &input.id) || !is_valid_key(&input.key) {
        return Err(KeyError::Failed);
    }
    let region = parse_region(source, input.region.as_deref())?;
    if source == Source::OpenCodeGo {
        opencode::query(input)
    } else {
        let program = engine_path.ok_or(KeyError::NotInstalled)?;
        query_engine_with_regions(program, source, input, region)
    }
}

fn query_engine_with_regions(
    program: &Path,
    source: Source,
    input: &KeyInput,
    region: Option<Region>,
) -> Result<Reading, KeyError> {
    if !has_regions(source) || region.is_some() {
        return engine::query(program, source, input, region);
    }
    let first = engine::query(program, source, input, Some(Region::Cn));
    if first.is_ok() || process::is_cancelled() {
        return first;
    }
    let second = engine::query(program, source, input, Some(Region::Global));
    match (first, second) {
        (_, Ok(reading)) => Ok(reading),
        (Err(e1), Err(e2)) => Err(combine_region_errors(e1, e2)),
        (Ok(_), _) => unreachable!(),
    }
}

fn combine_region_errors(a: KeyError, b: KeyError) -> KeyError {
    if matches!(a, KeyError::Unreachable | KeyError::TimedOut)
        || matches!(b, KeyError::Unreachable | KeyError::TimedOut)
    {
        KeyError::Unreachable
    } else if a == KeyError::Rejected && b == KeyError::Rejected {
        KeyError::Rejected
    } else if a == KeyError::NoPlan || b == KeyError::NoPlan {
        KeyError::NoPlan
    } else {
        KeyError::Failed
    }
}

fn apply_refresh_results(
    snap: Snapshot,
    source: Source,
    results: Vec<(String, Result<Reading, Failure>)>,
    now: i64,
) -> Snapshot {
    let keep_ids: HashSet<&str> = results.iter().map(|(id, _)| id.as_str()).collect();
    let has_success = results.iter().any(|(_, r)| r.is_ok());
    let first_error = results.iter().find_map(|(_, r)| r.as_ref().err().copied());

    let snap = Snapshot {
        accounts: snap
            .accounts
            .into_iter()
            .filter(|a| a.source != source || keep_ids.contains(a.id.as_str()))
            .collect(),
        ..snap
    };
    let snap = results
        .into_iter()
        .fold(snap, |snap, (id, result)| match result {
            Ok(reading) => store::with_reading(snap, reading),
            Err(err) => refresh::with_account_error(snap, |a| a.id == id, err),
        });
    let error = first_error.filter(|_| !has_success);
    refresh::with_source_status(snap, source, error, now)
}

pub(crate) fn has_regions(source: Source) -> bool {
    matches!(source, Source::Kimi | Source::MiniMax)
}

fn parse_region(source: Source, raw: Option<&str>) -> Result<Option<Region>, KeyError> {
    match (has_regions(source), raw) {
        (false, _) | (true, None) => Ok(None),
        (true, Some(text)) => Region::parse(text).map(Some).ok_or(KeyError::Failed),
    }
}

pub(crate) fn is_valid_key(key: &str) -> bool {
    (MIN_KEY_LEN..=MAX_KEY_LEN).contains(&key.len())
        && key
            .bytes()
            .all(|b| (0x21..=0x7e).contains(&b) && b != b'"' && b != b'\\')
}

pub(crate) fn is_valid_id(source: Source, id: &str) -> bool {
    let Some(rest) = id
        .strip_prefix(source.as_str())
        .and_then(|s| s.strip_prefix(':'))
    else {
        return false;
    };
    let bytes = rest.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    bytes.iter().enumerate().all(|(i, &b)| match i {
        8 | 13 | 18 | 23 => b == b'-',
        _ => b.is_ascii_digit() || (b'a'..=b'f').contains(&b),
    })
}

pub(crate) fn parse_rfc3339(text: &str) -> Option<i64> {
    let dt = OffsetDateTime::parse(text, &Rfc3339).ok()?;
    let secs = dt.unix_timestamp() + i64::from(dt.nanosecond() >= 500_000_000);
    (secs > 0).then_some(secs)
}
