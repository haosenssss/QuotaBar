use std::env;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

use crate::clock;
use crate::keys::{KeyError, KeyInput, parse_rfc3339};
use crate::model::{Failure, Kind, Reading, Source, Window};
use crate::process::{self, Command};

const DEFAULT_URL: &str = "https://opencode.ai/inference/go/v1/usage";
const CURL_TIMEOUT: Duration = Duration::from_secs(25);
const FIVE_HOUR_SECS: i64 = 18_000;
const CLOCK_TOLERANCE_SECS: i64 = 60;
const CURL_EXIT_TIMEOUT: i32 = 28;

const LIMITS: [(&str, Kind); 3] = [
    ("rolling", Kind::FiveHour),
    ("weekly", Kind::Weekly),
    ("monthly", Kind::Monthly),
];

pub(crate) fn query(input: &KeyInput) -> Result<Reading, KeyError> {
    let cmd = build_command(&input.key)?;
    let (status, output) = process::run_raw(&cmd).map_err(|err| match err {
        Failure::TimedOut => KeyError::TimedOut,
        _ => KeyError::Unreachable,
    })?;
    if !status.success() {
        return Err(if status.code() == Some(CURL_EXIT_TIMEOUT) {
            KeyError::TimedOut
        } else {
            KeyError::Unreachable
        });
    }
    parse_http_output(input, &output.stdout, clock::now_unix())
}

fn build_command(key: &str) -> Result<Command, KeyError> {
    let (url, enforce_https) = match env::var("QUOTABAR_OPENCODE_URL")
        .ok()
        .filter(|s| !s.is_empty())
    {
        Some(custom) => (custom, false),
        None => (DEFAULT_URL.to_string(), true),
    };
    if url.bytes().any(|b| b < 0x20 || b == b'"' || b == b'\\') {
        return Err(KeyError::Failed);
    }

    let mut arguments = vec![
        "--silent".to_string(),
        "--show-error".to_string(),
        "--max-time".to_string(),
        "20".to_string(),
    ];
    if enforce_https {
        arguments.push("--proto".to_string());
        arguments.push("=https".to_string());
    }
    arguments.extend([
        "--write-out".to_string(),
        "\n%{http_code}".to_string(),
        "--config".to_string(),
        "-".to_string(),
    ]);

    let stdin = format!("url = \"{url}\"\nheader = \"Authorization: Bearer {key}\"\n");
    Ok(Command {
        program: PathBuf::from("/usr/bin/curl"),
        arguments,
        environment: Vec::new(),
        timeout: CURL_TIMEOUT,
        allows_browser: false,
        is_isolated: true,
        files: Vec::new(),
        stdin: Some(stdin),
        ends_when: None,
    })
}

fn parse_http_output(input: &KeyInput, stdout: &str, now: i64) -> Result<Reading, KeyError> {
    let (body, code_text) = stdout.rsplit_once('\n').ok_or(KeyError::Failed)?;
    let code: u16 = code_text.trim().parse().map_err(|_| KeyError::Failed)?;
    match code {
        200..=299 => parse_usage(input, body, now),
        401 => Err(KeyError::Rejected),
        403 => Err(KeyError::NoPlan),
        429 | 500..=599 => Err(KeyError::Unreachable),
        _ => Err(KeyError::Failed),
    }
}

/// Before its first request the five-hour limit always "resets" five hours from now.
fn is_not_started(kind: Kind, used: f64, resets_at: i64, now: i64) -> bool {
    kind == Kind::FiveHour
        && used == 0.0
        && (resets_at - now - FIVE_HOUR_SECS).abs() <= CLOCK_TOLERANCE_SECS
}

fn parse_usage(input: &KeyInput, body: &str, now: i64) -> Result<Reading, KeyError> {
    let json: Value = serde_json::from_str(body).map_err(|_| KeyError::Failed)?;
    let usage = json
        .get("usage")
        .and_then(Value::as_object)
        .ok_or(KeyError::Failed)?;

    let mut windows = Vec::new();
    for (name, kind) in LIMITS {
        let Some(item) = usage.get(name).and_then(Value::as_object) else {
            continue;
        };
        let Some(used) = item
            .get("percent")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
        else {
            continue;
        };
        let resets_at = item
            .get("resetsAt")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339)
            .filter(|reset| !is_not_started(kind, used, *reset, now));
        windows.push(Window {
            group: None,
            kind,
            used_percent: used.clamp(0.0, 100.0),
            resets_at,
        });
    }
    if windows.is_empty() {
        return Err(KeyError::NoPlan);
    }
    Ok(Reading {
        id: input.id.clone(),
        source: Source::OpenCodeGo,
        label: input.label.clone(),
        read_at: now,
        changed_at: now,
        is_current: false,
        is_managed: true,
        last_error: None,
        balance: None,
        region: None,
        windows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_795_269_600; // 2026-11-21T14:00:00Z

    fn windows(body: &str) -> Vec<(Kind, f64, Option<i64>)> {
        let input = KeyInput {
            id: "openCodeGo:x".to_string(),
            label: None,
            key: "made-up-key".to_string(),
            region: None,
        };
        let Ok(reading) = parse_usage(&input, body, NOW) else {
            panic!("usage not read");
        };
        reading
            .windows
            .iter()
            .map(|w| (w.kind, w.used_percent, w.resets_at))
            .collect()
    }

    #[test]
    fn used_up_limit_is_still_shown() {
        // The example from OpenCode's own documentation.
        let body = r#"{"usage":{"rolling":{"status":"ok","percent":30,"resetsAt":"2026-11-21T15:00:00.000Z"},
            "weekly":{"status":"rate-limited","percent":100,"resetsAt":"2026-11-23T00:00:00.000Z"},
            "monthly":{"status":"ok","percent":50,"resetsAt":"2026-12-01T00:00:00.000Z"}}}"#;
        assert_eq!(
            windows(body),
            vec![
                (Kind::FiveHour, 30.0, Some(NOW + 3_600)),
                (Kind::Weekly, 100.0, Some(NOW + 34 * 3_600)),
                (Kind::Monthly, 50.0, Some(NOW + 226 * 3_600)),
            ]
        );
    }

    #[test]
    fn five_hours_that_have_not_started_have_no_reset() {
        // Until the first request, "rolling" always resets five hours from now.
        let unused = r#"{"usage":{"rolling":{"status":"ok","percent":0,"resetsAt":"2026-11-21T19:00:00.000Z"}}}"#;
        assert_eq!(windows(unused), vec![(Kind::FiveHour, 0.0, None)]);
        let started = r#"{"usage":{"rolling":{"status":"ok","percent":0,"resetsAt":"2026-11-21T18:30:00.000Z"}}}"#;
        assert_eq!(
            windows(started),
            vec![(Kind::FiveHour, 0.0, Some(NOW + 16_200))]
        );
    }
}
