use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use quotabar_core::model::{Failure, Snapshot, Source};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "quotabar-acc-int-{}-{}-{}",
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

fn usage_json(remaining: f64) -> String {
    format!(
        r#"{{"status":"SUCCESS","command":{{"name":"usage","data":{{"groups":[{{"name":"Gemini Models","buckets":[{{"id":"gemini-weekly","remaining_fraction":{remaining},"reset_time":"2026-12-27T05:44:01Z"}},{{"id":"gemini-5h","remaining_fraction":{remaining},"reset_time":"2026-12-21T05:54:45Z"}}]}}]}}}}}}"#
    )
}

/// Writes a fake `agy` script whose behavior is driven by files inside `$HOME`:
/// - `$HOME/account`: email address (if absent, reports signed out)
/// - `$HOME/usage.json`: usage payload
/// - `$HOME/fail_usage`: if present, `usage --json` exits 1
/// - `$HOME/login_as`: if present (or `$FAKE_LOGIN_AS`), `login` writes it to `$HOME/account`
///   and writes `$FAKE_LOGIN_USAGE` to `$HOME/usage.json`
fn write_fake_agy(dir: &Path) -> PathBuf {
    write_script(
        dir,
        "agy",
        r#"[ "$AGY_CLI_DISABLE_AUTO_UPDATE" = "true" ] || exit 9
# Only added accounts keep their sign-in in a file: their folder has no keychain.
case "$HOME" in
  */accounts/gemini/*) [ "$AGY_CLI_FORCE_FILE_TOKEN_STORAGE" = "true" ] || exit 9 ;;
  *) [ -z "$AGY_CLI_FORCE_FILE_TOKEN_STORAGE" ] || exit 9 ;;
esac
case "$*" in
  "login --status")
    if [ -f "$HOME/account" ]; then
      printf 'Signed in as %s (Google OAuth).\n' "$(cat "$HOME/account")"
    else
      echo "Error: not signed in" >&2
      exit 1
    fi
    ;;
  "usage --json")
    if [ -f "$HOME/fail_usage" ]; then
      echo "Error: temporary failure" >&2
      exit 1
    fi
    if [ -f "$HOME/usage.json" ]; then
      cat "$HOME/usage.json"
    else
      echo "Error: not signed in" >&2
      exit 1
    fi
    ;;
  "login")
    if [ -n "$FAKE_BROWSER_LOG" ]; then
      open "https://accounts.example.com/auth" >> "$FAKE_BROWSER_LOG" 2>&1 || true
    fi
    if [ -n "$FAKE_LOGIN_SLEEP" ]; then
      sleep "$FAKE_LOGIN_SLEEP" &
      pid=$!
      if [ -n "$FAKE_LOGIN_PID_FILE" ]; then
        echo "$pid" > "$FAKE_LOGIN_PID_FILE"
      fi
      wait "$pid"
      exit 1
    fi
    if [ -n "$FAKE_LOGIN_AS" ]; then
      printf '%s' "$FAKE_LOGIN_AS" > "$HOME/account"
      printf '%s' "$FAKE_LOGIN_USAGE" > "$HOME/usage.json"
      exit 0
    fi
    exit 1
    ;;
  "logout")
    if [ -n "$FAKE_LOGOUT_LOG" ]; then
      printf '%s\n' "$HOME" >> "$FAKE_LOGOUT_LOG"
    fi
    rm -f "$HOME/account"
    exit 0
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
fn add_creates_a_separate_account() {
    let root = temp_dir("add-separate");
    let default_home = root.join("home");
    let state_dir = root.join("state");
    fs::create_dir_all(&default_home).expect("home");
    fs::write(default_home.join("account"), "alice@example.com").expect("account");
    fs::write(default_home.join("usage.json"), usage_json(0.8)).expect("usage");
    let agy = write_fake_agy(&root);

    // Seed default account first.
    let seed = Command::new(core_bin())
        .args(["refresh", "gemini"])
        .env("HOME", &default_home)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_AGY", &agy)
        .output()
        .expect("refresh");
    assert!(seed.status.success());

    let out = Command::new(core_bin())
        .args(["account", "add", "gemini"])
        .env("HOME", &default_home)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_AGY", &agy)
        .env("FAKE_LOGIN_AS", "Bob@Example.com")
        .env("FAKE_LOGIN_USAGE", usage_json(0.5))
        .output()
        .expect("add gemini");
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
        .find(|a| a.id == "gemini:alice@example.com")
        .expect("alice");
    let bob = snap
        .accounts
        .iter()
        .find(|a| a.id == "gemini:bob@example.com")
        .expect("bob");
    assert!(alice.is_current);
    assert!(!alice.is_managed);
    assert!(!bob.is_current);
    assert!(bob.is_managed);
    assert_eq!(bob.label.as_deref(), Some("Bob@Example.com"));
    assert!((bob.windows[0].used_percent - 50.0).abs() < 1e-6);

    // Default home must remain untouched.
    assert_eq!(
        fs::read_to_string(default_home.join("account")).expect("default account"),
        "alice@example.com"
    );

    // Exactly one profile folder with profile.json exists.
    let entries: Vec<_> = fs::read_dir(state_dir.join("accounts/gemini"))
        .expect("accounts dir")
        .filter_map(Result::ok)
        .collect();
    assert_eq!(entries.len(), 1);
    let profile_text =
        fs::read_to_string(entries[0].path().join("profile.json")).expect("profile.json");
    let profile: serde_json::Value = serde_json::from_str(&profile_text).expect("profile json");
    assert_eq!(profile["id"], "gemini:bob@example.com");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn add_rejects_an_account_already_present() {
    let root = temp_dir("add-dup");
    let default_home = root.join("home");
    let state_dir = root.join("state");
    fs::create_dir_all(&default_home).expect("home");
    fs::write(default_home.join("account"), "alice@example.com").expect("account");
    fs::write(default_home.join("usage.json"), usage_json(0.8)).expect("usage");
    let agy = write_fake_agy(&root);

    let seed = Command::new(core_bin())
        .args(["refresh", "gemini"])
        .env("HOME", &default_home)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_AGY", &agy)
        .output()
        .expect("refresh");
    assert!(seed.status.success());

    let out = Command::new(core_bin())
        .args(["account", "add", "gemini"])
        .env("HOME", &default_home)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_AGY", &agy)
        .env("FAKE_LOGIN_AS", "Alice@Example.com")
        .env("FAKE_LOGIN_USAGE", usage_json(0.8))
        .output()
        .expect("add dup");
    assert_eq!(out.status.code(), Some(3));
    assert_eq!(String::from_utf8_lossy(&out.stderr).trim(), "alreadyAdded");

    // No profile folder left behind.
    let count = fs::read_dir(state_dir.join("accounts/gemini"))
        .map(|rd| rd.count())
        .unwrap_or(0);
    assert_eq!(count, 0);

    let _ = fs::remove_dir_all(&root);
}

fn run_core(root: &Path, args: &[&str], login_as: &str) -> std::process::Output {
    Command::new(core_bin())
        .args(args)
        .env("HOME", root.join("home"))
        .env("QUOTABAR_HOME", root.join("state"))
        .env("QUOTABAR_AGY", root.join("agy"))
        .env("FAKE_LOGIN_AS", login_as)
        .env("FAKE_LOGIN_USAGE", usage_json(0.5))
        .output()
        .expect("run core")
}

fn sign_in_default(root: &Path, email: &str) {
    fs::create_dir_all(root.join("home")).expect("home");
    fs::write(root.join("home/account"), email).expect("account");
    fs::write(root.join("home/usage.json"), usage_json(0.8)).expect("usage");
}

#[test]
fn add_accepts_an_account_that_is_only_remembered() {
    let root = temp_dir("add-remembered");
    write_fake_agy(&root);
    sign_in_default(&root, "alice@example.com");
    assert!(run_core(&root, &["refresh", "gemini"], "").status.success());
    sign_in_default(&root, "bob@example.com");
    assert!(run_core(&root, &["refresh", "gemini"], "").status.success());

    let out = run_core(&root, &["account", "add", "gemini"], "alice@example.com");
    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snapshot");
    let alice = &snap.accounts[0];
    assert_eq!(snap.accounts.len(), 2);
    assert_eq!(alice.id, "gemini:alice@example.com");
    assert!(alice.is_managed && !alice.is_current);
    assert!((alice.windows[0].used_percent - 50.0).abs() < 1e-6);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn add_replaces_an_added_account_that_is_signed_out() {
    let root = temp_dir("add-again");
    write_fake_agy(&root);
    sign_in_default(&root, "bob@example.com");
    let add = || run_core(&root, &["account", "add", "gemini"], "alice@example.com");
    let folders = || -> Vec<PathBuf> {
        fs::read_dir(root.join("state/accounts/gemini"))
            .expect("accounts")
            .map(|entry| entry.expect("entry").path())
            .collect()
    };
    assert!(add().status.success());
    let first = folders();
    assert_eq!(first.len(), 1);

    let duplicate = add();
    assert_eq!(duplicate.status.code(), Some(3));
    assert_eq!(folders(), first, "a working account is not replaced");

    fs::remove_file(first[0].join("account")).expect("sign out");
    let out = run_core(&root, &["refresh", "gemini"], "");
    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snapshot");
    let is_alice = |id: &str| id == "gemini:alice@example.com";
    let alice = snap.accounts.iter().find(|a| is_alice(&a.id));
    assert_eq!(alice.expect("alice").last_error, Some(Failure::SignedOut));

    let out = add();
    assert!(
        out.status.success(),
        "a signed-out account can sign in again"
    );
    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snapshot");
    let alice: Vec<_> = snap.accounts.iter().filter(|a| is_alice(&a.id)).collect();
    assert_eq!(alice.len(), 1);
    assert!(alice[0].is_managed && alice[0].last_error.is_none());
    let second = folders();
    assert_eq!(second.len(), 1, "the old folder is gone");
    assert_ne!(second, first);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn add_keeps_the_sign_in_when_the_first_reading_fails() {
    let root = temp_dir("add-no-reading");
    let agy = write_fake_agy(&root);
    sign_in_default(&root, "alice@example.com");
    let script = fs::read_to_string(&agy).expect("script").replace(
        "printf '%s' \"$FAKE_LOGIN_USAGE\"",
        "touch \"$HOME/fail_usage\"; printf '%s' \"$FAKE_LOGIN_USAGE\"",
    );
    fs::write(&agy, script).expect("rewrite script");

    let out = run_core(&root, &["account", "add", "gemini"], "bob@example.com");
    assert!(out.status.success());
    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snapshot");
    let bob = &snap.accounts[0];
    assert_eq!(bob.label.as_deref(), Some("bob@example.com"));
    assert!(bob.is_managed && bob.windows.is_empty());
    assert_eq!(bob.last_error, Some(Failure::Failed));

    let folder = fs::read_dir(root.join("state/accounts/gemini"))
        .expect("accounts")
        .next()
        .expect("one folder")
        .expect("entry")
        .path();
    fs::remove_file(folder.join("fail_usage")).expect("recover");
    let out = run_core(&root, &["refresh", "gemini"], "");
    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snapshot");
    let bob = snap.accounts.iter().find(|a| a.is_managed).expect("bob");
    assert_eq!((bob.windows.len(), bob.last_error), (2, None));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn an_added_account_can_also_be_the_current_one() {
    let root = temp_dir("both");
    write_fake_agy(&root);
    sign_in_default(&root, "alice@example.com");
    let add = run_core(&root, &["account", "add", "gemini"], "bob@example.com");
    assert!(add.status.success());
    sign_in_default(&root, "bob@example.com");
    let out = run_core(&root, &["refresh", "gemini"], "");
    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snapshot");
    let bob: Vec<_> = snap
        .accounts
        .iter()
        .filter(|a| a.id == "gemini:bob@example.com")
        .collect();
    assert_eq!(bob.len(), 1);
    assert!(bob[0].is_current && bob[0].is_managed);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn add_cancelled_leaves_nothing() {
    let root = temp_dir("add-cancel");
    let default_home = root.join("home");
    let state_dir = root.join("state");
    fs::create_dir_all(&default_home).expect("home");
    let agy = write_fake_agy(&root);
    let pid_file = root.join("login-child.pid");

    let child = Command::new(core_bin())
        .args(["account", "add", "gemini"])
        .env("HOME", &default_home)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_AGY", &agy)
        .env("FAKE_LOGIN_SLEEP", "60")
        .env("FAKE_LOGIN_PID_FILE", &pid_file)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn add");

    // Wait for fake agy login to start and record its child sleep pid.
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

    // Send SIGTERM to quotabar-core.
    unsafe {
        libc::kill(child.id() as libc::pid_t, libc::SIGTERM);
    }

    let output = child.wait_with_output().expect("wait add");
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(String::from_utf8_lossy(&output.stderr).trim(), "cancelled");

    // Grandchild sleep process must be gone.
    let mut alive = true;
    for _ in 0..40 {
        if unsafe { libc::kill(grandchild_pid, 0) } != 0 {
            alive = false;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!alive, "grandchild {grandchild_pid} still alive");

    // No profile directory or account left behind.
    let count = fs::read_dir(state_dir.join("accounts/gemini"))
        .map(|rd| rd.count())
        .unwrap_or(0);
    assert_eq!(count, 0);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn refresh_updates_every_account() {
    let root = temp_dir("refresh-all");
    let default_home = root.join("home");
    let state_dir = root.join("state");
    fs::create_dir_all(&default_home).expect("home");
    fs::write(default_home.join("account"), "alice@example.com").expect("account");
    fs::write(default_home.join("usage.json"), usage_json(0.9)).expect("usage");
    let agy = write_fake_agy(&root);

    let add = Command::new(core_bin())
        .args(["account", "add", "gemini"])
        .env("HOME", &default_home)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_AGY", &agy)
        .env("FAKE_LOGIN_AS", "bob@example.com")
        .env("FAKE_LOGIN_USAGE", usage_json(0.8))
        .output()
        .expect("add bob");
    assert!(add.status.success());

    // Update usage in both default home and managed profile home.
    fs::write(default_home.join("usage.json"), usage_json(0.4)).expect("update alice");
    let managed_dir = fs::read_dir(state_dir.join("accounts/gemini"))
        .expect("accounts dir")
        .next()
        .expect("entry")
        .expect("ok")
        .path();
    fs::write(managed_dir.join("usage.json"), usage_json(0.2)).expect("update bob");

    let out = Command::new(core_bin())
        .args(["refresh", "gemini"])
        .env("HOME", &default_home)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_AGY", &agy)
        .output()
        .expect("refresh");
    assert!(out.status.success());

    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snap");
    let alice = snap
        .accounts
        .iter()
        .find(|a| a.id == "gemini:alice@example.com")
        .expect("alice");
    let bob = snap
        .accounts
        .iter()
        .find(|a| a.id == "gemini:bob@example.com")
        .expect("bob");
    assert!((alice.windows[0].used_percent - 60.0).abs() < 1e-6);
    assert!((bob.windows[0].used_percent - 80.0).abs() < 1e-6);
    assert!(alice.is_current && !alice.is_managed);
    assert!(!bob.is_current && bob.is_managed);

    let status = snap
        .sources
        .iter()
        .find(|s| s.source == Source::Gemini)
        .expect("status");
    assert_eq!(status.last_error, None);
    assert_eq!(status.failures, 0);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn one_failure_keeps_the_others() {
    let root = temp_dir("one-failure");
    let default_home = root.join("home");
    let state_dir = root.join("state");
    fs::create_dir_all(&default_home).expect("home");
    fs::write(default_home.join("account"), "alice@example.com").expect("account");
    fs::write(default_home.join("usage.json"), usage_json(0.9)).expect("usage");
    let agy = write_fake_agy(&root);

    let add = Command::new(core_bin())
        .args(["account", "add", "gemini"])
        .env("HOME", &default_home)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_AGY", &agy)
        .env("FAKE_LOGIN_AS", "bob@example.com")
        .env("FAKE_LOGIN_USAGE", usage_json(0.7))
        .output()
        .expect("add bob");
    assert!(add.status.success());

    // Alice updates to 0.5 remaining (50% used), Bob fails.
    fs::write(default_home.join("usage.json"), usage_json(0.5)).expect("update alice");
    let managed_dir = fs::read_dir(state_dir.join("accounts/gemini"))
        .expect("accounts dir")
        .next()
        .expect("entry")
        .expect("ok")
        .path();
    fs::write(managed_dir.join("fail_usage"), "1").expect("fail bob");

    let out = Command::new(core_bin())
        .args(["refresh", "gemini"])
        .env("HOME", &default_home)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_AGY", &agy)
        .output()
        .expect("refresh");
    assert!(out.status.success());

    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snap");
    let alice = snap
        .accounts
        .iter()
        .find(|a| a.id == "gemini:alice@example.com")
        .expect("alice");
    let bob = snap
        .accounts
        .iter()
        .find(|a| a.id == "gemini:bob@example.com")
        .expect("bob");
    assert!((alice.windows[0].used_percent - 50.0).abs() < 1e-6);
    assert!((bob.windows[0].used_percent - 30.0).abs() < 1e-6);

    let status = snap
        .sources
        .iter()
        .find(|s| s.source == Source::Gemini)
        .expect("status");
    // The working account must not look broken or be slowed down by the other one.
    assert_eq!((status.last_error, status.failures), (None, 0));
    assert_eq!(alice.last_error, None);
    assert_eq!(bob.last_error, Some(Failure::Failed));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn signed_out_default_is_fine_with_added_accounts() {
    let root = temp_dir("signed-out-default");
    let default_home = root.join("home");
    let state_dir = root.join("state");
    fs::create_dir_all(&default_home).expect("home");
    let agy = write_fake_agy(&root);

    // Default home has no account (signed out). Add a managed account.
    let add = Command::new(core_bin())
        .args(["account", "add", "gemini"])
        .env("HOME", &default_home)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_AGY", &agy)
        .env("FAKE_LOGIN_AS", "bob@example.com")
        .env("FAKE_LOGIN_USAGE", usage_json(0.6))
        .output()
        .expect("add bob");
    assert!(add.status.success());

    let out = Command::new(core_bin())
        .args(["refresh", "gemini"])
        .env("HOME", &default_home)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_AGY", &agy)
        .output()
        .expect("refresh");
    assert!(out.status.success());

    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snap");
    assert_eq!(snap.accounts.len(), 1);
    assert_eq!(snap.accounts[0].id, "gemini:bob@example.com");
    assert!(!snap.accounts[0].is_current);
    assert!(snap.accounts[0].is_managed);

    let status = snap
        .sources
        .iter()
        .find(|s| s.source == Source::Gemini)
        .expect("status");
    assert_eq!(status.last_error, None);
    assert_eq!(status.failures, 0);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn remove_deletes_only_its_own_folder() {
    let root = temp_dir("remove-own");
    let default_home = root.join("home");
    let state_dir = root.join("state");
    fs::create_dir_all(&default_home).expect("home");
    let default_sentinel = default_home.join(".gemini/sentinel");
    fs::create_dir_all(default_sentinel.parent().unwrap()).expect("gemini dir");
    fs::write(&default_sentinel, "keep-me").expect("sentinel");
    fs::write(default_home.join("account"), "alice@example.com").expect("account");
    fs::write(default_home.join("usage.json"), usage_json(0.9)).expect("usage");
    let agy = write_fake_agy(&root);
    let logout_log = root.join("logout.log");

    // Add two managed accounts: bob and carol.
    for email in ["bob@example.com", "carol@example.com"] {
        let out = Command::new(core_bin())
            .args(["account", "add", "gemini"])
            .env("HOME", &default_home)
            .env("QUOTABAR_HOME", &state_dir)
            .env("QUOTABAR_AGY", &agy)
            .env("FAKE_LOGIN_AS", email)
            .env("FAKE_LOGIN_USAGE", usage_json(0.5))
            .output()
            .expect("add");
        assert!(out.status.success());
    }

    let out = Command::new(core_bin())
        .args(["account", "remove", "gemini:bob@example.com"])
        .env("HOME", &default_home)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_AGY", &agy)
        .env("FAKE_LOGOUT_LOG", &logout_log)
        .output()
        .expect("remove bob");
    assert!(out.status.success());

    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snap");
    assert!(
        snap.accounts
            .iter()
            .all(|a| a.id != "gemini:bob@example.com")
    );
    assert!(
        snap.accounts
            .iter()
            .any(|a| a.id == "gemini:carol@example.com")
    );

    // Only carol's folder remains.
    let remaining: Vec<_> = fs::read_dir(state_dir.join("accounts/gemini"))
        .expect("accounts dir")
        .filter_map(Result::ok)
        .collect();
    assert_eq!(remaining.len(), 1);
    let profile_text =
        fs::read_to_string(remaining[0].path().join("profile.json")).expect("profile");
    assert!(profile_text.contains("gemini:carol@example.com"));

    // Signing out could also end other sign-ins of the same account, so it is never run.
    assert!(default_sentinel.exists());
    assert!(!logout_log.exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn remove_ignores_ids_that_look_like_paths() {
    let root = temp_dir("remove-paths");
    let default_home = root.join("home");
    let state_dir = root.join("state");
    let victim = root.join("victim");
    fs::create_dir_all(&default_home).expect("home");
    fs::create_dir_all(&victim).expect("victim");
    fs::write(victim.join("keep"), "important").expect("keep");
    let agy = write_fake_agy(&root);

    let abs_victim = victim.to_string_lossy().into_owned();
    for bad_id in ["../..", "gemini:../../x", "", abs_victim.as_str()] {
        let out = Command::new(core_bin())
            .args(["account", "remove", bad_id])
            .env("HOME", &default_home)
            .env("QUOTABAR_HOME", &state_dir)
            .env("QUOTABAR_AGY", &agy)
            .output()
            .expect("remove bad id");
        assert!(
            out.status.success(),
            "bad_id={bad_id:?} stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    assert!(victim.join("keep").exists(), "victim folder was touched");
    assert!(
        !state_dir.join("state.json").exists(),
        "state.json should not be written when nothing changed"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn login_may_open_a_browser_and_queries_may_not() {
    let root = temp_dir("browser");
    let default_home = root.join("home");
    let state_dir = root.join("state");
    let fake_bin = root.join("bin");
    fs::create_dir_all(&default_home).expect("home");
    fs::create_dir_all(&fake_bin).expect("bin");

    let open_log = root.join("open.log");
    write_script(
        &fake_bin,
        "open",
        &format!(
            "printf 'OPEN:%s HOME:%s\\n' \"$1\" \"$HOME\" >> '{}'",
            open_log.display()
        ),
    );
    let path_env = format!("{}:/usr/bin:/bin", fake_bin.display());

    // Fake agy that invokes `open` during both `login` and `usage --json`.
    let agy = write_script(
        &root,
        "agy",
        &format!(
            r#"case "$*" in
  "login")
    open "https://login.example.com" || true
    printf 'bob@example.com' > "$HOME/account"
    printf '%s' '{}' > "$HOME/usage.json"
    ;;
  "login --status")
    printf 'Signed in as %s (Google OAuth).\n' "$(cat "$HOME/account")"
    ;;
  "usage --json")
    open "https://query.example.com" || true
    cat "$HOME/usage.json"
    ;;
esac"#,
            usage_json(0.5)
        ),
    );

    let out = Command::new(core_bin())
        .args(["account", "add", "gemini"])
        .env("HOME", &default_home)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_AGY", &agy)
        .env("PATH", &path_env)
        .output()
        .expect("add");
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );

    let logged = fs::read_to_string(&open_log).expect("open log");
    assert!(
        logged.contains(&format!(
            "OPEN:https://login.example.com HOME:{}\n",
            default_home.display()
        )),
        "the browser must start with the real home: {logged}"
    );
    assert!(
        !logged.contains("OPEN:https://query.example.com"),
        "queries must not open browser: {logged}"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn old_state_without_is_managed_loads() {
    let root = temp_dir("old-state");
    let state_dir = root.join("state");
    fs::create_dir_all(&state_dir).expect("state dir");

    let old_json = r#"{
  "schema": 1,
  "accounts": [{
    "id": "gemini:alice@example.com",
    "source": "gemini",
    "label": "alice@example.com",
    "readAt": 1797844771,
    "changedAt": 1797844771,
    "isCurrent": true,
    "windows": [{"group": "gemini", "kind": "fiveHour", "usedPercent": 20.0, "resetsAt": 1797846600}]
  }],
  "sources": []
}"#;
    fs::write(state_dir.join("state.json"), old_json).expect("write old state");

    let out = Command::new(core_bin())
        .arg("snapshot")
        .env("HOME", &root)
        .env("QUOTABAR_HOME", &state_dir)
        .env("CLAUDE_CONFIG_DIR", root.join("no-claude"))
        .output()
        .expect("snapshot");
    assert!(out.status.success());

    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snap");
    assert_eq!(snap.accounts.len(), 1);
    assert_eq!(snap.accounts[0].id, "gemini:alice@example.com");
    assert!(!snap.accounts[0].is_managed);

    let _ = fs::remove_dir_all(&root);
}
