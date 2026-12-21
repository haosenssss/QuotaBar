use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use quotabar_core::model::Snapshot;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "quotabar-core-int-{}-{}-{}",
        name,
        std::process::id(),
        id
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn snapshot_survives_half_written_claude_file() {
    let root = temp_dir("half-written");
    let state_dir = root.join("state");
    let claude_dir = root.join("claude");
    fs::create_dir_all(&claude_dir).expect("create claude dir");

    let valid_json = r#"{
        "oauthAccount": {
            "accountUuid": "uuid-1",
            "emailAddress": "a@b.com"
        },
        "cachedUsageUtilization": {
            "accountUuid": "uuid-1",
            "fetchedAtMs": 1797844771000,
            "utilization": {
            "five_hour": {
                "utilization": 46,
                "utilization_precise": 45.2,
                "resets_at": "2026-12-21T09:50:00.719034+00:00"
            }
            }
        }
    }"#;
    let claude_file = claude_dir.join(".claude.json");
    fs::write(&claude_file, valid_json).expect("write valid claude json");

    let bin = env!("CARGO_BIN_EXE_quotabar-core");
    let first = Command::new(bin)
        .arg("snapshot")
        .env("HOME", &root)
        .env("QUOTABAR_HOME", &state_dir)
        .env("CLAUDE_CONFIG_DIR", &claude_dir)
        .output()
        .expect("run snapshot first");
    assert!(
        first.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&first.stderr)
    );

    let first_snap: Snapshot = serde_json::from_slice(&first.stdout).expect("parse first snapshot");
    assert_eq!(first_snap.schema, 1);
    assert_eq!(first_snap.accounts.len(), 1);
    assert_eq!(first_snap.accounts[0].windows[0].used_percent, 45.2);

    // Truncate .claude.json to simulate a half-written file.
    fs::write(&claude_file, &valid_json[..valid_json.len() / 2]).expect("truncate claude json");

    let second = Command::new(bin)
        .arg("snapshot")
        .env("HOME", &root)
        .env("QUOTABAR_HOME", &state_dir)
        .env("CLAUDE_CONFIG_DIR", &claude_dir)
        .output()
        .expect("run snapshot second");
    assert!(
        second.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&second.stderr)
    );

    let second_snap: Snapshot =
        serde_json::from_slice(&second.stdout).expect("parse second snapshot");
    assert_eq!(second_snap, first_snap);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn snapshot_skips_write_when_unchanged() {
    let root = temp_dir("unchanged");
    let state_dir = root.join("state");
    let claude_dir = root.join("claude");
    fs::create_dir_all(&claude_dir).expect("create claude dir");

    let bin = env!("CARGO_BIN_EXE_quotabar-core");
    let output = Command::new(bin)
        .arg("snapshot")
        .env("HOME", &root)
        .env("QUOTABAR_HOME", &state_dir)
        .env("CLAUDE_CONFIG_DIR", &claude_dir)
        .output()
        .expect("run snapshot");
    assert!(output.status.success());

    let snap: Snapshot = serde_json::from_slice(&output.stdout).expect("parse snapshot");
    assert_eq!(snap, Snapshot::empty());
    assert!(!state_dir.join("state.json").exists());

    let _ = fs::remove_dir_all(&root);
}
