use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use quotabar_core::merge::Trust;
use quotabar_core::model::{Kind, Reading, Snapshot, Source, Window};
use quotabar_core::store::{Store, with_reading};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "quotabar-capture-int-{}-{}-{}",
            name,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn temp_dir(name: &str) -> TempDir {
    TempDir::new(name)
}

fn run_capture(
    root: &Path,
    state_dir: &Path,
    args: &[&str],
    stdin_bytes: &[u8],
) -> std::process::Output {
    let bin = env!("CARGO_BIN_EXE_quotabar-core");
    let mut child = Command::new(bin)
        .args(args)
        .env("HOME", root)
        .env("QUOTABAR_HOME", state_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn capture");
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(stdin_bytes);
    }
    child.wait_with_output().expect("wait capture")
}

fn sample_payload(email: &str, gem_rem: f64, gem_weekly_reset: &str) -> String {
    format!(
        r#"{{
  "email": "{email}",
  "quota": {{
    "gemini-5h": {{ "remaining_fraction": {gem_rem}, "reset_in_seconds": 3600 }},
    "gemini-weekly": {{ "remaining_fraction": 0.9, "reset_time": "{gem_weekly_reset}" }},
    "3p-5h": {{ "remaining_fraction": 1.0 }},
    "3p-weekly": {{ "remaining_fraction": 0.5, "reset_time": "2026-12-27T13:28:29Z" }}
  }}
}}"#
    )
}

#[test]
fn capture_adds_account_by_email() {
    let root = temp_dir("adds-email");
    let state_dir = root.path().join("state");
    let payload = sample_payload("Alice@Example.com", 0.85, "2026-12-27T05:44:01Z");

    let out = run_capture(
        root.path(),
        &state_dir,
        &["capture", "agy"],
        payload.as_bytes(),
    );
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.stdout.is_empty(),
        "capture without --then prints nothing"
    );

    let snap = Store::open(state_dir).expect("open").read().expect("read");
    assert_eq!(snap.accounts.len(), 1);
    let acc = &snap.accounts[0];
    assert_eq!(acc.id, "gemini:alice@example.com");
    assert_eq!(acc.source, Source::Gemini);
    assert_eq!(acc.label.as_deref(), Some("Alice@Example.com"));
    assert!(acc.is_current);
    assert_eq!(acc.windows.len(), 4);

    let gem_5h = acc
        .windows
        .iter()
        .find(|w| w.group.as_deref() == Some("gemini") && w.kind == Kind::FiveHour)
        .expect("gemini-5h");
    assert!((gem_5h.used_percent - 15.0).abs() < 1e-6);
    assert!(gem_5h.resets_at.is_some());
}

#[test]
fn capture_two_accounts_stay_separate() {
    let root = temp_dir("two-accounts");
    let state_dir = root.path().join("state");

    let alice = sample_payload("alice@example.com", 0.80, "2026-12-27T05:44:01Z");
    let bob = sample_payload("bob@example.com", 0.40, "2026-12-28T05:44:01Z");

    let out1 = run_capture(
        root.path(),
        &state_dir,
        &["capture", "agy"],
        alice.as_bytes(),
    );
    assert!(out1.status.success());
    let out2 = run_capture(root.path(), &state_dir, &["capture", "agy"], bob.as_bytes());
    assert!(out2.status.success());

    let snap = Store::open(state_dir).expect("open").read().expect("read");
    assert_eq!(snap.accounts.len(), 2);

    let a = snap
        .accounts
        .iter()
        .find(|x| x.id == "gemini:alice@example.com")
        .expect("alice");
    let b = snap
        .accounts
        .iter()
        .find(|x| x.id == "gemini:bob@example.com")
        .expect("bob");
    assert!(!a.is_current);
    assert!(b.is_current);
}

#[test]
fn capture_absorbs_unknown_account() {
    let root = temp_dir("absorb-unknown");
    let state_dir = root.path().join("state");

    let store = Store::open(state_dir.clone()).expect("open");
    let unknown = Reading {
        id: "gemini:unknown".to_string(),
        source: Source::Gemini,
        label: None,
        read_at: 1797800000,
        changed_at: 1797800000,
        is_current: true,
        windows: vec![Window {
            group: Some("gemini".to_string()),
            kind: Kind::Weekly,
            used_percent: 10.0,
            resets_at: Some(1798350200),
        }],
    };
    store
        .update(|s| with_reading(s, unknown, Trust::Official))
        .expect("seed unknown");

    // 2026-12-27T05:44:01Z is 1798350241, within 120s of 1798350200.
    let alice = sample_payload("alice@example.com", 0.85, "2026-12-27T05:44:01Z");
    let out = run_capture(
        root.path(),
        &state_dir,
        &["capture", "agy"],
        alice.as_bytes(),
    );
    assert!(out.status.success());

    let snap = store.read().expect("read");
    assert_eq!(snap.accounts.len(), 1);
    assert_eq!(snap.accounts[0].id, "gemini:alice@example.com");
}

#[test]
fn capture_then_passes_stdin_output_and_exit_code() {
    let root = temp_dir("then-passthrough");
    let state_dir = root.path().join("state");
    let payload = sample_payload("alice@example.com", 0.75, "2026-12-27T05:44:01Z");

    let cmd = "printf 'OUT:'; cat; printf 'ERR_MSG' >&2; exit 42";
    let out = run_capture(
        root.path(),
        &state_dir,
        &["capture", "agy", "--then", cmd],
        payload.as_bytes(),
    );
    assert_eq!(out.status.code(), Some(42));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("OUT:{payload}")
    );
    assert_eq!(String::from_utf8_lossy(&out.stderr), "ERR_MSG");

    let snap = Store::open(state_dir).expect("open").read().expect("read");
    assert_eq!(snap.accounts.len(), 1);
    assert_eq!(snap.accounts[0].id, "gemini:alice@example.com");
}

#[test]
fn capture_then_runs_even_when_state_dir_is_unwritable() {
    let root = temp_dir("unwritable");
    let locked_parent = root.path().join("locked");
    fs::create_dir_all(&locked_parent).expect("create locked");
    fs::set_permissions(&locked_parent, fs::Permissions::from_mode(0o500)).expect("chmod 500");
    let state_dir = locked_parent.join("state");

    let payload = sample_payload("alice@example.com", 0.75, "2026-12-27T05:44:01Z");
    let out = run_capture(
        root.path(),
        &state_dir,
        &["capture", "agy", "--then", "cat; exit 7"],
        payload.as_bytes(),
    );

    // Restore permissions before drop so TempDir cleanup always succeeds.
    let _ = fs::set_permissions(&locked_parent, fs::Permissions::from_mode(0o700));

    assert_eq!(out.status.code(), Some(7));
    assert_eq!(String::from_utf8_lossy(&out.stdout), payload);
}

#[test]
fn capture_ignores_garbage() {
    let root = temp_dir("garbage");
    let state_dir = root.path().join("state");

    let store = Store::open(state_dir.clone()).expect("open");
    let initial = Reading {
        id: "gemini:keep@example.com".to_string(),
        source: Source::Gemini,
        label: Some("keep@example.com".to_string()),
        read_at: 1797800000,
        changed_at: 1797800000,
        is_current: true,
        windows: vec![Window {
            group: Some("gemini".to_string()),
            kind: Kind::Weekly,
            used_percent: 20.0,
            resets_at: Some(1798350200),
        }],
    };
    let expected: Snapshot = store
        .update(|s| with_reading(s, initial, Trust::Session))
        .expect("seed");

    // Non-JSON
    let out1 = run_capture(
        root.path(),
        &state_dir,
        &["capture", "agy"],
        b"not json at all",
    );
    assert!(out1.status.success());
    assert!(out1.stdout.is_empty());

    // Valid JSON but missing email
    let no_email = br#"{"quota":{"gemini-5h":{"remaining_fraction":0.5}}}"#;
    let out2 = run_capture(root.path(), &state_dir, &["capture", "agy"], no_email);
    assert!(out2.status.success());

    // Over 1 MiB payload
    let mut huge = Vec::with_capacity(1024 * 1024 + 256);
    huge.extend_from_slice(br#"{"email":"huge@example.com","pad":""#);
    huge.resize(1024 * 1024 + 64, b'a');
    huge.extend_from_slice(br#"","quota":{"gemini-5h":{"remaining_fraction":0.5}}}"#);
    let out3 = run_capture(root.path(), &state_dir, &["capture", "agy"], &huge);
    assert!(out3.status.success());

    let after = store.read().expect("read after");
    assert_eq!(after, expected);
}

#[test]
fn parallel_captures_keep_every_account() {
    let root = temp_dir("parallel");
    let state_dir = root.path().join("state");
    let emails = [
        "a@example.com",
        "b@example.com",
        "c@example.com",
        "d@example.com",
    ];

    let mut handles = Vec::new();
    for i in 0..20 {
        let root_c = root.path().to_path_buf();
        let state_c = state_dir.clone();
        let email = emails[i % 4].to_string();
        let rem = 0.9 - (i as f64) * 0.01;
        handles.push(thread::spawn(move || {
            let payload = sample_payload(&email, rem, "2026-12-27T05:44:01Z");
            let out = run_capture(&root_c, &state_c, &["capture", "agy"], payload.as_bytes());
            assert!(
                out.status.success(),
                "worker {i} failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }));
    }
    for h in handles {
        h.join().expect("join worker");
    }

    let raw = fs::read_to_string(state_dir.join("state.json")).expect("read state.json");
    let snap: Snapshot = serde_json::from_str(&raw).expect("valid json");
    assert_eq!(snap.accounts.len(), 4);
    for email in emails {
        let id = format!("gemini:{email}");
        assert!(
            snap.accounts.iter().any(|a| a.id == id),
            "missing account {id}"
        );
    }
}
