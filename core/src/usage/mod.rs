pub mod names;
pub mod parse;
pub mod rows;
pub mod scan;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::Path;

use serde::Serialize;

use crate::clock;
use crate::model::SCHEMA_VERSION;
use rows::{Row, UsageStore};

const WINDOW_DAYS: i64 = 190;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageReport {
    pub schema: u32,
    pub generated_at: i64,
    pub days: Vec<DayUsage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DayUsage {
    pub day: String,
    pub models: BTreeMap<String, u64>,
}

pub fn run(home: &Path, state_dir: &Path) -> io::Result<UsageReport> {
    let store = UsageStore::open(state_dir.to_path_buf())?;
    let _lock = store.lock()?;

    let mut row_map = store.read_rows()?;
    let mut file_map = store.read_files()?;
    let discovered = scan::discover(home);

    let mut rows_dirty = false;
    let mut files_dirty = false;
    let mut seen_paths = HashSet::with_capacity(discovered.len());

    for log_file in &discovered {
        let key = log_file.path.to_string_lossy().into_owned();
        seen_paths.insert(key.clone());
        let prev = file_map.get(&key);
        if let Some((next_state, changed)) = scan::scan_file(log_file, prev, &mut row_map) {
            if changed {
                rows_dirty = true;
            }
            if prev != Some(&next_state) {
                file_map.insert(key, next_state);
                files_dirty = true;
            }
        }
    }

    let before_len = file_map.len();
    file_map.retain(|path, _| seen_paths.contains(path));
    if file_map.len() != before_len {
        files_dirty = true;
    }

    // Persist rows before file offsets so a crash never skips unscanned bytes.
    if rows_dirty {
        store.write_rows(&row_map)?;
    }
    if files_dirty {
        store.write_files(&file_map)?;
    }

    let now = clock::now_unix();
    Ok(aggregate(&row_map, now))
}

fn aggregate(rows: &HashMap<u64, Row>, now: i64) -> UsageReport {
    let cutoff = parse::unix_to_local_day(now - WINDOW_DAYS * 86_400);
    let mut by_day: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();

    for row in rows.values() {
        if row.tokens == 0 {
            continue;
        }
        if let Some(ref min_day) = cutoff
            && row.day.as_str() < min_day.as_str()
        {
            continue;
        }
        let Some(model_name) = names::normalize(&row.model) else {
            continue;
        };
        let entry = by_day
            .entry(row.day.clone())
            .or_default()
            .entry(model_name)
            .or_insert(0);
        *entry = entry.saturating_add(row.tokens);
    }

    let days = by_day
        .into_iter()
        .filter(|(_, models)| !models.is_empty())
        .map(|(day, models)| DayUsage { day, models })
        .collect();

    UsageReport {
        schema: SCHEMA_VERSION,
        generated_at: now,
        days,
    }
}
