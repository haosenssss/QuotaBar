use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use quotabar_core::merge::Trust;
use quotabar_core::model::{Failure, Kind, Reading, Snapshot, Source, Window};
use quotabar_core::store::{Store, with_reading};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "quotabar-refresh-int-{}-{}-{}",
        name,
        std::process::id(),
        id
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write script");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    path
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_millis() as i64
}

fn claude_cache_json(fetched_at_ms: i64, used: f64) -> String {
    format!(
        r#"{{
  "oauthAccount": {{
    "accountUuid": "uuid-1",
    "emailAddress": "a@b.com"
  }},
  "cachedUsageUtilization": {{
    "accountUuid": "uuid-1",
    "fetchedAtMs": {fetched_at_ms},
    "utilization": {{
      "five_hour": {{
        "utilization": 46,
        "utilization_precise": {used},
        "resets_at": "2026-12-21T09:50:00.719034+00:00"
      }},
      "seven_day": {{
        "utilization": 12,
        "resets_at": "2026-12-27T09:50:00+00:00"
      }}
    }}
  }}
}}"#
    )
}

#[test]
fn refresh_claude_updates_reading() {
    let root = temp_dir("claude-ok");
    let state_dir = root.join("state");
    let claude_dir = root.join("claude");
    fs::create_dir_all(&claude_dir).expect("claude dir");

    let fetched_ms = now_ms();
    let payload = claude_cache_json(fetched_ms, 45.2);
    let payload_file = root.join("payload.json");
    fs::write(&payload_file, &payload).expect("write payload");

    let args_log = root.join("args.txt");
    let fake_claude = write_script(
        &root,
        "fake-claude",
        &format!(
            "printf '%s\\n' \"$@\" > '{}'\ncp '{}' \"$CLAUDE_CONFIG_DIR/.claude.json\"\necho '{{}}'",
            args_log.display(),
            payload_file.display()
        ),
    );

    let bin = env!("CARGO_BIN_EXE_quotabar-core");
    let out = Command::new(bin)
        .args(["refresh", "claude"])
        .env("HOME", &root)
        .env("QUOTABAR_HOME", &state_dir)
        .env("CLAUDE_CONFIG_DIR", &claude_dir)
        .env("QUOTABAR_CLAUDE", &fake_claude)
        .output()
        .expect("run refresh claude");

    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("parse snapshot");
    assert_eq!(snap.accounts.len(), 1);
    assert_eq!(snap.accounts[0].id, "claude:uuid-1");
    assert_eq!(snap.accounts[0].windows[0].used_percent, 45.2);

    let status = snap
        .sources
        .iter()
        .find(|s| s.source == Source::Claude)
        .expect("claude status");
    assert!(status.is_installed);
    assert_eq!(status.failures, 0);
    assert_eq!(status.last_error, None);
    assert!(status.last_attempt_at.is_some());
    assert!(status.last_success_at.is_some());

    let logged_args: Vec<String> = fs::read_to_string(&args_log)
        .expect("read args")
        .lines()
        .map(String::from)
        .collect();
    assert_eq!(
        logged_args,
        vec![
            "-p",
            "/usage",
            "--output-format",
            "json",
            "--no-session-persistence",
            "--setting-sources",
            "",
            "--tools",
            "",
            "--strict-mcp-config",
            "--settings",
            r#"{"disableAllHooks":true}"#,
        ]
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn refresh_claude_reports_not_updated() {
    let root = temp_dir("claude-stale");
    let state_dir = root.join("state");
    let claude_dir = root.join("claude");
    fs::create_dir_all(&claude_dir).expect("claude dir");

    let one_hour_ago_ms = now_ms() - 3_600_000;
    fs::write(
        claude_dir.join(".claude.json"),
        claude_cache_json(one_hour_ago_ms, 33.0),
    )
    .expect("write stale cache");

    let bin = env!("CARGO_BIN_EXE_quotabar-core");
    let seed = Command::new(bin)
        .arg("snapshot")
        .env("HOME", &root)
        .env("QUOTABAR_HOME", &state_dir)
        .env("CLAUDE_CONFIG_DIR", &claude_dir)
        .output()
        .expect("seed snapshot");
    assert!(seed.status.success());
    let before: Snapshot = serde_json::from_slice(&seed.stdout).expect("before snap");
    assert_eq!(before.accounts.len(), 1);
    let old_read_at = before.accounts[0].read_at;

    // Fake claude exits 0 without touching .claude.json.
    let fake_claude = write_script(&root, "fake-claude", "echo '{}'");

    let out = Command::new(bin)
        .args(["refresh", "claude"])
        .env("HOME", &root)
        .env("QUOTABAR_HOME", &state_dir)
        .env("CLAUDE_CONFIG_DIR", &claude_dir)
        .env("QUOTABAR_CLAUDE", &fake_claude)
        .output()
        .expect("run refresh claude");

    assert!(out.status.success());
    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("after snap");
    assert_eq!(snap.accounts.len(), 1);
    assert_eq!(snap.accounts[0].read_at, old_read_at);
    assert_eq!(snap.accounts[0].windows[0].used_percent, 33.0);

    let status = snap
        .sources
        .iter()
        .find(|s| s.source == Source::Claude)
        .expect("claude status");
    assert!(status.is_installed);
    assert_eq!(status.failures, 1);
    assert_eq!(status.last_error, Some(Failure::NotUpdated));
    assert!(status.last_attempt_at.is_some());
    assert_eq!(status.last_success_at, None);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn refresh_reports_signed_out_and_keeps_old_numbers() {
    let root = temp_dir("signed-out");
    let state_dir = root.join("state");
    let claude_dir = root.join("claude");
    fs::create_dir_all(&claude_dir).expect("claude dir");

    let one_hour_ago_ms = now_ms() - 3_600_000;
    fs::write(
        claude_dir.join(".claude.json"),
        claude_cache_json(one_hour_ago_ms, 55.5),
    )
    .expect("write cache");

    let bin = env!("CARGO_BIN_EXE_quotabar-core");
    let seed = Command::new(bin)
        .arg("snapshot")
        .env("HOME", &root)
        .env("QUOTABAR_HOME", &state_dir)
        .env("CLAUDE_CONFIG_DIR", &claude_dir)
        .output()
        .expect("seed snapshot");
    assert!(seed.status.success());
    let before: Snapshot = serde_json::from_slice(&seed.stdout).expect("before snap");

    let fake_claude = write_script(
        &root,
        "fake-claude",
        "echo 'Not logged in. Please run /login' >&2\nexit 1",
    );

    let out = Command::new(bin)
        .args(["refresh", "claude"])
        .env("HOME", &root)
        .env("QUOTABAR_HOME", &state_dir)
        .env("CLAUDE_CONFIG_DIR", &claude_dir)
        .env("QUOTABAR_CLAUDE", &fake_claude)
        .output()
        .expect("run refresh claude");

    assert!(out.status.success());
    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("after snap");
    assert_eq!(snap.accounts, before.accounts);

    let status = snap
        .sources
        .iter()
        .find(|s| s.source == Source::Claude)
        .expect("claude status");
    assert!(status.is_installed);
    assert_eq!(status.failures, 1);
    assert_eq!(status.last_error, Some(Failure::SignedOut));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn refresh_recognizes_signed_out_even_when_the_cli_exits_cleanly() {
    let root = temp_dir("signed-out-clean");
    let claude = write_script(&root, "claude", "echo 'Not logged in. Please run /login'");
    let agy = write_script(
        &root,
        "agy",
        r#"echo '{"status":"ERROR","response":"You are not signed in"}'"#,
    );
    for source in ["claude", "gemini"] {
        let out = Command::new(env!("CARGO_BIN_EXE_quotabar-core"))
            .args(["refresh", source])
            .env("HOME", &root)
            .env("CLAUDE_CONFIG_DIR", &root)
            .env("QUOTABAR_HOME", root.join("state"))
            .env("QUOTABAR_CLAUDE", &claude)
            .env("QUOTABAR_AGY", &agy)
            .output()
            .expect("run refresh");
        let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("parse snap");
        let status = snap.sources.last().expect("status");
        assert_eq!(status.last_error, Some(Failure::SignedOut), "{source}");
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn refresh_reports_not_installed() {
    let root = temp_dir("not-installed");
    let state_dir = root.join("state");
    let missing = root.join("does-not-exist");

    let bin = env!("CARGO_BIN_EXE_quotabar-core");
    let out = Command::new(bin)
        .args(["refresh", "claude"])
        .env("HOME", &root)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_CLAUDE", &missing)
        .output()
        .expect("run refresh claude");

    assert!(out.status.success());
    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("parse snap");
    let status = snap
        .sources
        .iter()
        .find(|s| s.source == Source::Claude)
        .expect("claude status");
    assert!(!status.is_installed);
    assert_eq!(status.failures, 1);
    assert_eq!(status.last_error, Some(Failure::NotInstalled));
    assert!(status.last_attempt_at.is_some());
    assert_eq!(status.last_success_at, None);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn refresh_gemini_updates_reading_and_matches_account() {
    let root = temp_dir("gemini-ok");
    let state_dir = root.join("state");

    // Seed an existing Gemini account whose weekly reset matches the fixture within 120s.
    let store = Store::open(state_dir.clone()).expect("open store");
    let seeded = Reading {
        id: "gemini:alice@example.com".to_string(),
        source: Source::Gemini,
        label: Some("alice@example.com".to_string()),
        read_at: 1797800000,
        changed_at: 1797800000,
        is_current: false,
        windows: vec![Window {
            group: Some("gemini".to_string()),
            kind: Kind::Weekly,
            used_percent: 5.0,
            resets_at: Some(1798350200),
        }],
    };
    store
        .update(|s| with_reading(s, seeded, Trust::Session))
        .expect("seed store");

    let fixture = r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-weekly","remaining_fraction":0.8929590582847595,"reset_time":"2026-12-27T05:44:01Z"},{"id":"gemini-5h","remaining_fraction":0.8735879063606262,"reset_time":"2026-12-21T05:54:45Z"}]},{"name":"Claude and GPT models","buckets":[{"id":"3p-weekly","remaining_fraction":0.5,"reset_time":"2026-12-27T13:28:29Z"},{"id":"3p-5h","remaining_fraction":1}]}]}}}"#;
    let fixture_file = root.join("agy-usage.json");
    fs::write(&fixture_file, fixture).expect("write fixture");

    let fake_agy = write_script(
        &root,
        "fake-agy",
        &format!(
            "if [ \"$AGY_CLI_DISABLE_AUTO_UPDATE\" != \"true\" ]; then exit 9; fi\n\
             if [ \"$1\" != \"usage\" ] || [ \"$2\" != \"--json\" ]; then exit 8; fi\n\
             cat '{}'",
            fixture_file.display()
        ),
    );

    let bin = env!("CARGO_BIN_EXE_quotabar-core");
    let out = Command::new(bin)
        .args(["refresh", "gemini"])
        .env("HOME", &root)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_AGY", &fake_agy)
        .output()
        .expect("run refresh gemini");

    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("parse snap");
    assert_eq!(snap.accounts.len(), 1);
    assert_eq!(snap.accounts[0].id, "gemini:alice@example.com");
    assert_eq!(snap.accounts[0].label.as_deref(), Some("alice@example.com"));
    assert!(snap.accounts[0].is_current);
    assert_eq!(snap.accounts[0].windows.len(), 4);

    let status = snap
        .sources
        .iter()
        .find(|s| s.source == Source::Gemini)
        .expect("gemini status");
    assert!(status.is_installed);
    assert_eq!(status.failures, 0);
    assert_eq!(status.last_error, None);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn refresh_gemini_absorbs_unknown_account() {
    let root = temp_dir("gemini-absorb");
    let state_dir = root.join("state");

    let store = Store::open(state_dir.clone()).expect("open store");
    let alice = Reading {
        id: "gemini:alice@example.com".to_string(),
        source: Source::Gemini,
        label: Some("alice@example.com".to_string()),
        read_at: 1797800000,
        changed_at: 1797800000,
        is_current: false,
        windows: vec![Window {
            group: Some("gemini".to_string()),
            kind: Kind::Weekly,
            used_percent: 5.0,
            resets_at: Some(1798350200),
        }],
    };
    let unknown = Reading {
        id: "gemini:unknown".to_string(),
        source: Source::Gemini,
        label: None,
        read_at: 1797800010,
        changed_at: 1797800010,
        is_current: true,
        windows: vec![Window {
            group: Some("gemini".to_string()),
            kind: Kind::Weekly,
            used_percent: 8.0,
            resets_at: Some(1798350220),
        }],
    };
    store
        .update(|s| {
            let s = with_reading(s, alice, Trust::Session);
            with_reading(s, unknown, Trust::Official)
        })
        .expect("seed store");

    let fixture = r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-weekly","remaining_fraction":0.89,"reset_time":"2026-12-27T05:44:01Z"}]}]}}}"#;
    let fixture_file = root.join("agy-usage.json");
    fs::write(&fixture_file, fixture).expect("write fixture");
    let fake_agy = write_script(
        &root,
        "fake-agy",
        &format!("cat '{}'", fixture_file.display()),
    );

    let out = Command::new(env!("CARGO_BIN_EXE_quotabar-core"))
        .args(["refresh", "gemini"])
        .env("HOME", &root)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_AGY", &fake_agy)
        .output()
        .expect("run refresh gemini");
    assert!(out.status.success());

    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("parse snap");
    assert_eq!(snap.accounts.len(), 1);
    assert_eq!(snap.accounts[0].id, "gemini:alice@example.com");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn refresh_invalid_args_exits_two() {
    let bin = env!("CARGO_BIN_EXE_quotabar-core");
    let missing = Command::new(bin)
        .arg("refresh")
        .output()
        .expect("run refresh without source");
    assert_eq!(missing.status.code(), Some(2));

    let bogus = Command::new(bin)
        .args(["refresh", "codex"])
        .output()
        .expect("run refresh bogus");
    assert_eq!(bogus.status.code(), Some(2));
}
