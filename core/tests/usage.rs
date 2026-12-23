use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Deserialize;

static COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct UsageReport {
    schema: u32,
    generated_at: i64,
    days: Vec<DayUsage>,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct DayUsage {
    day: String,
    models: BTreeMap<String, u64>,
}

struct TempEnv {
    root: PathBuf,
    home: PathBuf,
    state: PathBuf,
}

impl TempEnv {
    fn new(name: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "quotabar-usage-test-{}-{}-{}",
            name,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&root);
        let home = root.join("home");
        let state = root.join("state");
        fs::create_dir_all(&home).expect("create home");
        Self { root, home, state }
    }

    fn write(&self, rel: &str, content: &str) -> PathBuf {
        let path = self.home.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(&path, content).expect("write fixture");
        path
    }

    fn run_usage(&self, tz: &str) -> UsageReport {
        let bin = env!("CARGO_BIN_EXE_quotabar-core");
        let output = Command::new(bin)
            .arg("usage")
            .env("HOME", &self.home)
            .env("QUOTABAR_HOME", &self.state)
            .env("TZ", tz)
            .output()
            .expect("run usage");
        assert!(
            output.status.success(),
            "usage failed (status {:?}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).expect("parse UsageReport JSON")
    }
}

impl Drop for TempEnv {
    fn drop(&mut self) {
        // Restore permissions on any chmod-000 test files before cleanup.
        restore_permissions(&self.root);
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn restore_permissions(path: &Path) {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.is_dir() {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
            if let Ok(entries) = fs::read_dir(path) {
                for entry in entries.flatten() {
                    restore_permissions(&entry.path());
                }
            }
        } else {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        }
    }
}

fn write_claude_codex_agy_fixtures(env: &TempEnv) {
    // Claude: 100 + 200 + 50 = 350; synthetic skipped.
    env.write(
        ".claude/projects/proj-a/sess1.jsonl",
        concat!(
            r#"{"type":"assistant","timestamp":"2026-12-20T10:00:00Z","requestId":"req-1","message":{"id":"msg-1","model":"claude-opus-5-5-high","usage":{"input_tokens":100,"cache_creation_input_tokens":200,"cache_read_input_tokens":9999,"output_tokens":50}}}"#,
            "\n",
            r#"{"type":"assistant","timestamp":"2026-12-20T10:01:00Z","requestId":"req-2","message":{"id":"msg-2","model":"<synthetic>","usage":{"input_tokens":500,"output_tokens":500}}}"#,
            "\n"
        ),
    );
    // Codex: (1000 - 400) + 150 = 750; duplicate total_token_usage skipped.
    env.write(
        ".codex/sessions/2026/12/20/rollout-1.jsonl",
        concat!(
            r#"{"timestamp":"2026-12-20T11:00:00Z","type":"turn_context","payload":{"model":"gpt-5.3-codex"}}"#,
            "\n",
            r#"{"timestamp":"2026-12-20T11:01:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":1000,"cached_input_tokens":400,"output_tokens":150,"total_tokens":1150},"last_token_usage":{"input_tokens":1000,"cached_input_tokens":400,"output_tokens":150}}}}"#,
            "\n",
            r#"{"timestamp":"2026-12-20T11:01:05Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":1000,"cached_input_tokens":400,"output_tokens":150,"total_tokens":1150},"last_token_usage":{"input_tokens":1000,"cached_input_tokens":400,"output_tokens":150}}}}"#,
            "\n"
        ),
    );
    // agy: 300 + 120 = 420.
    env.write(
        ".gemini/antigravity-cli/brain/conv-1/.system_generated/logs/transcript.jsonl",
        concat!(
            r#"{"timestamp":"2026-12-20T12:00:00Z","step_index":3,"model":"gemini-4-neon-medium","input_tokens":300,"cache_read_tokens":8000,"output_tokens":120}"#,
            "\n"
        ),
    );
}

fn write_gemini_opencode_pi_fixtures(env: &TempEnv) {
    // Gemini CLI .json: (500 - 100) + 80 + 40 = 520.
    env.write(
        ".gemini/tmp/hash1/chats/session-1.json",
        r#"{"messages":[{"id":"g1","timestamp":"2026-12-20T13:00:00Z","model":"gemini-3.1-pro-preview-customtools","tokens":{"input":500,"cached":100,"output":80,"thoughts":40}}]}"#,
    );
    // Gemini CLI .jsonl: (200 - 50) + 30 + 20 = 200; missing model -> Other.
    env.write(
        ".gemini/tmp/hash2/session-2.jsonl",
        concat!(
            r#"{"id":"g2","timestamp":"2026-12-20T13:05:00Z","tokens":{"input":200,"cached":50,"output":30,"thoughts":20}}"#,
            "\n"
        ),
    );
    // OpenCode: 60 + 40 + 25 + 75 = 200 (2026-12-20T14:00:00Z = 1797775200000 ms).
    env.write(
        ".local/share/opencode/storage/message/ses_1/msg_1.json",
        r#"{"id":"msg_1","role":"assistant","modelID":"kimi-for-coding-highspeed","time":{"created":1797775200000},"tokens":{"input":60,"output":40,"reasoning":25,"cache":{"read":900,"write":75}}}"#,
    );
    // pi: 110 + 90 + 30 = 230.
    env.write(
        ".pi/agent/sessions/s1/log.jsonl",
        concat!(
            r#"{"id":"p1","timestamp":"2026-12-20T15:00:00Z","message":{"role":"assistant","model":"antigravity-claude-opus-4-5-thinking","usage":{"input":110,"output":90,"cacheRead":5000,"cacheWrite":30}}}"#,
            "\n"
        ),
    );
}

#[test]
fn all_six_sources_are_counted() {
    let env = TempEnv::new("six-sources");
    write_claude_codex_agy_fixtures(&env);
    write_gemini_opencode_pi_fixtures(&env);

    let report = env.run_usage("UTC");
    assert_eq!(report.schema, 1);
    assert_eq!(report.days.len(), 1);
    assert_eq!(report.days[0].day, "2026-12-20");

    let models = &report.days[0].models;
    assert_eq!(models.get("Opus 5.5"), Some(&10_349));
    assert_eq!(models.get("GPT-5.3 Codex"), Some(&1_150));
    assert_eq!(models.get("Gemini 4 Neon"), Some(&8_420));
    assert_eq!(models.get("Gemini 3.1 Pro"), Some(&620));
    assert_eq!(models.get("Other"), Some(&250));
    assert_eq!(models.get("kimi-for-coding"), Some(&1_100));
    assert_eq!(models.get("Opus 4.5"), Some(&5_230));
    assert_eq!(models.len(), 7);
}

fn claude_line(ts: &str, id: &str, req: &str, inp: u64, out: u64) -> String {
    format!(
        r#"{{"type":"assistant","timestamp":"{ts}","requestId":"{req}","message":{{"id":"{id}","model":"claude-opus-5-5","usage":{{"input_tokens":{inp},"output_tokens":{out}}}}}}}"#
    )
}

fn file_stamp(path: &Path) -> (u64, i64, i64) {
    let m = fs::metadata(path).expect("file metadata");
    (m.ino(), m.mtime(), m.mtime_nsec())
}

#[test]
fn duplicate_reply_keeps_larger_count() {
    let env = TempEnv::new("dup-larger");
    let a = format!(
        "{}\n{}\n",
        claude_line("2026-12-20T10:00:00Z", "m1", "r1", 10, 20),
        claude_line("2026-12-20T10:00:01Z", "m1", "r1", 10, 500),
    );
    env.write(".claude/projects/p1/a.jsonl", &a);
    env.write(
        ".claude/projects/p1/b.jsonl",
        &(claude_line("2026-12-20T10:00:02Z", "m1", "r1", 10, 100) + "\n"),
    );

    let first = env.run_usage("UTC");
    assert_eq!(first.days[0].models.get("Opus 5.5"), Some(&510));

    env.write(
        ".claude/projects/p1/c.jsonl",
        &(claude_line("2026-12-20T10:00:03Z", "m1", "r1", 10, 900) + "\n"),
    );
    let second = env.run_usage("UTC");
    assert_eq!(second.days[0].models.get("Opus 5.5"), Some(&910));
}

#[test]
fn partial_last_line_is_read_next_time() {
    let env = TempEnv::new("partial-line");
    let line1 = claude_line("2026-12-20T10:00:00Z", "m1", "r1", 100, 50);
    let line2 = claude_line("2026-12-20T10:01:00Z", "m2", "r2", 200, 75);
    let split = line2.len() / 2;

    let path = env.write(
        ".claude/projects/p1/live.jsonl",
        &format!("{line1}\n{}", &line2[..split]),
    );
    let first = env.run_usage("UTC");
    assert_eq!(first.days[0].models.get("Opus 5.5"), Some(&150));

    fs::write(&path, format!("{line1}\n{line2}\n")).expect("complete line2");
    let second = env.run_usage("UTC");
    assert_eq!(second.days[0].models.get("Opus 5.5"), Some(&425));
}

#[test]
fn deleted_log_keeps_history() {
    let env = TempEnv::new("deleted-log");
    let path = env.write(
        ".claude/projects/p1/old.jsonl",
        &(claude_line("2026-12-20T10:00:00Z", "m1", "r1", 300, 100) + "\n"),
    );
    let first = env.run_usage("UTC");
    assert_eq!(first.days[0].models.get("Opus 5.5"), Some(&400));

    fs::remove_file(&path).expect("delete log");
    let second = env.run_usage("UTC");
    assert_eq!(second.days[0].models.get("Opus 5.5"), Some(&400));
}

#[test]
fn truncated_log_does_not_double_count() {
    let env = TempEnv::new("truncated-log");
    let line1 = claude_line("2026-12-20T10:00:00Z", "m1", "r1", 100, 50);
    let line2 = claude_line("2026-12-20T10:01:00Z", "m2", "r2", 200, 50);

    let path = env.write(
        ".claude/projects/p1/trunc.jsonl",
        &format!("{line1}\n{line2}\n"),
    );
    let first = env.run_usage("UTC");
    assert_eq!(first.days[0].models.get("Opus 5.5"), Some(&400));

    fs::write(&path, format!("{line1}\n")).expect("truncate");
    let second = env.run_usage("UTC");
    assert_eq!(second.days[0].models.get("Opus 5.5"), Some(&400));
}

#[test]
fn unreadable_file_is_skipped() {
    let env = TempEnv::new("unreadable");
    let bad = env.write(
        ".claude/projects/p1/secret.jsonl",
        &(claude_line("2026-12-20T10:00:00Z", "m1", "r1", 999, 1) + "\n"),
    );
    fs::set_permissions(&bad, fs::Permissions::from_mode(0o000)).expect("chmod 000");

    env.write(
        ".claude/projects/p1/good.jsonl",
        &(claude_line("2026-12-20T10:00:00Z", "m2", "r2", 120, 30) + "\n"),
    );
    let report = env.run_usage("UTC");
    assert_eq!(report.days.len(), 1);
    assert_eq!(report.days[0].models.get("Opus 5.5"), Some(&150));
}

#[test]
fn day_follows_local_time_zone() {
    let env = TempEnv::new("timezone");
    let content = format!(
        "{}\n{}\n{}\n",
        claude_line("2026-12-21T07:59:00Z", "m1", "r1", 10, 1),
        claude_line("2026-12-21T08:01:00Z", "m2", "r2", 20, 2),
        claude_line("2026-07-01T06:59:00Z", "m3", "r3", 30, 3),
    );
    env.write(".claude/projects/p1/tz.jsonl", &content);

    let report = env.run_usage("America/Los_Angeles");
    let by_day: BTreeMap<&str, u64> = report
        .days
        .iter()
        .map(|d| (d.day.as_str(), *d.models.get("Opus 5.5").unwrap_or(&0)))
        .collect();
    assert_eq!(by_day.get("2026-06-30"), Some(&33));
    assert_eq!(by_day.get("2026-12-20"), Some(&11));
    assert_eq!(by_day.get("2026-12-21"), Some(&22));
}

#[test]
fn unchanged_logs_write_nothing() {
    let env = TempEnv::new("unchanged");
    env.write(
        ".claude/projects/p1/same.jsonl",
        &(claude_line("2026-12-20T10:00:00Z", "m1", "r1", 100, 50) + "\n"),
    );

    let first = env.run_usage("UTC");
    assert_eq!(first.days[0].models.get("Opus 5.5"), Some(&150));

    let rows_path = env.state.join("usage-rows.tsv");
    let files_path = env.state.join("usage-files.json");
    assert_eq!(
        fs::metadata(&rows_path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        fs::metadata(&files_path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let rows_before = file_stamp(&rows_path);
    let files_before = file_stamp(&files_path);

    std::thread::sleep(std::time::Duration::from_millis(20));
    let second = env.run_usage("UTC");
    assert_eq!(second.days, first.days);
    assert_eq!(file_stamp(&rows_path), rows_before);
    assert_eq!(file_stamp(&files_path), files_before);
}

#[test]
fn counts_from_before_cache_reads_are_read_again() {
    let env = TempEnv::new("old-counts");
    write_claude_codex_agy_fixtures(&env);
    env.run_usage("UTC");

    // What 0.2.1 left behind: a plain list of files, smaller counts, and a reply whose log is gone.
    let rows_path = env.state.join("usage-rows.tsv");
    let files_path = env.state.join("usage-files.json");
    let index: serde_json::Value = serde_json::from_slice(&fs::read(&files_path).unwrap()).unwrap();
    assert!(index["files"].is_object());
    fs::write(&files_path, index["files"].to_string()).unwrap();
    let rows = fs::read_to_string(&rows_path).unwrap();
    assert!(rows.contains("\t10349\n"));
    let old_rows = rows.replace("\t10349\n", "\t350\n")
        + "00000000000000aa\t2026-12-19\tclaude-opus-5-5\t70\n";
    fs::write(&rows_path, old_rows).unwrap();

    let report = env.run_usage("UTC");
    assert_eq!(report.days[0].day, "2026-12-19");
    assert_eq!(report.days[0].models.get("Opus 5.5"), Some(&70));
    assert_eq!(report.days[1].models.get("Opus 5.5"), Some(&10_349));
}

#[test]
fn rows_file_has_no_message_text() {
    let env = TempEnv::new("no-text");
    let secret = "SUPER_SECRET_CONVERSATION_BODY_12345";
    let line = format!(
        r#"{{"type":"assistant","timestamp":"2026-12-20T10:00:00Z","requestId":"r1","message":{{"id":"m1","model":"claude-opus-5-5","content":[{{"type":"text","text":"{secret}"}}],"usage":{{"input_tokens":50,"output_tokens":25}}}}}}"#
    ) + "\n";
    env.write(".claude/projects/p1/chat.jsonl", &line);

    let _ = env.run_usage("UTC");
    let rows_text = fs::read_to_string(env.state.join("usage-rows.tsv")).expect("read rows");
    assert!(!rows_text.contains(secret));
    assert!(!rows_text.contains("content"));
}

#[test]
fn parallel_usage_runs_share_lock_cleanly() {
    let env = TempEnv::new("parallel");
    write_claude_codex_agy_fixtures(&env);
    let bin = env!("CARGO_BIN_EXE_quotabar-core");

    let spawn = || {
        Command::new(bin)
            .arg("usage")
            .env("HOME", &env.home)
            .env("QUOTABAR_HOME", &env.state)
            .env("TZ", "UTC")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn usage")
    };
    let (c1, c2) = (spawn(), spawn());
    let (o1, o2) = (
        c1.wait_with_output().expect("wait c1"),
        c2.wait_with_output().expect("wait c2"),
    );
    assert!(o1.status.success());
    assert!(o2.status.success());
    let r1: UsageReport = serde_json::from_slice(&o1.stdout).expect("parse r1");
    let r2: UsageReport = serde_json::from_slice(&o2.stdout).expect("parse r2");
    assert_eq!(r1.days, r2.days);
    assert_eq!(r1.days[0].models.get("Opus 5.5"), Some(&10_349));
}
