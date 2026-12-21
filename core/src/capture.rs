use std::io::{self, Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

use serde_json::{Map, Value};

use crate::antigravity;
use crate::clock;
use crate::merge::Trust;
use crate::model::{Reading, Source, Window};
use crate::store::{Store, with_reading};

const MAX_STDIN_BYTES: usize = 1024 * 1024;

pub fn run(state_dir: &Path, then: Option<&str>) -> ExitCode {
    let mut stdin = io::stdin();
    let mut buf = Vec::new();
    let read_ok = stdin
        .by_ref()
        .take((MAX_STDIN_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .is_ok();

    if read_ok && buf.len() <= MAX_STDIN_BYTES {
        // Capture failures must never break the status line or the wrapped command.
        let _ = save_payload(state_dir, &buf, clock::now_unix());
    }

    match then {
        Some(cmd) => run_then(cmd, &buf, buf.len() > MAX_STDIN_BYTES, &mut stdin),
        None => ExitCode::SUCCESS,
    }
}

pub fn parse_status_line(json: &Value, now: i64) -> Option<Reading> {
    let email = json.get("email")?.as_str()?.trim();
    if email.is_empty() {
        return None;
    }
    let quota = json.get("quota")?.as_object()?;

    let mut windows = Vec::new();
    for (id, val) in quota {
        let Some((group, kind)) = antigravity::bucket_spec(id) else {
            continue;
        };
        let Some(obj) = val.as_object() else {
            continue;
        };
        if let Some(window) = parse_quota_entry(group, kind, obj, now) {
            windows.push(window);
        }
    }
    if windows.is_empty() {
        return None;
    }

    Some(Reading {
        id: format!("gemini:{}", email.to_lowercase()),
        source: Source::Gemini,
        label: Some(email.to_string()),
        read_at: now,
        changed_at: now,
        is_current: true,
        windows,
    })
}

fn parse_quota_entry(
    group: &str,
    kind: crate::model::Kind,
    obj: &Map<String, Value>,
    now: i64,
) -> Option<Window> {
    let remaining = obj.get("remaining_fraction")?.as_f64()?;
    if !remaining.is_finite() {
        return None;
    }
    let resets_at = obj
        .get("reset_time")
        .and_then(Value::as_str)
        .and_then(antigravity::parse_reset_time)
        .or_else(|| parse_reset_in_seconds(obj, now));

    Some(Window {
        group: Some(group.to_string()),
        kind,
        used_percent: ((1.0 - remaining) * 100.0).clamp(0.0, 100.0),
        resets_at,
    })
}

fn parse_reset_in_seconds(obj: &Map<String, Value>, now: i64) -> Option<i64> {
    let secs = obj.get("reset_in_seconds")?.as_f64()?;
    if !secs.is_finite() || secs <= 0.0 {
        return None;
    }
    now.checked_add(secs.round() as i64)
}

fn save_payload(state_dir: &Path, bytes: &[u8], now: i64) -> io::Result<()> {
    let Ok(json) = serde_json::from_slice::<Value>(bytes) else {
        return Ok(());
    };
    let Some(reading) = parse_status_line(&json, now) else {
        return Ok(());
    };
    let id = reading.id.clone();
    let store = Store::open(state_dir.to_path_buf())?;
    store.update_if_changed(|snap| {
        let snap = with_reading(snap, reading, Trust::Session);
        antigravity::absorb_unknown(snap, &id)
    })?;
    Ok(())
}

fn run_then(cmd: &str, prefix: &[u8], has_more: bool, rest: &mut impl Read) -> ExitCode {
    let mut child = match Command::new("/bin/sh")
        .args(["-c", cmd])
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
    {
        Ok(c) => c,
        Err(err) => {
            eprintln!("quotabar-core: failed to run --then command: {err}");
            return ExitCode::from(127);
        }
    };

    if let Some(mut child_stdin) = child.stdin.take() {
        // Ignore BrokenPipe if the wrapped command exits without reading all of stdin.
        if child_stdin.write_all(prefix).is_ok() && has_more {
            let _ = io::copy(rest, &mut child_stdin);
        }
    }

    match child.wait() {
        Ok(status) => match status.code() {
            Some(code) => ExitCode::from(code as u8),
            None => ExitCode::from(128u8.saturating_add(status.signal().unwrap_or(1) as u8)),
        },
        Err(err) => {
            eprintln!("quotabar-core: failed waiting for --then command: {err}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::model::Kind;

    #[test]
    fn parse_status_line_reads_reset_time_and_reset_in_seconds() {
        let payload = json!({
            "email": "Alice@Example.com",
            "quota": {
                "gemini-5h": { "remaining_fraction": 0.8, "reset_in_seconds": 1800 },
                "gemini-weekly": { "remaining_fraction": 0.9, "reset_time": "2026-12-27T05:44:01Z" },
                "unknown-bucket": { "remaining_fraction": 0.5 }
            }
        });
        let reading = parse_status_line(&payload, 1_700_000_000).expect("parsed");
        assert_eq!(reading.id, "gemini:alice@example.com");
        assert_eq!(reading.label.as_deref(), Some("Alice@Example.com"));
        assert_eq!(reading.windows.len(), 2);

        let w5 = reading
            .windows
            .iter()
            .find(|w| w.kind == Kind::FiveHour)
            .expect("5h");
        assert!((w5.used_percent - 20.0).abs() < 1e-6);
        assert_eq!(w5.resets_at, Some(1_700_001_800));

        let ww = reading
            .windows
            .iter()
            .find(|w| w.kind == Kind::Weekly)
            .expect("weekly");
        assert_eq!(ww.resets_at, Some(1_798_350_241));
    }

    #[test]
    fn parse_status_line_rejects_missing_email_or_windows() {
        assert!(
            parse_status_line(
                &json!({"quota": {"gemini-5h": {"remaining_fraction": 0.5}}}),
                100
            )
            .is_none()
        );
        assert!(
            parse_status_line(
                &json!({"email": "   ", "quota": {"gemini-5h": {"remaining_fraction": 0.5}}}),
                100
            )
            .is_none()
        );
        assert!(parse_status_line(&json!({"email": "a@b.com", "quota": {}}), 100).is_none());
    }
}
