use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use quotabar_core::model::{Failure, Kind, Snapshot, Source};
use quotabar_core::process::Command as CoreCommand;

static COUNTER: AtomicU64 = AtomicU64::new(0);
const KIMI_1: &str = "kimi:11111111-1111-4111-8111-111111111111";
const KIMI_2: &str = "kimi:22222222-2222-4222-8222-222222222222";
const GLM_1: &str = "glm:33333333-3333-4333-8333-333333333333";
const MMX_1: &str = "miniMax:44444444-4444-4444-8444-444444444444";
const DSK_1: &str = "deepSeek:55555555-5555-4555-8555-555555555555";
const OPR_1: &str = "openRouter:66666666-6666-4666-8666-666666666666";
const OCG_1: &str = "openCodeGo:77777777-7777-4777-8777-777777777777";

fn temp_dir(name: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("qb-keys-{name}-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write script");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    path
}

fn run_core(
    args: &[&str],
    state: &Path,
    engine: Option<&Path>,
    extra: &[(&str, &str)],
    stdin: &str,
) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_quotabar-core"));
    cmd.args(args)
        .env("QUOTABAR_HOME", state)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(eng) = engine {
        cmd.env("QUOTABAR_ENGINE", eng);
    }
    for (k, v) in extra {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().expect("spawn");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().expect("wait")
}

fn key_json(id: &str, label: &str, key: &str, region: Option<&str>) -> String {
    serde_json::json!({"id": id, "label": label, "key": key, "region": region}).to_string()
}

fn fake_engine(dir: &Path) -> PathBuf {
    let body = format!(
        r#"if [ -n "$KIMI_API_KEY" ]; then
  if [ "$KIMI_API_KEY" = "sk-kimi-second-2222" ]; then sed 's/"percent": 28/"percent": 71/' '{k}'; else cat '{k}'; fi
elif [ -n "$ZAI_API_KEY" ]; then cat '{z}'
elif [ -n "$MINIMAX_API_KEY" ]; then cat '{m}'
elif [ -n "$DEEPSEEK_API_KEY" ]; then cat '{d}'
elif [ -n "$OPENROUTER_API_KEY" ]; then cat '{o}'
else cat '{u}'; fi"#,
        k = fixture("engine-kimi.json").display(),
        z = fixture("engine-zai.json").display(),
        m = fixture("engine-minimax.json").display(),
        d = fixture("engine-deepseek.json").display(),
        o = fixture("engine-openrouter.json").display(),
        u = fixture("engine-unauthorized.json").display(),
    );
    write_script(dir, "fake-engine", &body)
}

#[test]
fn each_engine_source_reads_its_sample() {
    let root = temp_dir("samples");
    let (state, engine) = (root.join("state"), fake_engine(&root));
    let mut snap = Snapshot::empty();
    for (src, id, key, region) in [
        ("kimi", KIMI_1, "sk-kimi-valid-1111", Some("cn")),
        ("glm", GLM_1, "sk-glm-valid-3333", None),
        ("miniMax", MMX_1, "sk-mmx-valid-4444", Some("global")),
        ("deepSeek", DSK_1, "sk-dsk-valid-5555", None),
        ("openRouter", OPR_1, "sk-opr-valid-6666", None),
    ] {
        let out = run_core(
            &["account", "add", src],
            &state,
            Some(&engine),
            &[],
            &key_json(id, "Key ···test", key, region),
        );
        assert!(
            out.status.success(),
            "{src}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        snap = serde_json::from_slice(&out.stdout).expect("snapshot");
    }
    let acc = |id: &str| snap.accounts.iter().find(|a| a.id == id).expect(id);
    let wins = |id: &str| -> Vec<(Kind, f64)> {
        acc(id)
            .windows
            .iter()
            .map(|w| (w.kind, w.used_percent))
            .collect()
    };

    assert_eq!(
        wins(KIMI_1),
        vec![
            (Kind::FiveHour, 28.0),
            (Kind::Weekly, 35.0),
            (Kind::Monthly, 12.0)
        ]
    );
    assert!(acc(KIMI_1).is_managed && !acc(KIMI_1).is_current && acc(KIMI_1).balance.is_none());
    assert_eq!(
        wins(GLM_1),
        vec![(Kind::FiveHour, 42.0), (Kind::Weekly, 17.0)]
    );
    assert_eq!(
        wins(MMX_1),
        vec![(Kind::FiveHour, 21.0), (Kind::Weekly, 48.0)]
    );
    assert!(acc(DSK_1).windows.is_empty() && acc(DSK_1).balance.as_deref() == Some("¥42.10"));
    assert!(acc(OPR_1).windows.is_empty() && acc(OPR_1).balance.as_deref() == Some("$37.66"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn two_keys_stay_separate() {
    let root = temp_dir("two-keys");
    let (state, engine) = (root.join("state"), fake_engine(&root));
    let payload = format!(
        "[{},{}]",
        key_json(KIMI_1, "Key ···1111", "sk-kimi-first-1111", Some("cn")),
        key_json(KIMI_2, "Key ···2222", "sk-kimi-second-2222", Some("cn"))
    );
    let out = run_core(&["refresh", "kimi"], &state, Some(&engine), &[], &payload);
    assert!(out.status.success());
    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snapshot");
    let first = snap.accounts.iter().find(|a| a.id == KIMI_1).unwrap();
    let second = snap.accounts.iter().find(|a| a.id == KIMI_2).unwrap();
    assert_eq!(
        (first.label.as_deref(), first.windows[0].used_percent),
        (Some("Key ···1111"), 28.0)
    );
    assert_eq!(
        (second.label.as_deref(), second.windows[0].used_percent),
        (Some("Key ···2222"), 71.0)
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn add_finds_the_region_that_accepts_the_key() {
    let root = temp_dir("region");
    let state = root.join("state");
    let engine = write_script(
        &root,
        "region-engine",
        &format!(
            r#"if grep -q 'region = "global"' "$2"; then cat '{}'; else cat '{}'; fi"#,
            fixture("engine-kimi.json").display(),
            fixture("engine-unauthorized.json").display(),
        ),
    );
    let out = run_core(
        &["account", "add", "kimi"],
        &state,
        Some(&engine),
        &[],
        &key_json(KIMI_1, "Key ···glob", "sk-kimi-global-key", None),
    );
    assert!(out.status.success());
    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snapshot");
    assert_eq!(snap.accounts[0].region.as_deref(), Some("global"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn rejected_and_unreachable_are_told_apart() {
    let root = temp_dir("errors");
    let state = root.join("state");
    let unauth = write_script(
        &root,
        "unauth",
        &format!("cat '{}'", fixture("engine-unauthorized.json").display()),
    );
    let zai = write_script(
        &root,
        "zai-unauth",
        &format!(
            "cat '{}'",
            fixture("engine-unauthorized-zai.json").display()
        ),
    );
    let mixed = write_script(
        &root,
        "mixed",
        &format!(
            r#"if grep -q 'region = "cn"' "$2"; then cat '{}'; else cat '{}'; fi"#,
            fixture("engine-unauthorized.json").display(),
            fixture("engine-unreachable.json").display(),
        ),
    );
    let kimi_in = key_json(KIMI_1, "Key ···bad1", "sk-kimi-rejected-1", None);
    let out = run_core(
        &["account", "add", "kimi"],
        &state,
        Some(&unauth),
        &[],
        &kimi_in,
    );
    assert_eq!(
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        (Some(3), "rejected")
    );

    let glm_in = key_json(GLM_1, "Key ···bad2", "sk-glm-rejected-2", None);
    let out = run_core(&["account", "add", "glm"], &state, Some(&zai), &[], &glm_in);
    assert_eq!(
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        (Some(3), "rejected")
    );

    let out = run_core(
        &["account", "add", "kimi"],
        &state,
        Some(&mixed),
        &[],
        &kimi_in,
    );
    assert_eq!(
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        (Some(3), "unreachable")
    );
    assert!(!state.join("state.json").exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn key_never_reaches_disk_arguments_or_output() {
    let root = temp_dir("no-leak");
    let (state, audit) = (root.join("state"), root.join("audit.txt"));
    let secret = "sk-secret-never-leak-98765";
    let engine = write_script(
        &root,
        "audit-engine",
        &format!(
            "printf 'ARGS:%s\\n' \"$*\" > '{a}'\ncat \"$2\" >> '{a}'\nls -la >> '{a}'\ncat '{k}'",
            a = audit.display(),
            k = fixture("engine-kimi.json").display(),
        ),
    );
    let out = run_core(
        &["account", "add", "kimi"],
        &state,
        Some(&engine),
        &[],
        &key_json(KIMI_1, "Key ···8765", secret, Some("cn")),
    );
    assert!(out.status.success());
    for (name, text) in [
        ("stdout", String::from_utf8_lossy(&out.stdout).into_owned()),
        ("stderr", String::from_utf8_lossy(&out.stderr).into_owned()),
        ("audit", fs::read_to_string(&audit).unwrap()),
        (
            "state",
            fs::read_to_string(state.join("state.json")).unwrap(),
        ),
    ] {
        assert!(!text.contains(secret), "secret leaked in {name}");
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn engine_sees_only_its_own_variables() {
    let root = temp_dir("isolated-env");
    let (state, env_log, home_log, tmp) = (
        root.join("state"),
        root.join("env.txt"),
        root.join("home.txt"),
        root.join("tmp"),
    );
    fs::create_dir_all(&tmp).unwrap();
    let engine = write_script(
        &root,
        "env-engine",
        &format!(
            "env > '{}'\nprintf '%s' \"$HOME\" > '{}'\ncat '{}'",
            env_log.display(),
            home_log.display(),
            fixture("engine-kimi.json").display()
        ),
    );
    let extra = [
        ("PARENT_SECRET", "hidden"),
        ("ANTHROPIC_API_KEY", "sk-ant"),
        ("TMPDIR", tmp.to_str().unwrap()),
    ];
    let out = run_core(
        &["account", "add", "kimi"],
        &state,
        Some(&engine),
        &extra,
        &key_json(KIMI_1, "Key ···iso1", "sk-kimi-isolated-1", Some("cn")),
    );
    assert!(out.status.success());

    let env_text = fs::read_to_string(&env_log).unwrap();
    for forbidden in [
        "PARENT_SECRET",
        "ANTHROPIC_API_KEY",
        "QUOTABAR_HOME",
        "QUOTABAR_ENGINE",
    ] {
        assert!(!env_text.contains(forbidden), "{forbidden} leaked");
    }
    assert!(env_text.contains("PATH=/usr/bin:/bin\n"));
    assert!(env_text.contains(&format!("TMPDIR={}\n", tmp.display())));
    assert!(env_text.contains("KIMI_API_KEY=sk-kimi-isolated-1\n"));
    assert!(!PathBuf::from(fs::read_to_string(&home_log).unwrap()).exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn keys_with_whitespace_or_control_characters_are_refused() {
    let root = temp_dir("bad-keys");
    let (state, marker) = (root.join("state"), root.join("ran"));
    let engine = write_script(&root, "marker", &format!("touch '{}'", marker.display()));
    for key in [
        "short",
        "sk-a b-1234",
        "sk-a\nb-1234",
        "sk-a\"b-1234",
        "sk-a\\b-1234",
        "sk-a\x07b-1234",
        " sk-lead-1234",
    ] {
        let out = run_core(
            &["account", "add", "kimi"],
            &state,
            Some(&engine),
            &[],
            &key_json(KIMI_1, "Key ···bad0", key, Some("cn")),
        );
        assert_eq!(
            (
                out.status.code(),
                String::from_utf8_lossy(&out.stderr).trim()
            ),
            (Some(3), "failed")
        );
    }
    assert!(!marker.exists(), "engine must not run for invalid keys");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn accounts_without_a_key_are_dropped() {
    let root = temp_dir("drop-missing");
    let (state, engine) = (root.join("state"), fake_engine(&root));
    let k1 = key_json(KIMI_1, "Key ···1111", "sk-kimi-first-1111", Some("cn"));
    let k2 = key_json(KIMI_2, "Key ···2222", "sk-kimi-second-2222", Some("cn"));
    assert!(
        run_core(
            &["refresh", "kimi"],
            &state,
            Some(&engine),
            &[],
            &format!("[{k1},{k2}]")
        )
        .status
        .success()
    );
    assert!(
        run_core(
            &["account", "add", "deepSeek"],
            &state,
            Some(&engine),
            &[],
            &key_json(DSK_1, "Key ···5555", "sk-dsk-valid-5555", None)
        )
        .status
        .success()
    );

    let out = run_core(
        &["refresh", "kimi"],
        &state,
        Some(&engine),
        &[],
        &format!("[{k1}]"),
    );
    assert!(out.status.success());
    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snapshot");
    let ids: Vec<&str> = snap.accounts.iter().map(|a| a.id.as_str()).collect();
    assert!(ids.contains(&KIMI_1) && !ids.contains(&KIMI_2) && ids.contains(&DSK_1));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn missing_engine_keeps_old_numbers() {
    let root = temp_dir("missing-engine");
    let (state, engine) = (root.join("state"), fake_engine(&root));
    let input = key_json(KIMI_1, "Key ···1111", "sk-kimi-first-1111", Some("cn"));
    assert!(
        run_core(
            &["account", "add", "kimi"],
            &state,
            Some(&engine),
            &[],
            &input
        )
        .status
        .success()
    );

    let out = run_core(
        &["refresh", "kimi"],
        &state,
        Some(&root.join("missing")),
        &[],
        &format!("[{input}]"),
    );
    assert!(out.status.success());
    let snap: Snapshot = serde_json::from_slice(&out.stdout).expect("snapshot");
    assert_eq!(snap.accounts[0].windows[0].used_percent, 28.0);
    let status = snap
        .sources
        .iter()
        .find(|s| s.source == Source::Kimi)
        .unwrap();
    assert!(!status.is_installed && status.last_error == Some(Failure::NotInstalled));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn opencode_reads_the_three_limits() {
    let root = temp_dir("opencode");
    let state = root.join("state");
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}/usage", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        for _ in 0..3 {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let resp = if req.contains("Bearer sk-oc-valid-1234") {
                let body = r#"{"usage":{"rolling":{"status":"ok","percent":30,"resetsAt":"2026-11-21T15:00:00.000Z"},"weekly":{"status":"ok","percent":45,"resetsAt":"2026-11-27T00:00:00.000Z"},"monthly":{"status":"ok","percent":10,"resetsAt":"2026-12-01T00:00:00.000Z"}}}"#;
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
            } else if req.contains("Bearer sk-oc-noplan-1234") {
                "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n".to_string()
            } else {
                "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n".to_string()
            };
            let _ = s.write_all(resp.as_bytes());
        }
    });
    let env = [("QUOTABAR_OPENCODE_URL", url.as_str())];
    let out = run_core(
        &["account", "add", "openCodeGo"],
        &state,
        None,
        &env,
        &key_json(OCG_1, "Key ···1234", "sk-oc-valid-1234", None),
    );
    assert!(out.status.success());
    let snap: Snapshot = serde_json::from_slice(&out.stdout).unwrap();
    let wins: Vec<_> = snap.accounts[0]
        .windows
        .iter()
        .map(|w| (w.kind, w.used_percent))
        .collect();
    assert_eq!(
        wins,
        vec![
            (Kind::FiveHour, 30.0),
            (Kind::Weekly, 45.0),
            (Kind::Monthly, 10.0)
        ]
    );

    let out = run_core(
        &["account", "add", "openCodeGo"],
        &state,
        None,
        &env,
        &key_json(OCG_1, "Key ···nopl", "sk-oc-noplan-1234", None),
    );
    assert_eq!(
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        (Some(3), "noPlan")
    );

    let out = run_core(
        &["account", "add", "openCodeGo"],
        &state,
        None,
        &env,
        &key_json(OCG_1, "Key ···bad0", "sk-oc-bad-1234", None),
    );
    assert_eq!(
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        (Some(3), "rejected")
    );
    server.join().unwrap();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn debug_output_hides_secrets() {
    let cmd = CoreCommand {
        program: PathBuf::from("/usr/bin/curl"),
        arguments: vec!["--config".to_string(), "-".to_string()],
        environment: vec![("KIMI_API_KEY".to_string(), "sk-env-secret-999".to_string())],
        timeout: Duration::from_secs(20),
        allows_browser: false,
        is_isolated: true,
        files: vec![(
            "config.toml".to_string(),
            "[kimi]\nenabled = true\n".to_string(),
        )],
        stdin: Some("header = \"Authorization: Bearer sk-stdin-secret-888\"\n".to_string()),
        ends_when: None,
    };
    let text = format!("{cmd:?}");
    assert!(!text.contains("sk-env-secret-999"), "env leaked: {text}");
    assert!(
        !text.contains("sk-stdin-secret-888"),
        "stdin leaked: {text}"
    );
}
