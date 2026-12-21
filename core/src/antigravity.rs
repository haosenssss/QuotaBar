use std::path::Path;
use std::time::Duration;

use serde_json::{Map, Value};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::model::{Kind, Reading, Snapshot, Source, Window};
use crate::process::Command;

pub const CLI_TIMEOUT: Duration = Duration::from_secs(60);
pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
const UNNAMED_ACCOUNT_ID: &str = "gemini:unknown";

pub fn usage_command(program: &Path, home: Option<&Path>) -> Command {
    command(program, &["usage", "--json"], home, CLI_TIMEOUT, false)
}

pub fn account_command(program: &Path, home: Option<&Path>) -> Command {
    command(program, &["login", "--status"], home, CLI_TIMEOUT, false)
}

pub fn login_command(program: &Path, home: &Path) -> Command {
    command(program, &["login"], Some(home), LOGIN_TIMEOUT, true)
}

fn command(
    program: &Path,
    arguments: &[&str],
    home: Option<&Path>,
    timeout: Duration,
    allows_browser: bool,
) -> Command {
    let mut environment = vec![(
        "AGY_CLI_DISABLE_AUTO_UPDATE".to_string(),
        "true".to_string(),
    )];
    if let Some(dir) = home {
        environment.push(("HOME".to_string(), dir.to_string_lossy().into_owned()));
        // This folder has no keychain: agy would make macOS ask for one at every token renewal.
        environment.push((
            "AGY_CLI_FORCE_FILE_TOKEN_STORAGE".to_string(),
            "true".to_string(),
        ));
    }
    Command {
        program: program.to_path_buf(),
        arguments: arguments.iter().map(|a| a.to_string()).collect(),
        environment,
        timeout,
        allows_browser,
        is_isolated: false,
        files: Vec::new(),
        stdin: None,
        ends_when: None,
    }
}

pub fn account_id(address: &str) -> String {
    format!("gemini:{}", address.to_lowercase())
}

/// Reads "Signed in as a@b.com (Google OAuth)."; other ways to sign in have no address.
pub fn parse_account(status: &str) -> Option<String> {
    let (_, rest) = status.split_once("Signed in as ")?;
    let address = rest.split_whitespace().next()?.trim_end_matches('.');
    address.contains('@').then(|| address.to_string())
}

pub fn reading(account: Option<String>, windows: Vec<Window>, now: i64) -> Reading {
    Reading {
        id: account
            .as_deref()
            .map_or_else(|| UNNAMED_ACCOUNT_ID.to_string(), account_id),
        source: Source::Gemini,
        label: account,
        read_at: now,
        changed_at: now,
        is_current: true,
        is_managed: false,
        last_error: None,
        balance: None,
        region: None,
        windows,
    }
}

/// The unnamed account is a stand-in until `agy` says who is signed in.
pub fn drop_unnamed(snapshot: Snapshot) -> Snapshot {
    Snapshot {
        accounts: snapshot
            .accounts
            .into_iter()
            .filter(|a| a.id != UNNAMED_ACCOUNT_ID)
            .collect(),
        ..snapshot
    }
}

pub fn parse_usage(json: &Value) -> Option<Vec<Window>> {
    if json.get("status").and_then(Value::as_str) != Some("SUCCESS") {
        return None;
    }
    let groups = json
        .get("command")?
        .get("data")?
        .get("groups")?
        .as_array()?;

    let mut windows = Vec::new();
    for group in groups {
        let Some(buckets) = group.get("buckets").and_then(Value::as_array) else {
            continue;
        };
        for bucket in buckets {
            if let Some(obj) = bucket.as_object()
                && let Some(window) = parse_bucket(obj)
            {
                windows.push(window);
            }
        }
    }
    (!windows.is_empty()).then_some(windows)
}

fn bucket_spec(id: &str) -> Option<(&'static str, Kind)> {
    match id {
        "gemini-5h" => Some(("gemini", Kind::FiveHour)),
        "gemini-weekly" => Some(("gemini", Kind::Weekly)),
        "3p-5h" => Some(("thirdParty", Kind::FiveHour)),
        "3p-weekly" => Some(("thirdParty", Kind::Weekly)),
        _ => None,
    }
}

fn parse_bucket(obj: &Map<String, Value>) -> Option<Window> {
    let (group, kind) = bucket_spec(obj.get("id")?.as_str()?)?;
    let remaining = obj.get("remaining_fraction")?.as_f64()?;
    if !remaining.is_finite() {
        return None;
    }
    let resets_at = obj
        .get("reset_time")
        .and_then(Value::as_str)
        .and_then(parse_reset_time);

    Some(Window {
        group: Some(group.to_string()),
        kind,
        used_percent: ((1.0 - remaining) * 100.0).clamp(0.0, 100.0),
        resets_at,
    })
}

fn parse_reset_time(s: &str) -> Option<i64> {
    let dt = OffsetDateTime::parse(s, &Rfc3339).ok()?;
    if dt.year() <= 1970 {
        return None;
    }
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

    const REAL_USAGE_FIXTURE: &str = r#"{
 "conversation_id": "",
 "status": "SUCCESS",
 "response": "Gemini Models\tWeekly Limit Remaining\t89%\t2026-12-27T05:44:01Z\nGemini Models\tFive Hour Limit Remaining\t87%\t2026-12-21T05:54:45Z\nClaude and GPT models\tWeekly Limit Remaining\t50%\t2026-12-27T13:28:29Z\nClaude and GPT models\tFive Hour Limit Remaining\t100%\t\n",
 "duration_seconds": 0,
 "num_turns": 0,
 "usage": {
  "input_tokens": 0,
  "output_tokens": 0,
  "thinking_tokens": 0,
  "cache_read_tokens": 0,
  "total_tokens": 0
 },
 "command": {
  "name": "usage",
  "data": {
   "description": "Within each group, models share a weekly limit and a 5-hour limit.",
   "groups": [
    {
     "name": "Gemini Models",
     "description": "Models within this group: Gemini Neon",
     "buckets": [
      {
       "id": "gemini-weekly",
       "name": "Weekly Limit Remaining",
       "description": "You have used some of your weekly limit.",
       "window": "weekly",
       "remaining_fraction": 0.8929590582847595,
       "reset_time": "2026-12-27T05:44:01Z"
      },
      {
       "id": "gemini-5h",
       "name": "Five Hour Limit Remaining",
       "description": "You have used some of your 5-hour limit.",
       "window": "5h",
       "remaining_fraction": 0.8735879063606262,
       "reset_time": "2026-12-21T05:54:45Z"
      }
     ]
    },
    {
     "name": "Claude and GPT models",
     "description": "Models within this group: Claude Opus 5.5, Claude Sonnet 5.5",
     "buckets": [
      {
       "id": "3p-weekly",
       "name": "Weekly Limit Remaining",
       "description": "You have used some of your weekly limit.",
       "window": "weekly",
       "remaining_fraction": 0.5,
       "reset_time": "2026-12-27T13:28:29Z"
      },
      {
       "id": "3p-5h",
       "name": "Five Hour Limit Remaining",
       "window": "5h",
       "remaining_fraction": 1
      }
     ]
    }
   ]
  }
 }
}"#;

    #[test]
    fn parse_usage_reads_both_groups() {
        let json: Value = serde_json::from_str(REAL_USAGE_FIXTURE).expect("valid fixture");
        let windows = parse_usage(&json).expect("parsed windows");
        assert_eq!(windows.len(), 4);

        let gem_w = windows
            .iter()
            .find(|w| w.group.as_deref() == Some("gemini") && w.kind == Kind::Weekly)
            .expect("gemini weekly");
        assert!((gem_w.used_percent - (1.0 - 0.8929590582847595) * 100.0).abs() < 1e-6);
        assert_eq!(gem_w.resets_at, Some(1798350241));

        let gem_5h = windows
            .iter()
            .find(|w| w.group.as_deref() == Some("gemini") && w.kind == Kind::FiveHour)
            .expect("gemini 5h");
        assert!((gem_5h.used_percent - (1.0 - 0.8735879063606262) * 100.0).abs() < 1e-6);
        assert_eq!(gem_5h.resets_at, Some(1797832485));

        let tp_w = windows
            .iter()
            .find(|w| w.group.as_deref() == Some("thirdParty") && w.kind == Kind::Weekly)
            .expect("3p weekly");
        assert!((tp_w.used_percent - 50.0).abs() < 1e-6);
        assert_eq!(tp_w.resets_at, Some(1798378109));

        let tp_5h = windows
            .iter()
            .find(|w| w.group.as_deref() == Some("thirdParty") && w.kind == Kind::FiveHour)
            .expect("3p 5h");
        assert!((tp_5h.used_percent - 0.0).abs() < 1e-6);
        assert_eq!(tp_5h.resets_at, None);
    }

    #[test]
    fn parse_usage_rejects_non_success_and_1970_reset() {
        let bad = json!({ "status": "ERROR", "command": { "data": { "groups": [] } } });
        assert!(parse_usage(&bad).is_none());

        let epoch = json!({
            "status": "SUCCESS",
            "command": {
                "data": {
                    "groups": [{
                        "buckets": [{
                            "id": "gemini-5h",
                            "remaining_fraction": 0.75,
                            "reset_time": "1970-01-01T00:00:00Z"
                        }, {
                            "id": "ignored-bucket",
                            "remaining_fraction": 0.5
                        }]
                    }]
                }
            }
        });
        let windows = parse_usage(&epoch).expect("parsed");
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].resets_at, None);
        assert!((windows[0].used_percent - 25.0).abs() < 1e-6);
    }

    #[test]
    fn parse_account_reads_only_addresses() {
        let google = "Signed in as Alice@Example.com (Google OAuth).\n";
        assert_eq!(parse_account(google).as_deref(), Some("Alice@Example.com"));
        assert_eq!(
            parse_account("Signed in as a@b.com.").as_deref(),
            Some("a@b.com")
        );
        assert_eq!(parse_account("Signed in with an API key."), None);
        assert_eq!(parse_account(""), None);
    }
}
