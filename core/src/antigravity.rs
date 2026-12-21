use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Map, Value};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::model::{Kind, Reading, Snapshot, Source, Window};
use crate::process::Command;

pub const CLI_TIMEOUT: Duration = Duration::from_secs(60);
const WEEKLY_TOLERANCE_SECS: i64 = 120;
const UNKNOWN_ACCOUNT_ID: &str = "gemini:unknown";

pub fn command(program: PathBuf) -> Command {
    Command {
        program,
        arguments: vec!["usage".to_string(), "--json".to_string()],
        environment: vec![(
            "AGY_CLI_DISABLE_AUTO_UPDATE".to_string(),
            "true".to_string(),
        )],
        timeout: CLI_TIMEOUT,
    }
}

pub fn parse_usage(json: &Value, _now: i64) -> Option<Vec<Window>> {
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

pub fn identify(accounts: &[Reading], windows: &[Window]) -> String {
    let new_gem = weekly_reset(windows, "gemini");
    let new_tp = weekly_reset(windows, "thirdParty");
    if new_gem.is_none() && new_tp.is_none() {
        return UNKNOWN_ACCOUNT_ID.to_string();
    }

    let matches: Vec<&Reading> = accounts
        .iter()
        .filter(|acc| {
            acc.source == Source::Gemini
                && acc.id.starts_with("gemini:")
                && acc.id != UNKNOWN_ACCOUNT_ID
                && weekly_resets_match(&acc.windows, new_gem, new_tp)
        })
        .collect();

    if matches.len() == 1 {
        matches[0].id.clone()
    } else {
        UNKNOWN_ACCOUNT_ID.to_string()
    }
}

pub fn absorb_unknown(snapshot: Snapshot, account_id: &str) -> Snapshot {
    if account_id == UNKNOWN_ACCOUNT_ID || !account_id.starts_with("gemini:") {
        return snapshot;
    }
    let Some(named) = snapshot
        .accounts
        .iter()
        .find(|a| a.id == account_id && a.source == Source::Gemini)
    else {
        return snapshot;
    };
    let named_gem = weekly_reset(&named.windows, "gemini");
    let named_tp = weekly_reset(&named.windows, "thirdParty");
    if named_gem.is_none() && named_tp.is_none() {
        return snapshot;
    }
    let accounts = snapshot
        .accounts
        .into_iter()
        .filter(|acc| {
            !(acc.id == UNKNOWN_ACCOUNT_ID
                && acc.source == Source::Gemini
                && weekly_resets_match(&acc.windows, named_gem, named_tp))
        })
        .collect();
    Snapshot {
        schema: snapshot.schema,
        accounts,
        sources: snapshot.sources,
    }
}

pub(crate) fn bucket_spec(id: &str) -> Option<(&'static str, Kind)> {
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

pub(crate) fn parse_reset_time(s: &str) -> Option<i64> {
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

fn weekly_reset(windows: &[Window], group: &str) -> Option<i64> {
    windows
        .iter()
        .find(|w| w.group.as_deref() == Some(group) && w.kind == Kind::Weekly)
        .and_then(|w| w.resets_at)
}

fn weekly_resets_match(acc_windows: &[Window], new_gem: Option<i64>, new_tp: Option<i64>) -> bool {
    let pairs = [
        (weekly_reset(acc_windows, "gemini"), new_gem),
        (weekly_reset(acc_windows, "thirdParty"), new_tp),
    ];
    let mut matched = false;
    for (a, b) in pairs {
        if let (Some(x), Some(y)) = (a, b) {
            if (x - y).abs() <= WEEKLY_TOLERANCE_SECS {
                matched = true;
            } else {
                return false;
            }
        }
    }
    matched
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::model::{Kind, Source};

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

    fn gemini_account(id: &str, gem_weekly: Option<i64>, tp_weekly: Option<i64>) -> Reading {
        let mut windows = Vec::new();
        if gem_weekly.is_some() {
            windows.push(Window {
                group: Some("gemini".to_string()),
                kind: Kind::Weekly,
                used_percent: 10.0,
                resets_at: gem_weekly,
            });
        }
        if tp_weekly.is_some() {
            windows.push(Window {
                group: Some("thirdParty".to_string()),
                kind: Kind::Weekly,
                used_percent: 50.0,
                resets_at: tp_weekly,
            });
        }
        Reading {
            id: id.to_string(),
            source: Source::Gemini,
            label: Some(id.trim_start_matches("gemini:").to_string()),
            read_at: 1797800000,
            changed_at: 1797800000,
            is_current: false,
            windows,
        }
    }

    #[test]
    fn parse_usage_reads_both_groups() {
        let json: Value = serde_json::from_str(REAL_USAGE_FIXTURE).expect("valid fixture");
        let windows = parse_usage(&json, 1797840000).expect("parsed windows");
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
        assert!(parse_usage(&bad, 1797840000).is_none());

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
        let windows = parse_usage(&epoch, 1797840000).expect("parsed");
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].resets_at, None);
        assert!((windows[0].used_percent - 25.0).abs() < 1e-6);
    }

    #[test]
    fn identify_matches_weekly_reset() {
        let accounts = vec![
            gemini_account(
                "gemini:alice@example.com",
                Some(1798350200),
                Some(1798378100),
            ),
            gemini_account("gemini:bob@example.com", Some(1798400000), Some(1798420000)),
        ];
        let windows = vec![
            Window {
                group: Some("gemini".to_string()),
                kind: Kind::Weekly,
                used_percent: 12.0,
                resets_at: Some(1798350241),
            },
            Window {
                group: Some("thirdParty".to_string()),
                kind: Kind::Weekly,
                used_percent: 50.0,
                resets_at: Some(1798378109),
            },
        ];
        assert_eq!(identify(&accounts, &windows), "gemini:alice@example.com");
    }

    #[test]
    fn identify_is_unknown_when_two_accounts_match() {
        let accounts = vec![
            gemini_account("gemini:alice@example.com", Some(1798350200), None),
            gemini_account("gemini:bob@example.com", Some(1798350260), None),
        ];
        let windows = vec![Window {
            group: Some("gemini".to_string()),
            kind: Kind::Weekly,
            used_percent: 12.0,
            resets_at: Some(1798350241),
        }];
        assert_eq!(identify(&accounts, &windows), "gemini:unknown");
    }

    #[test]
    fn identify_is_unknown_without_accounts() {
        let windows = vec![Window {
            group: Some("gemini".to_string()),
            kind: Kind::Weekly,
            used_percent: 12.0,
            resets_at: Some(1798350241),
        }];
        assert_eq!(identify(&[], &windows), "gemini:unknown");
    }
}
