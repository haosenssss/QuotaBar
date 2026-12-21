use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use quotabar_core::model::{Failure, Snapshot, Source};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "quotabar-claude-acc-{name}-{}-{id}",
        std::process::id()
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

fn claude_json(uuid: &str, email: &str, fetched_ms: i64, used: f64) -> String {
    format!(
        r#"{{
  "oauthAccount": {{
    "accountUuid": "{uuid}",
    "emailAddress": "{email}"
  }},
  "cachedUsageUtilization": {{
    "accountUuid": "{uuid}",
    "fetchedAtMs": {fetched_ms},
    "utilization": {{
      "five_hour": {{
        "utilization": 40,
        "utilization_precise": {used},
        "resets_at": "2026-12-21T09:50:00+00:00"
      }},
      "seven_day": {{
        "utilization": 15,
        "resets_at": "2026-12-27T09:50:00+00:00"
      }}
    }}
  }}
}}"#
    )
}

fn oauth_only_json(uuid: &str, email: &str) -> String {
    format!(
        r#"{{
  "oauthAccount": {{
    "accountUuid": "{uuid}",
    "emailAddress": "{email}"
  }}
}}"#
    )
}

/// Fake `claude` driven by files in `$CLAUDE_CONFIG_DIR` (or `$HOME` if unset):
/// - `dir/next_usage.json`: copied to `dir/.claude.json` on `-p /usage`
/// - `dir/fail_usage`: makes `-p /usage` exit 1
/// - `FAKE_LOGIN_UUID`, `FAKE_LOGIN_EMAIL`, `FAKE_LOGIN_USED`: written on `auth login`
/// - `FAKE_LOGIN_FAIL_USAGE`: creates `dir/fail_usage` during `auth login`
/// - `FAKE_LOGIN_SLEEP` + `FAKE_LOGIN_PID_FILE`: blocks during `auth login`
/// - `FAKE_LOGOUT_LOG`: appends `CLAUDE_CONFIG_DIR` on `auth logout`
/// - `FAKE_KEYCHAIN`: one line per sign-in, keyed by the exact `CLAUDE_CONFIG_DIR`, like the real one
/// - `FAKE_LOGOUT_FAIL`: makes `auth logout` exit 1
fn write_fake_claude(dir: &Path) -> PathBuf {
    write_script(
        dir,
        "claude",
        r#"cfg="${CLAUDE_CONFIG_DIR:-$HOME}"
case "$1 $2" in
  "auth login")
    if [ -n "$FAKE_LOGIN_SLEEP" ]; then
      sleep "$FAKE_LOGIN_SLEEP" &
      pid=$!
      if [ -n "$FAKE_LOGIN_PID_FILE" ]; then
        echo "$pid" > "$FAKE_LOGIN_PID_FILE"
      fi
      wait "$pid"
      exit 1
    fi
    if [ -n "$FAKE_LOGIN_UUID" ]; then
      printf '{"oauthAccount":{"accountUuid":"%s","emailAddress":"%s"}}\n' \
        "$FAKE_LOGIN_UUID" "$FAKE_LOGIN_EMAIL" > "$cfg/.claude.json"
      if [ -n "$FAKE_LOGIN_NEXT_USAGE" ]; then
        cp "$FAKE_LOGIN_NEXT_USAGE" "$cfg/next_usage.json"
      fi
      if [ -n "$FAKE_LOGIN_FAIL_USAGE" ]; then
        touch "$cfg/fail_usage"
      fi
      if [ -n "$FAKE_KEYCHAIN" ]; then
        printf '%s\n' "$CLAUDE_CONFIG_DIR" >> "$FAKE_KEYCHAIN"
      fi
      exit 0
    fi
    exit 1
    ;;
  "auth logout")
    if [ -n "$FAKE_LOGOUT_LOG" ]; then
      printf '%s\n' "${CLAUDE_CONFIG_DIR:-<unset>}" >> "$FAKE_LOGOUT_LOG"
    fi
    if [ -n "$FAKE_LOGOUT_FAIL" ]; then
      echo "logout error" >&2
      exit 1
    fi
    if [ -f "$FAKE_KEYCHAIN" ]; then
      grep -vxF "$CLAUDE_CONFIG_DIR" "$FAKE_KEYCHAIN" > "$FAKE_KEYCHAIN.new"
      mv "$FAKE_KEYCHAIN.new" "$FAKE_KEYCHAIN"
    fi
    rm -f "$cfg/.claude.json"
    exit 0
    ;;
  "-p /usage")
    if [ -f "$cfg/fail_usage" ]; then
      echo "temporary error" >&2
      exit 1
    fi
    if [ -f "$cfg/next_usage.json" ]; then
      cp "$cfg/next_usage.json" "$cfg/.claude.json"
      echo '{}'
      exit 0
    fi
    echo "Not logged in. Please run /login" >&2
    exit 1
    ;;
  *)
    exit 8
    ;;
esac"#,
    )
}

fn core_bin() -> &'static str {
    env!("CARGO_BIN_EXE_quotabar-core")
}

#[test]
fn claude_add_creates_a_separate_account() {
    let root = temp_dir("add-separate");
    let default_cfg = root.join("default-claude");
    let state_dir = root.join("state");
    fs::create_dir_all(&default_cfg).expect("default cfg");
    let claude = write_fake_claude(&root);

    let alice_payload = claude_json("uuid-alice", "alice@example.com", now_ms(), 20.0);
    fs::write(default_cfg.join("next_usage.json"), &alice_payload).expect("alice next");
    let seed = Command::new(core_bin())
        .args(["refresh", "claude"])
        .env("HOME", &root)
        .env("CLAUDE_CONFIG_DIR", &default_cfg)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_CLAUDE", &claude)
        .output()
        .expect("refresh alice");
    assert!(seed.status.success());

    let bob_payload = root.join("bob-usage.json");
    fs::write(
        &bob_payload,
        claude_json("uuid-bob", "bob@example.com", now_ms(), 55.0),
    )
    .expect("bob payload");

    let out = Command::new(core_bin())
        .args(["account", "add", "claude"])
        .env("HOME", &root)
        .env("CLAUDE_CONFIG_DIR", &default_cfg)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_CLAUDE", &claude)
        .env("FAKE_LOGIN_UUID", "uuid-bob")
        .env("FAKE_LOGIN_EMAIL", "bob@example.com")
        .env("FAKE_LOGIN_NEXT_USAGE", &bob_payload)
        .output()
        .expect("add claude");
    assert!(
        out.status.success(),
        "status={:?} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );

    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snapshot");
    let alice = snap
        .accounts
        .iter()
        .find(|a| a.id == "claude:uuid-alice")
        .expect("alice");
    let bob = snap
        .accounts
        .iter()
        .find(|a| a.id == "claude:uuid-bob")
        .expect("bob");
    assert!(alice.is_current && !alice.is_managed);
    assert!(!bob.is_current && bob.is_managed);
    assert_eq!(bob.label.as_deref(), Some("bob@example.com"));
    assert!((bob.windows[0].used_percent - 55.0).abs() < 1e-6);

    // Default config remains untouched.
    let default_text = fs::read_to_string(default_cfg.join(".claude.json")).expect("default");
    assert!(default_text.contains("uuid-alice"));
    assert!(!default_text.contains("uuid-bob"));

    // One profile folder exists under accounts/claude with profile.json.
    let entries: Vec<_> = fs::read_dir(state_dir.join("accounts/claude"))
        .expect("accounts dir")
        .filter_map(Result::ok)
        .collect();
    assert_eq!(entries.len(), 1);
    let profile: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(entries[0].path().join("profile.json")).expect("profile"),
    )
    .expect("profile json");
    assert_eq!(profile["id"], "claude:uuid-bob");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn claude_refresh_updates_every_account() {
    let root = temp_dir("refresh-all");
    let default_cfg = root.join("default-claude");
    let state_dir = root.join("state");
    fs::create_dir_all(&default_cfg).expect("default cfg");
    let claude = write_fake_claude(&root);

    fs::write(
        default_cfg.join("next_usage.json"),
        claude_json("uuid-alice", "alice@example.com", now_ms(), 10.0),
    )
    .expect("alice next");
    let bob_payload = root.join("bob-usage.json");
    fs::write(
        &bob_payload,
        claude_json("uuid-bob", "bob@example.com", now_ms(), 20.0),
    )
    .expect("bob next");

    let add = Command::new(core_bin())
        .args(["account", "add", "claude"])
        .env("HOME", &root)
        .env("CLAUDE_CONFIG_DIR", &default_cfg)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_CLAUDE", &claude)
        .env("FAKE_LOGIN_UUID", "uuid-bob")
        .env("FAKE_LOGIN_EMAIL", "bob@example.com")
        .env("FAKE_LOGIN_NEXT_USAGE", &bob_payload)
        .output()
        .expect("add bob");
    assert!(add.status.success());

    // Update both accounts' usage payloads.
    let managed_dir = fs::read_dir(state_dir.join("accounts/claude"))
        .expect("accounts dir")
        .next()
        .expect("one")
        .expect("entry")
        .path();
    fs::write(
        default_cfg.join("next_usage.json"),
        claude_json("uuid-alice", "alice@example.com", now_ms() + 1000, 62.5),
    )
    .expect("update alice");
    fs::write(
        managed_dir.join("next_usage.json"),
        claude_json("uuid-bob", "bob@example.com", now_ms() + 1000, 77.5),
    )
    .expect("update bob");

    let out = Command::new(core_bin())
        .args(["refresh", "claude"])
        .env("HOME", &root)
        .env("CLAUDE_CONFIG_DIR", &default_cfg)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_CLAUDE", &claude)
        .output()
        .expect("refresh");
    assert!(out.status.success());

    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snap");
    let alice = snap
        .accounts
        .iter()
        .find(|a| a.id == "claude:uuid-alice")
        .expect("alice");
    let bob = snap
        .accounts
        .iter()
        .find(|a| a.id == "claude:uuid-bob")
        .expect("bob");
    assert!((alice.windows[0].used_percent - 62.5).abs() < 1e-6);
    assert!((bob.windows[0].used_percent - 77.5).abs() < 1e-6);
    assert!(alice.is_current && !alice.is_managed);
    assert!(!bob.is_current && bob.is_managed);

    let status = snap
        .sources
        .iter()
        .find(|s| s.source == Source::Claude)
        .expect("status");
    assert_eq!((status.last_error, status.failures), (None, 0));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn claude_add_keeps_the_account_when_the_first_reading_fails() {
    let root = temp_dir("add-first-fail");
    let default_cfg = root.join("default-claude");
    let state_dir = root.join("state");
    fs::create_dir_all(&default_cfg).expect("default cfg");
    let claude = write_fake_claude(&root);

    let out = Command::new(core_bin())
        .args(["account", "add", "claude"])
        .env("HOME", &root)
        .env("CLAUDE_CONFIG_DIR", &default_cfg)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_CLAUDE", &claude)
        .env("FAKE_LOGIN_UUID", "uuid-bob")
        .env("FAKE_LOGIN_EMAIL", "bob@example.com")
        .env("FAKE_LOGIN_FAIL_USAGE", "1")
        .output()
        .expect("add bob");
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );

    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snap");
    assert_eq!(snap.accounts.len(), 1);
    let bob = &snap.accounts[0];
    assert_eq!(bob.id, "claude:uuid-bob");
    assert_eq!(bob.label.as_deref(), Some("bob@example.com"));
    assert!(bob.is_managed && !bob.is_current);
    assert!(bob.windows.is_empty());
    assert_eq!(bob.last_error, Some(Failure::Failed));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn claude_add_rejects_an_account_already_present() {
    let root = temp_dir("add-dup");
    let default_cfg = root.join("default-claude");
    let state_dir = root.join("state");
    fs::create_dir_all(&default_cfg).expect("default cfg");
    let claude = write_fake_claude(&root);

    fs::write(
        default_cfg.join(".claude.json"),
        oauth_only_json("uuid-alice", "alice@example.com"),
    )
    .expect("default oauth");

    let alice_payload = root.join("alice-usage.json");
    fs::write(
        &alice_payload,
        claude_json("uuid-alice", "alice@example.com", now_ms(), 30.0),
    )
    .expect("alice payload");

    let keychain = root.join("keychain");
    let out = Command::new(core_bin())
        .args(["account", "add", "claude"])
        .env("HOME", &root)
        .env("CLAUDE_CONFIG_DIR", &default_cfg)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_CLAUDE", &claude)
        .env("FAKE_KEYCHAIN", &keychain)
        .env("FAKE_LOGIN_UUID", "uuid-alice")
        .env("FAKE_LOGIN_EMAIL", "alice@example.com")
        .env("FAKE_LOGIN_NEXT_USAGE", &alice_payload)
        .output()
        .expect("add dup");
    assert_eq!(out.status.code(), Some(3));
    assert_eq!(String::from_utf8_lossy(&out.stderr).trim(), "alreadyAdded");

    let count = fs::read_dir(state_dir.join("accounts/claude"))
        .map(|rd| rd.count())
        .unwrap_or(0);
    assert_eq!(count, 0);
    // The sign-in that turned out to be a duplicate must not stay behind.
    assert_eq!(fs::read_to_string(&keychain).expect("keychain"), "");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn claude_remove_logs_out_only_its_own_folder() {
    let root = temp_dir("remove-own");
    let default_cfg = root.join("default-claude");
    let state_dir = root.join("state");
    fs::create_dir_all(&default_cfg).expect("default cfg");
    fs::write(
        default_cfg.join(".claude.json"),
        oauth_only_json("uuid-alice", "alice@example.com"),
    )
    .expect("default");
    let claude = write_fake_claude(&root);
    let logout_log = root.join("logout.log");
    let keychain = root.join("keychain");

    for (uuid, email) in [
        ("uuid-bob", "bob@example.com"),
        ("uuid-carol", "carol@example.com"),
    ] {
        let payload = root.join(format!("{uuid}.json"));
        fs::write(&payload, claude_json(uuid, email, now_ms(), 25.0)).expect("payload");
        let out = Command::new(core_bin())
            .args(["account", "add", "claude"])
            .env("HOME", &root)
            .env("CLAUDE_CONFIG_DIR", &default_cfg)
            .env("QUOTABAR_HOME", &state_dir)
            .env("QUOTABAR_CLAUDE", &claude)
            .env("FAKE_KEYCHAIN", &keychain)
            .env("FAKE_LOGIN_UUID", uuid)
            .env("FAKE_LOGIN_EMAIL", email)
            .env("FAKE_LOGIN_NEXT_USAGE", &payload)
            .output()
            .expect("add");
        assert!(out.status.success());
    }

    // Find bob's folder before removing.
    let bob_dir = fs::read_dir(state_dir.join("accounts/claude"))
        .expect("accounts dir")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| {
            fs::read_to_string(p.join("profile.json"))
                .unwrap_or_default()
                .contains("claude:uuid-bob")
        })
        .expect("bob dir");

    let out = Command::new(core_bin())
        .args(["account", "remove", "claude:uuid-bob"])
        .env("HOME", &root)
        .env("CLAUDE_CONFIG_DIR", &default_cfg)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_CLAUDE", &claude)
        .env("FAKE_LOGOUT_LOG", &logout_log)
        .env("FAKE_KEYCHAIN", &keychain)
        .output()
        .expect("remove bob");
    assert!(out.status.success());

    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snap");
    assert!(snap.accounts.iter().all(|a| a.id != "claude:uuid-bob"));
    assert!(snap.accounts.iter().any(|a| a.id == "claude:uuid-carol"));
    assert!(!bob_dir.exists());

    // Only bob's verified folder received logout.
    let logged = fs::read_to_string(&logout_log).expect("logout log");
    let lines: Vec<&str> = logged.lines().collect();
    assert_eq!(lines.len(), 1);
    // Exactly as it was signed in: the CLI tells sign-ins apart by this text.
    assert_eq!(lines[0], bob_dir.to_string_lossy());
    let left = fs::read_to_string(&keychain).expect("keychain");
    assert_eq!(left.lines().count(), 1);
    assert_ne!(left.trim(), bob_dir.to_string_lossy());

    // Default config is untouched.
    assert!(default_cfg.join(".claude.json").exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn claude_logout_failure_still_removes_the_account() {
    let root = temp_dir("logout-fail");
    let default_cfg = root.join("default-claude");
    let state_dir = root.join("state");
    fs::create_dir_all(&default_cfg).expect("default cfg");
    let claude = write_fake_claude(&root);

    let payload = root.join("bob.json");
    fs::write(
        &payload,
        claude_json("uuid-bob", "bob@example.com", now_ms(), 25.0),
    )
    .expect("payload");
    let add = Command::new(core_bin())
        .args(["account", "add", "claude"])
        .env("HOME", &root)
        .env("CLAUDE_CONFIG_DIR", &default_cfg)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_CLAUDE", &claude)
        .env("FAKE_LOGIN_UUID", "uuid-bob")
        .env("FAKE_LOGIN_EMAIL", "bob@example.com")
        .env("FAKE_LOGIN_NEXT_USAGE", &payload)
        .output()
        .expect("add");
    assert!(add.status.success());

    let out = Command::new(core_bin())
        .args(["account", "remove", "claude:uuid-bob"])
        .env("HOME", &root)
        .env("CLAUDE_CONFIG_DIR", &default_cfg)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_CLAUDE", &claude)
        .env("FAKE_LOGOUT_FAIL", "1")
        .output()
        .expect("remove bob");
    assert!(out.status.success());

    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snap");
    assert!(snap.accounts.is_empty());
    let count = fs::read_dir(state_dir.join("accounts/claude"))
        .map(|rd| rd.count())
        .unwrap_or(0);
    assert_eq!(count, 0);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn claude_cancelled_add_leaves_nothing() {
    let root = temp_dir("add-cancel");
    let default_cfg = root.join("default-claude");
    let state_dir = root.join("state");
    fs::create_dir_all(&default_cfg).expect("default cfg");
    let claude = write_fake_claude(&root);
    let pid_file = root.join("login-child.pid");

    let child = Command::new(core_bin())
        .args(["account", "add", "claude"])
        .env("HOME", &root)
        .env("CLAUDE_CONFIG_DIR", &default_cfg)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_CLAUDE", &claude)
        .env("FAKE_LOGIN_SLEEP", "60")
        .env("FAKE_LOGIN_PID_FILE", &pid_file)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn add");

    let deadline = Instant::now() + Duration::from_secs(60);
    while !pid_file.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(pid_file.exists(), "fake login did not start in time");
    let grandchild_pid: i32 = fs::read_to_string(&pid_file)
        .expect("read pid")
        .trim()
        .parse()
        .expect("parse pid");

    unsafe {
        libc::kill(child.id() as libc::pid_t, libc::SIGTERM);
    }

    let output = child.wait_with_output().expect("wait add");
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(String::from_utf8_lossy(&output.stderr).trim(), "cancelled");

    let mut alive = true;
    for _ in 0..40 {
        if unsafe { libc::kill(grandchild_pid, 0) } != 0 {
            alive = false;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!alive, "grandchild {grandchild_pid} still alive");

    let count = fs::read_dir(state_dir.join("accounts/claude"))
        .map(|rd| rd.count())
        .unwrap_or(0);
    assert_eq!(count, 0);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn claude_unfinished_folder_is_signed_out_before_it_is_deleted() {
    let root = temp_dir("stale");
    let default_cfg = root.join("default-claude");
    let state_dir = root.join("state");
    let stale = state_dir.join("accounts/claude/1000");
    fs::create_dir_all(&default_cfg).expect("default cfg");
    fs::create_dir_all(&stale).expect("stale");
    let claude = write_fake_claude(&root);
    let keychain = root.join("keychain");
    fs::write(&keychain, format!("{}\n", stale.display())).expect("keychain");
    let touched = Command::new("/usr/bin/touch")
        .args(["-t", "202601010000"])
        .arg(&stale)
        .status()
        .expect("touch");
    assert!(touched.success());

    let out = Command::new(core_bin())
        .args(["account", "add", "claude"])
        .env("HOME", &root)
        .env("CLAUDE_CONFIG_DIR", &default_cfg)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_CLAUDE", &claude)
        .env("FAKE_KEYCHAIN", &keychain)
        .output()
        .expect("add");
    assert_eq!(out.status.code(), Some(3));

    assert!(!stale.exists());
    assert_eq!(fs::read_to_string(&keychain).expect("keychain"), "");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn claude_numbers_of_another_account_are_not_current() {
    let root = temp_dir("not-current");
    let state_dir = root.join("state");
    let claude = write_fake_claude(&root);
    let other = claude_json("uuid-old", "old@example.com", now_ms(), 30.0)
        .replacen("uuid-old", "uuid-new", 1);
    fs::write(root.join("next_usage.json"), other).expect("next");

    let out = Command::new(core_bin())
        .args(["refresh", "claude"])
        .env("HOME", &root)
        .env_remove("CLAUDE_CONFIG_DIR")
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_CLAUDE", &claude)
        .output()
        .expect("refresh");
    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snap");
    let account = snap
        .accounts
        .iter()
        .find(|a| a.id == "claude:uuid-old")
        .expect("account");
    assert!(!account.is_current);
    let _ = fs::remove_dir_all(&root);
}
