use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::model::{Failure, Kind, Reading, Source, Window};
use crate::process::Command;
use crate::profile_dir::VerifiedProfileDir;

pub const CLI_TIMEOUT: Duration = Duration::from_secs(30);
pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
pub const LOGOUT_TIMEOUT: Duration = Duration::from_secs(15);
pub const FRESHNESS_GRACE_MS: i64 = 90_000;

const WINDOW_SPECS: [(&str, Option<&str>, Kind); 4] = [
    ("five_hour", None, Kind::FiveHour),
    ("seven_day", None, Kind::Weekly),
    ("seven_day_opus", Some("opus"), Kind::Weekly),
    ("seven_day_sonnet", Some("sonnet"), Kind::Weekly),
];

pub fn command(program: &Path, config_dir: Option<&Path>) -> Command {
    let mut environment = Vec::new();
    if let Some(dir) = config_dir {
        environment.push((
            "CLAUDE_CONFIG_DIR".to_string(),
            dir.to_string_lossy().into_owned(),
        ));
    }
    Command {
        program: program.to_path_buf(),
        arguments: vec![
            "-p".to_string(),
            "/usage".to_string(),
            "--output-format".to_string(),
            "json".to_string(),
            "--no-session-persistence".to_string(),
            "--setting-sources".to_string(),
            String::new(),
            "--tools".to_string(),
            String::new(),
            "--strict-mcp-config".to_string(),
            "--settings".to_string(),
            r#"{"disableAllHooks":true}"#.to_string(),
        ],
        environment,
        timeout: CLI_TIMEOUT,
        allows_browser: false,
        is_isolated: false,
        files: Vec::new(),
        stdin: None,
        ends_when: None,
    }
}

pub fn login_command(program: &Path, config_dir: &Path) -> Command {
    Command {
        program: program.to_path_buf(),
        arguments: vec!["auth".to_string(), "login".to_string()],
        environment: vec![(
            "CLAUDE_CONFIG_DIR".to_string(),
            config_dir.to_string_lossy().into_owned(),
        )],
        timeout: LOGIN_TIMEOUT,
        allows_browser: true,
        is_isolated: false,
        files: Vec::new(),
        stdin: None,
        ends_when: None,
    }
}

/// Requires a verified account folder so logout can never target the user's own sign-in.
pub fn logout_command(program: &Path, config_dir: &VerifiedProfileDir) -> Command {
    Command {
        program: program.to_path_buf(),
        arguments: vec!["auth".to_string(), "logout".to_string()],
        environment: vec![(
            "CLAUDE_CONFIG_DIR".to_string(),
            config_dir.as_given().to_string_lossy().into_owned(),
        )],
        timeout: LOGOUT_TIMEOUT,
        allows_browser: false,
        is_isolated: false,
        files: Vec::new(),
        stdin: None,
        ends_when: None,
    }
}

pub fn config_file(env: impl Fn(&str) -> Option<String>) -> PathBuf {
    if let Some(dir) = env("CLAUDE_CONFIG_DIR").filter(|s| !s.is_empty()) {
        return PathBuf::from(dir).join(".claude.json");
    }
    let home = env("HOME").unwrap_or_default();
    PathBuf::from(home).join(".claude.json")
}

pub fn read_cache_with_fetched_at(
    env: impl Fn(&str) -> Option<String>,
) -> Result<Option<(Reading, i64)>, Failure> {
    let path = config_file(env);
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Failure::Unreadable),
    };
    let json: Value = serde_json::from_slice(&bytes).map_err(|_| Failure::Unreadable)?;
    Ok(parse_cache_with_fetched_at(&json))
}

pub fn read_oauth_account(
    env: impl Fn(&str) -> Option<String>,
) -> Option<(String, Option<String>)> {
    let bytes = fs::read(config_file(env)).ok()?;
    let json: Value = serde_json::from_slice(&bytes).ok()?;
    let oauth = json.get("oauthAccount")?.as_object()?;
    let uuid = oauth
        .get("accountUuid")?
        .as_str()
        .filter(|s| !s.is_empty())?;
    let email = oauth
        .get("emailAddress")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from);
    Some((format!("claude:{uuid}"), email))
}

pub fn parse_cache(json: &Value) -> Option<Reading> {
    parse_cache_with_fetched_at(json).map(|(reading, _)| reading)
}

pub fn parse_cache_with_fetched_at(json: &Value) -> Option<(Reading, i64)> {
    let cache = json.get("cachedUsageUtilization")?.as_object()?;
    let account_uuid = cache
        .get("accountUuid")?
        .as_str()
        .filter(|s| !s.is_empty())?;
    let fetched_at_ms = parse_i64(cache.get("fetchedAtMs")?)?;
    let read_at = fetched_at_ms / 1000;
    let utilization = cache.get("utilization")?.as_object()?;

    let windows: Vec<Window> = WINDOW_SPECS
        .iter()
        .filter_map(|&(key, group, kind)| {
            let obj = utilization.get(key)?.as_object()?;
            parse_window(obj, group, kind)
        })
        .collect();
    if windows.is_empty() {
        return None;
    }

    let (label, is_current) = match_oauth_account(json, account_uuid);
    let reading = Reading {
        id: format!("claude:{account_uuid}"),
        source: Source::Claude,
        label,
        read_at,
        changed_at: read_at,
        is_current,
        is_managed: false,
        last_error: None,
        balance: None,
        region: None,
        windows,
    };
    Some((reading, fetched_at_ms))
}

fn match_oauth_account(json: &Value, account_uuid: &str) -> (Option<String>, bool) {
    let Some(oauth) = json.get("oauthAccount").and_then(Value::as_object) else {
        return (None, false);
    };
    let same_account = oauth.get("accountUuid").and_then(Value::as_str) == Some(account_uuid);
    if !same_account {
        return (None, false);
    }
    let label = oauth
        .get("emailAddress")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from);
    (label, true)
}

fn parse_window(obj: &Map<String, Value>, group: Option<&str>, kind: Kind) -> Option<Window> {
    let raw = obj
        .get("utilization_precise")
        .filter(|v| !v.is_null())
        .or_else(|| obj.get("utilization"))?
        .as_f64()?;
    if !raw.is_finite() {
        return None;
    }
    let resets_at = obj
        .get("resets_at")
        .and_then(Value::as_str)
        .and_then(parse_rfc3339_rounded);
    Some(Window {
        group: group.map(String::from),
        kind,
        used_percent: raw.clamp(0.0, 100.0),
        resets_at,
    })
}

fn parse_i64(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_f64().filter(|f| f.is_finite()).map(|f| f as i64))
}

fn parse_rfc3339_rounded(s: &str) -> Option<i64> {
    let dt = OffsetDateTime::parse(s, &Rfc3339).ok()?;
    let secs = dt.unix_timestamp();
    Some(if dt.nanosecond() >= 500_000_000 {
        secs + 1
    } else {
        secs
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::model::{Kind, Source};

    #[test]
    fn config_file_prefers_claude_config_dir() {
        let p = config_file(|k| match k {
            "CLAUDE_CONFIG_DIR" => Some("/tmp/custom-claude".to_string()),
            "HOME" => Some("/tmp/home".to_string()),
            _ => None,
        });
        assert_eq!(p, PathBuf::from("/tmp/custom-claude/.claude.json"));

        let fallback = config_file(|k| match k {
            "HOME" => Some("/tmp/home".to_string()),
            _ => None,
        });
        assert_eq!(fallback, PathBuf::from("/tmp/home/.claude.json"));
    }

    #[test]
    fn parse_cache_reads_precise_values() {
        let data = json!({
            "oauthAccount": {
                "accountUuid": "uuid-1",
                "emailAddress": "a@b.com"
            },
            "cachedUsageUtilization": {
                "accountUuid": "uuid-1",
                "fetchedAtMs": 1797844771999_i64,
                "utilization": {
        "five_hour": {
                    "utilization": 46,
                    "utilization_precise": 45.2,
                    "resets_at": "2026-12-21T09:50:00.719034+00:00"
                },
                "seven_day": {
                    "utilization": 12,
                    "resets_at": "2026-12-27T09:50:00.200000+00:00"
                },
                "seven_day_opus": {
                    "utilization_precise": 105.0,
                    "resets_at": null
                },
                "seven_day_sonnet": {
                    "utilization_precise": -2.0
                }
                }
            }
        });

        let reading = parse_cache(&data).expect("expected reading");
        assert_eq!(reading.id, "claude:uuid-1");
        assert_eq!(reading.source, Source::Claude);
        assert_eq!(reading.label.as_deref(), Some("a@b.com"));
        assert!(reading.is_current);
        assert_eq!(reading.read_at, 1797844771);
        assert_eq!(reading.changed_at, 1797844771);
        assert_eq!(reading.windows.len(), 4);

        assert_eq!(reading.windows[0].group, None);
        assert_eq!(reading.windows[0].kind, Kind::FiveHour);
        assert_eq!(reading.windows[0].used_percent, 45.2);
        assert_eq!(reading.windows[0].resets_at, Some(1797846601));

        assert_eq!(reading.windows[1].group, None);
        assert_eq!(reading.windows[1].kind, Kind::Weekly);
        assert_eq!(reading.windows[1].used_percent, 12.0);
        assert_eq!(reading.windows[1].resets_at, Some(1798365000));

        assert_eq!(reading.windows[2].group.as_deref(), Some("opus"));
        assert_eq!(reading.windows[2].kind, Kind::Weekly);
        assert_eq!(reading.windows[2].used_percent, 100.0);
        assert_eq!(reading.windows[2].resets_at, None);

        assert_eq!(reading.windows[3].group.as_deref(), Some("sonnet"));
        assert_eq!(reading.windows[3].kind, Kind::Weekly);
        assert_eq!(reading.windows[3].used_percent, 0.0);
        assert_eq!(reading.windows[3].resets_at, None);
    }

    #[test]
    fn parse_cache_drops_label_when_account_differs() {
        let data = json!({
            "oauthAccount": {
                "accountUuid": "uuid-other",
                "emailAddress": "other@b.com"
            },
            "cachedUsageUtilization": {
                "accountUuid": "uuid-1",
                "fetchedAtMs": 1797844771000_i64,
                "utilization": {
        "five_hour": {
                    "utilization": 20,
                    "resets_at": "2026-12-21T09:50:00+00:00"
                }
                }
            }
        });

        let reading = parse_cache(&data).expect("expected reading");
        assert_eq!(reading.id, "claude:uuid-1");
        assert_eq!(reading.label, None);
        assert!(!reading.is_current);
    }

    #[test]
    fn parse_cache_returns_none_without_windows() {
        let data = json!({
            "oauthAccount": {
                "accountUuid": "uuid-1",
                "emailAddress": "a@b.com"
            },
            "cachedUsageUtilization": {
                "accountUuid": "uuid-1",
                "fetchedAtMs": 1797844771000_i64,
                "utilization": { "five_hour": null }
            }
        });

        assert!(parse_cache(&data).is_none());
    }
}
