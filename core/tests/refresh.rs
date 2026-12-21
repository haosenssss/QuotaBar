use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use quotabar_core::model::{Failure, Snapshot, Source};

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

const AGY_USAGE: &str = r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-weekly","remaining_fraction":0.8929590582847595,"reset_time":"2026-12-27T05:44:01Z"},{"id":"gemini-5h","remaining_fraction":0.8735879063606262,"reset_time":"2026-12-21T05:54:45Z"}]},{"name":"Claude and GPT models","buckets":[{"id":"3p-weekly","remaining_fraction":0.5,"reset_time":"2026-12-27T13:28:29Z"},{"id":"3p-5h","remaining_fraction":1}]}]}}}"#;

/// An `agy` that reports `account` until its usage is read, and `account_after` from then on.
fn refresh_gemini(root: &Path, account: &str, account_after: &str) -> Snapshot {
    fs::write(root.join("usage.json"), AGY_USAGE).expect("write usage");
    fs::write(root.join("account"), account).expect("write account");
    fs::write(root.join("account-after"), account_after).expect("write account");
    let agy = write_script(
        root,
        "agy",
        r#"[ "$AGY_CLI_DISABLE_AUTO_UPDATE" = "true" ] || exit 9
case "$*" in
  "login --status") cat "$HOME/account" ;;
  "usage --json") cat "$HOME/usage.json"; cp "$HOME/account-after" "$HOME/account" ;;
  *) exit 8 ;;
esac"#,
    );
    let out = Command::new(env!("CARGO_BIN_EXE_quotabar-core"))
        .args(["refresh", "gemini"])
        .env("HOME", root)
        .env("QUOTABAR_HOME", root.join("state"))
        .env("QUOTABAR_AGY", &agy)
        .output()
        .expect("run refresh gemini");
    assert!(out.status.success());
    serde_json::from_slice(&out.stdout).expect("parse snapshot")
}

const ALICE: &str = "Signed in as Alice@Example.com (Google OAuth).";
const BOB: &str = "Signed in as bob@example.com (Google OAuth).";

#[test]
fn refresh_gemini_files_each_account_under_its_own_address() {
    let root = temp_dir("gemini-accounts");
    let first = refresh_gemini(&root, ALICE, ALICE);
    assert_eq!(first.accounts.len(), 1);
    assert_eq!(first.accounts[0].id, "gemini:alice@example.com");
    assert_eq!(
        first.accounts[0].label.as_deref(),
        Some("Alice@Example.com")
    );
    assert_eq!(first.accounts[0].windows.len(), 4);
    assert_eq!(first.sources[0].last_error, None);

    let second = refresh_gemini(&root, BOB, BOB);
    let current: Vec<(&str, bool)> = second
        .accounts
        .iter()
        .map(|a| (a.id.as_str(), a.is_current))
        .collect();
    assert_eq!(
        current,
        [
            ("gemini:alice@example.com", false),
            ("gemini:bob@example.com", true)
        ]
    );
    assert_eq!(second.accounts[0].windows, first.accounts[0].windows);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn refresh_gemini_drops_numbers_when_the_account_changes_midway() {
    let root = temp_dir("gemini-switch");
    let snap = refresh_gemini(&root, ALICE, BOB);
    assert!(snap.accounts.is_empty());
    assert_eq!(snap.sources[0].last_error, Some(Failure::NotUpdated));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn refresh_gemini_replaces_the_unnamed_account_once_it_has_a_name() {
    let root = temp_dir("gemini-unnamed");
    let unnamed = "Signed in with an API key.";
    let before = refresh_gemini(&root, unnamed, unnamed);
    assert_eq!(before.accounts[0].id, "gemini:unknown");
    assert_eq!(before.accounts[0].label, None);

    let after = refresh_gemini(&root, ALICE, ALICE);
    assert_eq!(after.accounts.len(), 1);
    assert_eq!(after.accounts[0].id, "gemini:alice@example.com");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn stopping_a_refresh_ends_the_cli_and_records_nothing() {
    let root = temp_dir("stopped");
    let pid_file = root.join("pid");
    let agy = write_script(
        &root,
        "agy",
        &format!("sleep 60 &\necho $! > '{}'\nwait", pid_file.display()),
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_quotabar-core"))
        .args(["refresh", "gemini"])
        .env("HOME", &root)
        .env("TMPDIR", &root)
        .env("QUOTABAR_HOME", root.join("state"))
        .env("QUOTABAR_AGY", &agy)
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("spawn refresh");
    let pid = (0..200).find_map(|_| {
        std::thread::sleep(std::time::Duration::from_millis(50));
        fs::read_to_string(&pid_file)
            .ok()?
            .trim()
            .parse::<i32>()
            .ok()
    });
    let pid = pid.expect("the fake agy started");
    // SAFETY: only sends a signal to the process started above.
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
    child.wait().expect("wait");

    // SAFETY: signal 0 only checks whether the process exists.
    let is_gone = (0..60).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(50));
        unsafe { libc::kill(pid, 0) != 0 }
    });
    assert!(is_gone, "agy's child is still running");
    assert!(!root.join("state/state.json").exists());
    let leftovers = fs::read_dir(&root)
        .expect("read root")
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("quotabar-run-"))
        .count();
    assert_eq!(leftovers, 0);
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
        .args(["refresh", "bogus"])
        .output()
        .expect("run refresh bogus");
    assert_eq!(bogus.status.code(), Some(2));
}
