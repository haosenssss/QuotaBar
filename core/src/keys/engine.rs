use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::clock;
use crate::keys::{KeyError, KeyInput, Region, parse_rfc3339};
use crate::model::{Failure, Kind, Reading, Source, Window};
use crate::process::{self, Command};

const ENGINE_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_ON_PROVIDERS: [&str; 4] = ["anthropic", "openai", "zai", "openrouter"];
const FIVE_HOUR_SECS: i64 = 18_000;
const WEEKLY_SECS: i64 = 604_800;
const MIN_MONTH_SECS: i64 = 28 * 86_400;
const MAX_MONTH_SECS: i64 = 31 * 86_400;

pub(crate) fn locate_engine() -> Option<PathBuf> {
    if let Some(override_path) = env::var("QUOTABAR_ENGINE").ok().filter(|s| !s.is_empty()) {
        let path = PathBuf::from(override_path);
        return is_executable(&path).then_some(path);
    }
    let sibling = env::current_exe().ok()?.parent()?.join("ai-usagebar");
    is_executable(&sibling).then_some(sibling)
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path)
        .map(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0))
        .unwrap_or(false)
}

fn provider_spec(source: Source) -> Option<(&'static str, &'static str)> {
    match source {
        Source::Kimi => Some(("kimi", "KIMI_API_KEY")),
        Source::Glm => Some(("zai", "ZAI_API_KEY")),
        Source::MiniMax => Some(("minimax", "MINIMAX_API_KEY")),
        Source::DeepSeek => Some(("deepseek", "DEEPSEEK_API_KEY")),
        Source::OpenRouter => Some(("openrouter", "OPENROUTER_API_KEY")),
        _ => None,
    }
}

fn config_toml(provider: &str, region: Option<Region>) -> String {
    let mut out = String::from("[ui]\nprovider_status = false\n");
    for name in DEFAULT_ON_PROVIDERS {
        if name != provider {
            out.push_str(&format!("\n[{name}]\nenabled = false\n"));
        }
    }
    out.push_str(&format!("\n[{provider}]\nenabled = true\n"));
    if let Some(region) = region {
        out.push_str(&format!("region = \"{}\"\n", region.as_str()));
    }
    out
}

pub(crate) fn query(
    program: &Path,
    source: Source,
    input: &KeyInput,
    region: Option<Region>,
) -> Result<Reading, KeyError> {
    let (provider, env_var) = provider_spec(source).ok_or(KeyError::Failed)?;
    let cmd = Command {
        program: program.to_path_buf(),
        arguments: vec![
            "--config".to_string(),
            "config.toml".to_string(),
            "usage".to_string(),
            "--json".to_string(),
        ],
        environment: vec![(env_var.to_string(), input.key.clone())],
        timeout: ENGINE_TIMEOUT,
        allows_browser: false,
        is_isolated: true,
        files: vec![("config.toml".to_string(), config_toml(provider, region))],
        stdin: None,
        ends_when: None,
    };

    let (_, output) = process::run_raw(&cmd).map_err(|err| match err {
        Failure::NotInstalled => KeyError::NotInstalled,
        Failure::TimedOut => KeyError::TimedOut,
        _ => KeyError::Failed,
    })?;
    parse_response(source, input, region, &output.stdout, clock::now_unix())
}

fn parse_response(
    source: Source,
    input: &KeyInput,
    region: Option<Region>,
    stdout: &str,
    now: i64,
) -> Result<Reading, KeyError> {
    let json: Value = serde_json::from_str(stdout).map_err(|_| KeyError::Failed)?;
    let entry = json
        .get("entries")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .ok_or(KeyError::Failed)?;

    if entry.get("stale").and_then(Value::as_bool) == Some(true) {
        return Err(KeyError::Failed);
    }
    if let Some(err_msg) = entry
        .get("error")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        return Err(classify_error(err_msg));
    }
    if entry.get("status").and_then(Value::as_str) != Some("ready") {
        return Err(KeyError::Failed);
    }

    let windows = parse_metrics(entry);
    let balance = parse_balance(source, entry);
    if windows.is_empty() && balance.is_none() {
        return Err(KeyError::NoPlan);
    }
    Ok(Reading {
        id: input.id.clone(),
        source,
        label: input.label.clone(),
        read_at: now,
        changed_at: now,
        is_current: false,
        is_managed: true,
        last_error: None,
        balance,
        region: region.map(|r| r.as_str().to_string()),
        windows,
    })
}

fn classify_error(msg: &str) -> KeyError {
    if msg.starts_with("HTTP 401") || msg.starts_with("HTTP 403") || msg.contains("(code 401") {
        KeyError::Rejected
    } else if is_http_5xx(msg)
        || msg.starts_with("HTTP 429")
        || msg.starts_with("network transport error")
    {
        KeyError::Unreachable
    } else {
        KeyError::Failed
    }
}

fn is_http_5xx(msg: &str) -> bool {
    let bytes = msg.as_bytes();
    msg.starts_with("HTTP 5")
        && bytes.len() >= 8
        && bytes[6].is_ascii_digit()
        && bytes[7].is_ascii_digit()
}

fn parse_metrics(entry: &Value) -> Vec<Window> {
    let Some(metrics) = entry.get("metrics").and_then(Value::as_array) else {
        return Vec::new();
    };
    metrics.iter().filter_map(parse_metric).collect()
}

fn parse_metric(metric: &Value) -> Option<Window> {
    let label = metric.get("label").and_then(Value::as_str).unwrap_or("");
    let lower = label.to_ascii_lowercase();
    if lower.contains("mcp") || lower.contains("video") {
        return None;
    }
    let kind = match metric.get("window_secs").and_then(Value::as_i64) {
        Some(FIVE_HOUR_SECS) => Kind::FiveHour,
        Some(WEEKLY_SECS) => Kind::Weekly,
        Some(s) if (MIN_MONTH_SECS..=MAX_MONTH_SECS).contains(&s) => Kind::Monthly,
        Some(_) => return None,
        None if lower.contains("month") => Kind::Monthly,
        None => return None,
    };
    let used = metric
        .get("percent_precise")
        .and_then(Value::as_f64)
        .or_else(|| metric.get("percent").and_then(Value::as_f64))?;
    if !used.is_finite() {
        return None;
    }
    let resets_at = metric
        .get("reset_at")
        .and_then(Value::as_str)
        .and_then(parse_rfc3339);
    Some(Window {
        group: None,
        kind,
        used_percent: used.clamp(0.0, 100.0),
        resets_at,
    })
}

fn parse_balance(source: Source, entry: &Value) -> Option<String> {
    match source {
        Source::DeepSeek => entry
            .get("sections")?
            .as_array()?
            .iter()
            .find(|s| {
                s.get("type").and_then(Value::as_str) == Some("text")
                    && s.get("label")
                        .and_then(Value::as_str)
                        .is_some_and(|l| l.eq_ignore_ascii_case("Balance"))
            })
            .and_then(|s| s.get("value").and_then(Value::as_str))
            .filter(|v| !v.is_empty())
            .map(String::from),
        Source::OpenRouter => entry
            .get("metrics")?
            .as_array()?
            .iter()
            .find(|m| {
                m.get("label")
                    .and_then(Value::as_str)
                    .is_some_and(|l| l.eq_ignore_ascii_case("Credit balance"))
            })
            .and_then(|m| m.get("value").and_then(Value::as_str))
            .filter(|v| !v.is_empty())
            .map(String::from),
        _ => None,
    }
}
