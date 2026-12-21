use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use quotabar_core::codex;
use quotabar_core::model::{Failure, Kind, Snapshot, Source};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "quotabar-codex-int-{name}-{}-{id}",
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

fn core_bin() -> &'static str {
    env!("CARGO_BIN_EXE_quotabar-core")
}

/// Fake `codex` driven by files inside `$CODEX_HOME` (or `$HOME/.codex` if unset):
/// - `dir/responses.jsonl`: lines emitted by `app-server` before waiting for stdin EOF
/// - `FAKE_LOGIN_RESPONSES`: file copied to `dir/responses.jsonl` on `login`
fn write_fake_codex(dir: &Path) -> PathBuf {
    write_script(
        dir,
        "codex",
        r#"cfg="${CODEX_HOME:-$HOME/.codex}"
case "$1" in
  --version)
    echo "codex-cli 0.179.0"
    exit 0
    ;;
  login)
    mkdir -p "$cfg"
    if [ -n "$FAKE_LOGIN_RESPONSES" ]; then
      cp "$FAKE_LOGIN_RESPONSES" "$cfg/responses.jsonl"
      exit 0
    fi
    exit 1
    ;;
  app-server)
    if [ -f "$cfg/responses.jsonl" ]; then
      cat "$cfg/responses.jsonl"
    else
      printf '%s\n' \
        '{"id":0,"result":{"userAgent":"codex","codexHome":"/tmp","platformFamily":"unix","platformOs":"macos"}}' \
        '{"method":"remoteControl/status/changed","params":{},"emittedAtMs":1797852747351}' \
        '{"id":1,"result":{"account":null,"userId":null,"requiresOpenaiAuth":true,"workspaceRouting":null}}' \
        '{"error":{"code":-32600,"message":"codex account authentication required to read rate limits"},"id":2}'
    fi
    # Stay open until stdin closes, just like the real app-server.
    cat >/dev/null
    exit 0
    ;;
  *)
    exit 8
    ;;
esac"#,
    )
}

fn account_line(email: &str) -> String {
    format!(
        r#"{{"id":1,"result":{{"account":{{"type":"chatgpt","email":"{email}","planType":"plus"}}}}}}"#
    )
}

fn run_refresh_codex(root: &Path, codex_bin: &Path, codex_home: &Path) -> Snapshot {
    let out = Command::new(core_bin())
        .args(["refresh", "codex"])
        .env("HOME", root)
        .env("QUOTABAR_HOME", root.join("state"))
        .env("QUOTABAR_CODEX", codex_bin)
        .env("CODEX_HOME", codex_home)
        .output()
        .expect("refresh codex");
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("snapshot")
}

#[test]
fn codex_reads_windows_by_duration() {
    let root = temp_dir("windows");
    let codex_bin = write_fake_codex(&root);
    let codex_home = root.join("codex-home");
    fs::create_dir_all(&codex_home).expect("codex home");

    // Case 1: Normal (rateLimitsByLimitId["codex"] preferred over rateLimits),
    // includes out-of-range clamp and monthly duration.
    let normal = format!(
        "{}\n{}\n",
        account_line("Alice@Example.com"),
        r#"{"id":2,"result":{"rateLimits":{"limitId":"other","primary":{"usedPercent":99,"windowDurationMins":300,"resetsAt":1797846600}},"rateLimitsByLimitId":{"codex":{"limitId":"codex","primary":{"usedPercent":42,"windowDurationMins":300,"resetsAt":1797846600},"secondary":{"usedPercent":120,"windowDurationMins":10080,"resetsAt":1798365000}}}}}"#
    );
    fs::write(codex_home.join("responses.jsonl"), &normal).expect("write normal");
    let snap = run_refresh_codex(&root, &codex_bin, &codex_home);
    assert_eq!(snap.accounts.len(), 1);
    let acc = &snap.accounts[0];
    assert_eq!(acc.id, "codex:alice@example.com");
    assert_eq!(acc.source, Source::Codex);
    assert_eq!(acc.label.as_deref(), Some("Alice@Example.com"));
    assert!(acc.is_current && !acc.is_managed);
    assert_eq!(acc.windows.len(), 2);
    let w5 = acc
        .windows
        .iter()
        .find(|w| w.kind == Kind::FiveHour)
        .expect("5h");
    let ww = acc
        .windows
        .iter()
        .find(|w| w.kind == Kind::Weekly)
        .expect("weekly");
    assert_eq!(w5.used_percent, 42.0);
    assert_eq!(w5.resets_at, Some(1797846600));
    assert_eq!(ww.used_percent, 100.0);
    assert_eq!(ww.resets_at, Some(1798365000));

    // Case 2: Weekly only (secondary is null).
    let weekly_only = format!(
        "{}\n{}\n",
        account_line("alice@example.com"),
        r#"{"id":2,"result":{"rateLimitsByLimitId":{"codex":{"primary":{"usedPercent":18,"windowDurationMins":10080,"resetsAt":1798365000},"secondary":null}}}}"#
    );
    fs::write(codex_home.join("responses.jsonl"), &weekly_only).expect("write weekly only");
    let snap = run_refresh_codex(&root, &codex_bin, &codex_home);
    assert_eq!(snap.accounts[0].windows.len(), 1);
    assert_eq!(snap.accounts[0].windows[0].kind, Kind::Weekly);
    assert_eq!(snap.accounts[0].windows[0].used_percent, 18.0);

    // Case 3: Reversed order (weekly in primary, 5h in secondary) + rateLimitsByLimitId is null.
    let reversed = format!(
        "{}\n{}\n",
        account_line("alice@example.com"),
        r#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":65,"windowDurationMins":10080,"resetsAt":1798365000},"secondary":{"usedPercent":12,"windowDurationMins":300,"resetsAt":1797846600}},"rateLimitsByLimitId":null}}"#
    );
    fs::write(codex_home.join("responses.jsonl"), &reversed).expect("write reversed");
    let snap = run_refresh_codex(&root, &codex_bin, &codex_home);
    let w5 = snap.accounts[0]
        .windows
        .iter()
        .find(|w| w.kind == Kind::FiveHour)
        .expect("5h");
    let ww = snap.accounts[0]
        .windows
        .iter()
        .find(|w| w.kind == Kind::Weekly)
        .expect("weekly");
    assert_eq!(w5.used_percent, 12.0);
    assert_eq!(ww.used_percent, 65.0);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn codex_signed_out_is_recognized() {
    let root = temp_dir("signed-out");
    let codex_bin = write_fake_codex(&root);
    let codex_home = root.join("codex-home");
    fs::create_dir_all(&codex_home).expect("codex home");

    // Exact transcript from the plan.
    let transcript = concat!(
        r#"{"id":0,"result":{"userAgent":"codex","codexHome":"/tmp","platformFamily":"unix","platformOs":"macos"}}"#,
        "\n",
        r#"{"method":"remoteControl/status/changed","params":{},"emittedAtMs":1797852747351}"#,
        "\n",
        r#"{"id":1,"result":{"account":null,"userId":null,"requiresOpenaiAuth":true,"workspaceRouting":null}}"#,
        "\n",
        r#"{"error":{"code":-32600,"message":"codex account authentication required to read rate limits"},"id":2}"#,
        "\n"
    );
    fs::write(codex_home.join("responses.jsonl"), transcript).expect("write transcript");

    let snap = run_refresh_codex(&root, &codex_bin, &codex_home);
    assert!(snap.accounts.is_empty());
    let status = snap
        .sources
        .iter()
        .find(|s| s.source == Source::Codex)
        .expect("codex status");
    assert!(status.is_installed);
    assert_eq!(status.failures, 1);
    assert_eq!(status.last_error, Some(Failure::SignedOut));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn codex_ignores_notifications_and_noise() {
    let root = temp_dir("noise");
    let codex_bin = write_fake_codex(&root);
    let codex_home = root.join("codex-home");
    fs::create_dir_all(&codex_home).expect("codex home");

    let noisy = format!(
        "warning: experimental feature enabled\n\
         not json at all {{{{\n\
         {{\"method\":\"some/notification\",\"params\":{{\"x\":1}}}}\n\
         {{\"id\":0,\"result\":{{}}}}\n\
         {}\n\
         {{\"method\":\"another/event\",\"params\":{{}}}}\n\
         {{\"id\":2,\"result\":{{\"rateLimits\":{{\"primary\":{{\"usedPercent\":33,\"windowDurationMins\":300,\"resetsAt\":1797846600}}}},\"rateLimitsByLimitId\":null}}}}\n",
        account_line("noisy@example.com")
    );
    fs::write(codex_home.join("responses.jsonl"), noisy).expect("write noisy");

    let snap = run_refresh_codex(&root, &codex_bin, &codex_home);
    assert_eq!(snap.accounts.len(), 1);
    assert_eq!(snap.accounts[0].id, "codex:noisy@example.com");
    assert_eq!(snap.accounts[0].windows[0].used_percent, 33.0);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn codex_silence_times_out_without_leftovers() {
    let root = temp_dir("silence");
    let pid_file = root.join("child.pid");
    let silent = write_script(
        &root,
        "codex",
        &format!(
            r#"case "$1" in
  --version) echo "codex-cli 0.179.0"; exit 0 ;;
  app-server)
    sleep 60 &
    echo $! > '{}'
    wait
    ;;
esac"#,
            pid_file.display()
        ),
    );

    // macOS checks a new script the first time it runs, which can take longer than the limit below.
    let warmed_up = Command::new(&silent).arg("--version").status();
    assert!(warmed_up.expect("warm up").success());
    let result = codex::query_with_timeout(&silent, None, Duration::from_secs(4));
    assert_eq!(result, Err(Failure::TimedOut));

    let pid: i32 = fs::read_to_string(&pid_file)
        .expect("read pid")
        .trim()
        .parse()
        .expect("parse pid");
    let mut alive = true;
    for _ in 0..40 {
        if unsafe { libc::kill(pid, 0) } != 0 {
            alive = false;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!alive, "silent app-server child {pid} still alive");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn codex_early_exit_is_a_failure() {
    let root = temp_dir("early-exit");
    let codex_bin = write_script(
        &root,
        "codex",
        r#"case "$1" in
  --version) echo "codex-cli 0.179.0"; exit 0 ;;
  app-server)
    echo '{"id":0,"result":{}}'
    exit 0
    ;;
esac"#,
    );
    let codex_home = root.join("codex-home");
    fs::create_dir_all(&codex_home).expect("codex home");

    let snap = run_refresh_codex(&root, &codex_bin, &codex_home);
    assert!(snap.accounts.is_empty());
    let status = snap
        .sources
        .iter()
        .find(|s| s.source == Source::Codex)
        .expect("codex status");
    assert!(status.is_installed);
    assert_eq!(status.last_error, Some(Failure::Failed));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn codex_broken_install_is_not_installed() {
    let root = temp_dir("broken");
    let broken = write_script(&root, "codex", "echo 'missing binary' >&2\nexit 1");
    let codex_home = root.join("codex-home");
    fs::create_dir_all(&codex_home).expect("codex home");

    let snap = run_refresh_codex(&root, &broken, &codex_home);
    let status = snap
        .sources
        .iter()
        .find(|s| s.source == Source::Codex)
        .expect("codex status");
    assert!(!status.is_installed);
    assert_eq!(status.last_error, Some(Failure::NotInstalled));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn codex_skips_a_broken_copy() {
    let root = temp_dir("skip-broken");
    let broken_dir = root.join("bin-broken");
    let good_dir = root.join("bin-good");
    let codex_home = root.join("codex-home");
    fs::create_dir_all(&broken_dir).expect("broken dir");
    fs::create_dir_all(&good_dir).expect("good dir");
    fs::create_dir_all(&codex_home).expect("codex home");

    write_script(&broken_dir, "codex", "exit 1");
    write_fake_codex(&good_dir);

    let responses = format!(
        "{}\n{}\n",
        account_line("alice@example.com"),
        r#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":25,"windowDurationMins":300,"resetsAt":1797846600}},"rateLimitsByLimitId":null}}"#
    );
    fs::write(codex_home.join("responses.jsonl"), responses).expect("responses");

    let path_env = format!(
        "{}:{}:/usr/bin:/bin",
        broken_dir.display(),
        good_dir.display()
    );
    let out = Command::new(core_bin())
        .args(["refresh", "codex"])
        .env("HOME", &root)
        .env("QUOTABAR_HOME", root.join("state"))
        .env("CODEX_HOME", &codex_home)
        .env("PATH", &path_env)
        .env_remove("QUOTABAR_CODEX")
        .output()
        .expect("refresh codex");
    assert!(out.status.success());

    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snapshot");
    assert_eq!(snap.accounts.len(), 1);
    assert_eq!(snap.accounts[0].id, "codex:alice@example.com");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn codex_npm_script_finds_node_next_to_it() {
    let root = temp_dir("npm-node");
    let nvm_bin = root.join("nvm-bin");
    let codex_home = root.join("codex-home");
    fs::create_dir_all(&nvm_bin).expect("nvm bin");
    fs::create_dir_all(&codex_home).expect("codex home");

    // Fake `node` placed next to `codex` (not on PATH).
    write_script(
        &nvm_bin,
        "node",
        r#"shift
case "$1" in
  --version) echo "codex-cli 0.179.0"; exit 0 ;;
  app-server)
    cat "$CODEX_HOME/responses.jsonl"
    cat >/dev/null
    exit 0
    ;;
  *) exit 1 ;;
esac"#,
    );
    // npm-style shebang script that relies on `env node` finding sibling `node`.
    let codex_script = nvm_bin.join("codex");
    fs::write(&codex_script, "#!/usr/bin/env node\n// fake npm codex\n").expect("write codex");
    fs::set_permissions(&codex_script, fs::Permissions::from_mode(0o755)).expect("chmod");

    let responses = format!(
        "{}\n{}\n",
        account_line("npm@example.com"),
        r#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":40,"windowDurationMins":300,"resetsAt":1797846600}},"rateLimitsByLimitId":null}}"#
    );
    fs::write(codex_home.join("responses.jsonl"), responses).expect("responses");

    let out = Command::new(core_bin())
        .args(["refresh", "codex"])
        .env("HOME", &root)
        .env("QUOTABAR_HOME", root.join("state"))
        .env("QUOTABAR_CODEX", &codex_script)
        .env("CODEX_HOME", &codex_home)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("refresh codex");
    assert!(out.status.success());

    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snapshot");
    assert_eq!(snap.accounts.len(), 1);
    assert_eq!(snap.accounts[0].id, "codex:npm@example.com");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn codex_add_and_remove() {
    let root = temp_dir("add-remove");
    let state_dir = root.join("state");
    let default_home = root.join("default-codex");
    fs::create_dir_all(&default_home).expect("default home");
    let codex_bin = write_fake_codex(&root);

    let bob_responses = root.join("bob.jsonl");
    fs::write(
        &bob_responses,
        format!(
            "{}\n{}\n",
            account_line("Bob@Example.com"),
            r#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":30,"windowDurationMins":300,"resetsAt":1797846600}},"rateLimitsByLimitId":null}}"#
        ),
    )
    .expect("bob responses");

    let add = Command::new(core_bin())
        .args(["account", "add", "codex"])
        .env("HOME", &root)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_CODEX", &codex_bin)
        .env("CODEX_HOME", &default_home)
        .env("FAKE_LOGIN_RESPONSES", &bob_responses)
        .output()
        .expect("add codex");
    assert!(
        add.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&add.stderr)
    );
    let snap: Snapshot = serde_json::from_slice(&add.stdout).expect("snap");
    assert_eq!(snap.accounts.len(), 1);
    let bob = &snap.accounts[0];
    assert_eq!(bob.id, "codex:bob@example.com");
    assert_eq!(bob.label.as_deref(), Some("Bob@Example.com"));
    assert!(!bob.is_current && bob.is_managed);
    assert_eq!(bob.windows[0].used_percent, 30.0);

    let entries: Vec<_> = fs::read_dir(state_dir.join("accounts/codex"))
        .expect("codex accounts dir")
        .filter_map(Result::ok)
        .collect();
    assert_eq!(entries.len(), 1);

    let remove = Command::new(core_bin())
        .args(["account", "remove", "codex:bob@example.com"])
        .env("HOME", &root)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_CODEX", &codex_bin)
        .env("CODEX_HOME", &default_home)
        .output()
        .expect("remove codex");
    assert!(remove.status.success());
    let snap: Snapshot = serde_json::from_slice(&remove.stdout).expect("snap");
    assert!(snap.accounts.is_empty());
    let remaining = fs::read_dir(state_dir.join("accounts/codex"))
        .map(|rd| rd.count())
        .unwrap_or(0);
    assert_eq!(remaining, 0);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn codex_two_accounts_stay_separate() {
    let root = temp_dir("two-accounts");
    let state_dir = root.join("state");
    let default_home = root.join("default-codex");
    fs::create_dir_all(&default_home).expect("default home");
    let codex_bin = write_fake_codex(&root);

    fs::write(
        default_home.join("responses.jsonl"),
        format!(
            "{}\n{}\n",
            account_line("alice@example.com"),
            r#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":15,"windowDurationMins":300,"resetsAt":1797846600}},"rateLimitsByLimitId":null}}"#
        ),
    )
    .expect("alice responses");

    let bob_responses = root.join("bob.jsonl");
    fs::write(
        &bob_responses,
        format!(
            "{}\n{}\n",
            account_line("bob@example.com"),
            r#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":70,"windowDurationMins":300,"resetsAt":1797846600}},"rateLimitsByLimitId":null}}"#
        ),
    )
    .expect("bob responses");

    let add = Command::new(core_bin())
        .args(["account", "add", "codex"])
        .env("HOME", &root)
        .env("QUOTABAR_HOME", &state_dir)
        .env("QUOTABAR_CODEX", &codex_bin)
        .env("CODEX_HOME", &default_home)
        .env("FAKE_LOGIN_RESPONSES", &bob_responses)
        .output()
        .expect("add bob");
    assert!(add.status.success());

    let snap = run_refresh_codex(&root, &codex_bin, &default_home);
    let alice = snap
        .accounts
        .iter()
        .find(|a| a.id == "codex:alice@example.com")
        .expect("alice");
    let bob = snap
        .accounts
        .iter()
        .find(|a| a.id == "codex:bob@example.com")
        .expect("bob");
    assert!(alice.is_current && !alice.is_managed);
    assert!(!bob.is_current && bob.is_managed);
    assert_eq!(alice.windows[0].used_percent, 15.0);
    assert_eq!(bob.windows[0].used_percent, 70.0);

    // Default codex home was never overwritten by bob.
    let default_text = fs::read_to_string(default_home.join("responses.jsonl")).expect("default");
    assert!(default_text.contains("alice@example.com"));
    assert!(!default_text.contains("bob@example.com"));

    let _ = fs::remove_dir_all(&root);
}
