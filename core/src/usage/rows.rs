use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const PRIVATE_DIR_MODE: u32 = 0o700;
const FNV_OFFSET_BASIS: u64 = 0xcbf29ce484222325;
const FNV_PRIME: u64 = 0x100000001b3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub day: String,
    pub model: String,
    pub tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileState {
    pub size: u64,
    pub mtime_secs: i64,
    pub mtime_nanos: u32,
    pub offset: u64,
}

pub struct UsageStore {
    dir: PathBuf,
}

impl UsageStore {
    pub fn open(dir: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&dir)?;
        // Avoid touching directory metadata when mode is already 0700 to prevent watcher wakeups.
        if fs::metadata(&dir)?.permissions().mode() & 0o777 != PRIVATE_DIR_MODE {
            fs::set_permissions(&dir, fs::Permissions::from_mode(PRIVATE_DIR_MODE))?;
        }
        Ok(Self { dir })
    }

    pub fn lock(&self) -> io::Result<File> {
        let path = self.dir.join("usage.lock");
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .mode(0o600)
            .open(path)?;
        file.lock()?;
        Ok(file)
    }

    pub fn read_rows(&self) -> io::Result<HashMap<u64, Row>> {
        let path = self.dir.join("usage-rows.tsv");
        let file = match File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(HashMap::new()),
            Err(e) => return Err(e),
        };
        let mut rows = HashMap::new();
        let reader = BufReader::new(file);
        for line in reader.lines() {
            let Ok(line) = line else { break };
            if let Some((hash, row)) = parse_tsv_line(&line) {
                insert_max(&mut rows, hash, row);
            }
        }
        Ok(rows)
    }

    pub fn write_rows(&self, rows: &HashMap<u64, Row>) -> io::Result<()> {
        let mut sorted: Vec<(u64, &Row)> = rows.iter().map(|(&k, v)| (k, v)).collect();
        sorted.sort_unstable_by_key(|(k, _)| *k);

        let mut buf = Vec::with_capacity(sorted.len() * 48);
        for (hash, row) in sorted {
            let _ = writeln!(
                buf,
                "{hash:016x}\t{}\t{}\t{}",
                row.day, row.model, row.tokens
            );
        }
        write_atomic(&self.dir, "usage-rows.tsv", &buf)
    }

    pub fn read_files(&self) -> io::Result<BTreeMap<String, FileState>> {
        let path = self.dir.join("usage-files.json");
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(e) => return Err(e),
        };
        Ok(serde_json::from_slice(&bytes).unwrap_or_default())
    }

    pub fn write_files(&self, files: &BTreeMap<String, FileState>) -> io::Result<()> {
        let bytes = serde_json::to_vec(files).map_err(io::Error::other)?;
        write_atomic(&self.dir, "usage-files.json", &bytes)
    }
}

pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

pub fn merge_row(rows: &mut HashMap<u64, Row>, id: &str, row: Row) -> bool {
    let hash = fnv1a_64(id.as_bytes());
    insert_max(rows, hash, row)
}

fn insert_max(rows: &mut HashMap<u64, Row>, hash: u64, row: Row) -> bool {
    match rows.get_mut(&hash) {
        Some(existing) if row.tokens > existing.tokens => {
            *existing = row;
            true
        }
        Some(_) => false,
        None => {
            rows.insert(hash, row);
            true
        }
    }
}

fn parse_tsv_line(line: &str) -> Option<(u64, Row)> {
    let mut parts = line.split('\t');
    let hash = u64::from_str_radix(parts.next()?, 16).ok()?;
    let day = parts.next()?.to_string();
    let model = parts.next()?.to_string();
    let tokens = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() || day.len() != 10 {
        return None;
    }
    Some((hash, Row { day, model, tokens }))
}

fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let tmp = dir.join(format!("{name}.tmp-{}", std::process::id()));
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    // Enforce 0600 even if umask or an existing temp file had wider permissions.
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(tmp, dir.join(name))
}
