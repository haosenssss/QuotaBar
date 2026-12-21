use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::parse::{
    CodexParser, ParsedRow, parse_agy_line, parse_claude_line, parse_gemini_json_file,
    parse_gemini_jsonl_line, parse_opencode_json, parse_pi_line,
};
use super::rows::{FileState, Row, merge_row};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    Claude,
    Codex,
    Agy,
    GeminiJson,
    GeminiJsonl,
    OpenCode,
    Pi,
}

#[derive(Debug, Clone)]
pub struct LogFile {
    pub path: PathBuf,
    pub kind: LogKind,
    pub tag: String,
}

pub fn discover(home: &Path) -> Vec<LogFile> {
    let mut out = Vec::new();
    walk_ext(
        &home.join(".claude/projects"),
        "jsonl",
        LogKind::Claude,
        &mut out,
    );
    walk_ext(
        &home.join(".codex/sessions"),
        "jsonl",
        LogKind::Codex,
        &mut out,
    );
    walk_ext(
        &home.join(".codex/archived_sessions"),
        "jsonl",
        LogKind::Codex,
        &mut out,
    );
    discover_agy(&home.join(".gemini/antigravity-cli/brain"), &mut out);
    walk_gemini(&home.join(".gemini/tmp"), &mut out);
    discover_opencode(
        &home.join(".local/share/opencode/storage/message"),
        &mut out,
    );
    walk_ext(
        &home.join(".pi/agent/sessions"),
        "jsonl",
        LogKind::Pi,
        &mut out,
    );
    out
}

pub fn scan_file(
    file: &LogFile,
    prev: Option<&FileState>,
    rows: &mut HashMap<u64, Row>,
) -> Option<(FileState, bool)> {
    let meta = fs::metadata(&file.path).ok()?;
    let size = meta.len();
    let mtime_secs = meta.mtime();
    let mtime_nanos = u32::try_from(meta.mtime_nsec()).unwrap_or(0);

    if let Some(p) = prev
        && p.size == size
        && p.mtime_secs == mtime_secs
        && p.mtime_nanos == mtime_nanos
    {
        return None;
    }

    let (offset, rows_changed) = match file.kind {
        LogKind::Claude | LogKind::Agy | LogKind::GeminiJsonl | LogKind::Pi => {
            let start = prev
                .map(|p| p.offset)
                .filter(|&off| off <= size)
                .unwrap_or(0);
            scan_jsonl_incremental(file, start, rows)?
        }
        LogKind::Codex => scan_codex(file, rows)?,
        LogKind::GeminiJson | LogKind::OpenCode => (size, scan_json_whole(file, rows)?),
    };

    Some((
        FileState {
            size,
            mtime_secs,
            mtime_nanos,
            offset,
        },
        rows_changed,
    ))
}

fn scan_jsonl_incremental(
    file: &LogFile,
    start: u64,
    rows: &mut HashMap<u64, Row>,
) -> Option<(u64, bool)> {
    let mut f = File::open(&file.path).ok()?;
    if start > 0 {
        f.seek(SeekFrom::Start(start)).ok()?;
    }
    let mut reader = BufReader::with_capacity(64 * 1024, f);
    let mut buf = Vec::new();
    let mut offset = start;
    let mut changed = false;

    loop {
        buf.clear();
        let Ok(n) = reader.read_until(b'\n', &mut buf) else {
            break;
        };
        // Stop before an incomplete trailing line so it is parsed once finished.
        if n == 0 || buf.last() != Some(&b'\n') {
            break;
        }
        offset += n as u64;
        if let Some(parsed) = parse_incremental_line(file, &buf)
            && merge_row(rows, &parsed.id, parsed.row)
        {
            changed = true;
        }
    }
    Some((offset, changed))
}

fn parse_incremental_line(file: &LogFile, line: &[u8]) -> Option<ParsedRow> {
    match file.kind {
        LogKind::Claude => parse_claude_line(line),
        LogKind::Agy => parse_agy_line(&file.tag, line),
        LogKind::GeminiJsonl => parse_gemini_jsonl_line(&file.tag, line),
        LogKind::Pi => parse_pi_line(&file.tag, line),
        LogKind::Codex | LogKind::GeminiJson | LogKind::OpenCode => None,
    }
}

fn scan_codex(file: &LogFile, rows: &mut HashMap<u64, Row>) -> Option<(u64, bool)> {
    let f = File::open(&file.path).ok()?;
    let mut reader = BufReader::with_capacity(64 * 1024, f);
    let mut parser = CodexParser::default();
    let mut buf = Vec::new();
    let mut offset = 0u64;
    let mut changed = false;

    loop {
        buf.clear();
        let Ok(n) = reader.read_until(b'\n', &mut buf) else {
            break;
        };
        if n == 0 || buf.last() != Some(&b'\n') {
            break;
        }
        offset += n as u64;
        if let Some(parsed) = parser.parse_line(&file.tag, &buf)
            && merge_row(rows, &parsed.id, parsed.row)
        {
            changed = true;
        }
    }
    Some((offset, changed))
}

fn scan_json_whole(file: &LogFile, rows: &mut HashMap<u64, Row>) -> Option<bool> {
    let bytes = fs::read(&file.path).ok()?;
    let mut changed = false;
    match file.kind {
        LogKind::GeminiJson => {
            for parsed in parse_gemini_json_file(&file.tag, &bytes) {
                if merge_row(rows, &parsed.id, parsed.row) {
                    changed = true;
                }
            }
        }
        LogKind::OpenCode => {
            if let Some(parsed) = parse_opencode_json(&bytes)
                && merge_row(rows, &parsed.id, parsed.row)
            {
                changed = true;
            }
        }
        _ => {}
    }
    Some(changed)
}

fn walk_ext(dir: &Path, ext: &str, kind: LogKind, out: &mut Vec<LogFile>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            walk_ext(&path, ext, kind, out);
        } else if ft.is_file() && path.extension().and_then(|e| e.to_str()) == Some(ext) {
            out.push(LogFile {
                tag: file_name_string(&path),
                path,
                kind,
            });
        }
    }
}

fn discover_agy(brain_dir: &Path, out: &mut Vec<LogFile>) {
    let Ok(entries) = fs::read_dir(brain_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_dir() {
            continue;
        }
        let session_dir = entry.file_name().to_string_lossy().into_owned();
        let transcript = entry.path().join(".system_generated/logs/transcript.jsonl");
        if transcript.is_file() {
            out.push(LogFile {
                path: transcript,
                kind: LogKind::Agy,
                tag: session_dir,
            });
        }
    }
}

fn walk_gemini(dir: &Path, out: &mut Vec<LogFile>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            walk_gemini(&path, out);
        } else if ft.is_file() {
            let name = file_name_string(&path);
            if name.starts_with("session-") && name.ends_with(".json") {
                out.push(LogFile {
                    path,
                    kind: LogKind::GeminiJson,
                    tag: name,
                });
            } else if name.starts_with("session-") && name.ends_with(".jsonl") {
                out.push(LogFile {
                    path,
                    kind: LogKind::GeminiJsonl,
                    tag: name,
                });
            }
        }
    }
}

fn discover_opencode(msg_dir: &Path, out: &mut Vec<LogFile>) {
    let Ok(sessions) = fs::read_dir(msg_dir) else {
        return;
    };
    for session in sessions.flatten() {
        let Ok(ft) = session.file_type() else {
            continue;
        };
        if !ft.is_dir() {
            continue;
        }
        let Ok(files) = fs::read_dir(session.path()) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json")
                && file.file_type().is_ok_and(|t| t.is_file())
            {
                out.push(LogFile {
                    tag: file_name_string(&path),
                    path,
                    kind: LogKind::OpenCode,
                });
            }
        }
    }
}

fn file_name_string(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}
