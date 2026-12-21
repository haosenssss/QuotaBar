use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as StdCommand, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::model::Failure;

const MAX_OUTPUT_BYTES: usize = 1024 * 1024;
const TERM_GRACE: Duration = Duration::from_secs(2);
/// How long to wait for the last output once the program itself has ended.
const DRAIN_GRACE: Duration = Duration::from_secs(1);
const POLL_INTERVAL: Duration = Duration::from_millis(20);

const SIGNED_OUT_PHRASES: [&str; 7] = [
    "not logged in",
    "not signed in",
    "unauthenticated",
    "authentication required",
    "please log in",
    "please sign in",
    "/login",
];

static SANDBOX_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
pub struct Command {
    pub program: PathBuf,
    pub arguments: Vec<String>,
    pub environment: Vec<(String, String)>,
    pub timeout: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
}

struct SandboxDir(PathBuf);

impl SandboxDir {
    fn new() -> io::Result<Self> {
        let id = SANDBOX_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("quotabar-run-{}-{}", std::process::id(), id));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir)?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        // Stub browser launchers so signed-out CLIs cannot pop open a browser window.
        write_stub(&dir.join("open"))?;
        write_stub(&dir.join("xdg-open"))?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for SandboxDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_stub(path: &Path) -> io::Result<()> {
    fs::write(path, "#!/bin/sh\nexit 1\n")?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

pub fn run(command: &Command) -> Result<Output, Failure> {
    let sandbox = SandboxDir::new().map_err(|_| Failure::Failed)?;
    let mut child = spawn_child(command, sandbox.path())?;
    let stdout = child.stdout.take().ok_or(Failure::Failed)?;
    let stderr = child.stderr.take().ok_or(Failure::Failed)?;

    let stdout = Drain::start(stdout);
    let stderr = Drain::start(stderr);

    let status = wait_with_timeout(&mut child, command.timeout)?;
    let drained_by = Instant::now() + DRAIN_GRACE;
    // Anything it left running would keep the pipes open and never be cleaned up.
    signal_group(&child, libc::SIGKILL);
    let stdout_text = stdout.finish(drained_by);
    let stderr_text = stderr.finish(drained_by);

    if status.success() {
        return Ok(Output {
            stdout: stdout_text,
            stderr: stderr_text,
        });
    }
    if is_signed_out(&stdout_text) || is_signed_out(&stderr_text) {
        Err(Failure::SignedOut)
    } else {
        Err(Failure::Failed)
    }
}

pub fn is_signed_out(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    SIGNED_OUT_PHRASES.iter().any(|p| lower.contains(p))
}

fn is_blocked_env(key: &str) -> bool {
    key == "CLAUDECODE"
        || key.starts_with("CLAUDE_CODE_")
        || key == "ANTHROPIC_API_KEY"
        || key == "ANTHROPIC_AUTH_TOKEN"
}

fn build_env(command: &Command, sandbox: &Path) -> BTreeMap<String, OsString> {
    let mut vars: BTreeMap<String, OsString> = env::vars_os()
        .filter_map(|(k, v)| {
            let key = k.into_string().ok()?;
            (!is_blocked_env(&key)).then_some((key, v))
        })
        .collect();
    for (k, v) in &command.environment {
        if !is_blocked_env(k) {
            vars.insert(k.clone(), OsString::from(v));
        }
    }

    let mut path_entries = vec![sandbox.to_path_buf()];
    if let Some(existing) = vars.get("PATH") {
        path_entries.extend(env::split_paths(existing));
    }
    if let Ok(joined) = env::join_paths(path_entries) {
        vars.insert("PATH".to_string(), joined);
    }
    vars.insert("BROWSER".to_string(), sandbox.join("open").into_os_string());
    vars
}

fn spawn_child(command: &Command, sandbox: &Path) -> Result<Child, Failure> {
    let mut cmd = StdCommand::new(&command.program);
    cmd.args(&command.arguments)
        .current_dir(sandbox)
        .env_clear()
        .envs(build_env(command, sandbox))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    // Its own process group, so that everything it starts can be ended with it.
    cmd.process_group(0);

    cmd.spawn().map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => Failure::NotInstalled,
        _ => Failure::Failed,
    })
}

/// Collects output on its own thread. A detached process can hold the pipe open
/// forever, so `finish` takes what has arrived instead of waiting for the end.
struct Drain {
    text: Arc<Mutex<Vec<u8>>>,
    reader: thread::JoinHandle<()>,
}

impl Drain {
    fn start(mut pipe: impl Read + Send + 'static) -> Self {
        let text = Arc::new(Mutex::new(Vec::new()));
        let shared = Arc::clone(&text);
        let reader = thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            while let Ok(count) = pipe.read(&mut chunk) {
                if count == 0 {
                    break;
                }
                let mut text = shared.lock().unwrap_or_else(PoisonError::into_inner);
                let room = MAX_OUTPUT_BYTES.saturating_sub(text.len());
                text.extend_from_slice(&chunk[..count.min(room)]);
            }
        });
        Self { text, reader }
    }

    fn finish(self, by: Instant) -> String {
        while !self.reader.is_finished() && Instant::now() < by {
            thread::sleep(POLL_INTERVAL);
        }
        let text = self.text.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&text).into_owned()
    }
}

fn wait_with_timeout(child: &mut Child, timeout: Duration) -> Result<ExitStatus, Failure> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    terminate_group(child);
                    return Err(Failure::TimedOut);
                }
                thread::sleep(POLL_INTERVAL);
            }
            Err(_) => {
                terminate_group(child);
                return Err(Failure::Failed);
            }
        }
    }
}

fn signal_group(child: &Child, signal: libc::c_int) -> bool {
    // SAFETY: only sends a signal, to the group created for this child.
    unsafe { libc::kill(-(child.id() as libc::pid_t), signal) == 0 }
}

fn terminate_group(child: &mut Child) {
    signal_group(child, libc::SIGTERM);
    let kill_at = Instant::now() + TERM_GRACE;
    let mut reaped = false;
    while Instant::now() < kill_at {
        if !reaped && matches!(child.try_wait(), Ok(Some(_))) {
            reaped = true;
        }
        if reaped && !signal_group(child, 0) {
            return;
        }
        thread::sleep(POLL_INTERVAL);
    }
    signal_group(child, libc::SIGKILL);
    if !reaped {
        let _ = child.wait();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use super::*;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "quotabar-proc-{}-{}-{}",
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

    #[test]
    fn run_times_out_and_kills_grandchildren() {
        let dir = temp_dir("timeout");
        let pid_file = dir.join("grandchild.pid");
        let script = write_script(
            &dir,
            "hang.sh",
            &format!("sleep 60 &\necho $! > '{}'\nwait", pid_file.display()),
        );

        let cmd = Command {
            program: script,
            arguments: vec![],
            environment: vec![],
            // macOS checks a new script before its first run, which can take over a second.
            timeout: Duration::from_secs(4),
        };
        let result = run(&cmd);
        assert_eq!(result, Err(Failure::TimedOut));

        let pid: i32 = fs::read_to_string(&pid_file)
            .expect("read grandchild pid")
            .trim()
            .parse()
            .expect("parse pid");

        let mut alive = true;
        for _ in 0..20 {
            let rc = unsafe { libc::kill(pid, 0) };
            if rc != 0 {
                alive = false;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(!alive, "grandchild process {pid} should not be alive");

        let _ = fs::remove_dir_all(&dir);
    }

    fn quick(script: PathBuf) -> (Result<Output, Failure>, Duration) {
        let started = Instant::now();
        let result = run(&Command {
            program: script,
            arguments: vec![],
            environment: vec![],
            timeout: Duration::from_secs(10),
        });
        (result, started.elapsed())
    }

    #[test]
    fn run_does_not_wait_for_a_background_process() {
        let dir = temp_dir("background");
        let script = write_script(&dir, "background.sh", "sleep 8 &\necho ready");
        let (result, took) = quick(script);
        assert_eq!(result.expect("run").stdout, "ready\n");
        assert!(took < Duration::from_secs(4), "took {took:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_does_not_wait_for_a_detached_process() {
        let dir = temp_dir("detached");
        let detach = "perl -e 'use POSIX; exit if fork; POSIX::setsid(); sleep 8'";
        let script = write_script(&dir, "detached.sh", &format!("{detach}\necho ready"));
        let (result, took) = quick(script);
        assert_eq!(result.expect("run").stdout, "ready\n");
        assert!(took < Duration::from_secs(4), "took {took:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_hides_browser_and_api_key() {
        let dir = temp_dir("env");
        let script = write_script(
            &dir,
            "inspect.sh",
            "printf 'OPEN=%s\\nBROWSER=%s\\nKEY=%s\\nTOKEN=%s\\nCC=%s\\nCCX=%s\\n' \
             \"$(command -v open)\" \"$BROWSER\" \"$ANTHROPIC_API_KEY\" \
             \"$ANTHROPIC_AUTH_TOKEN\" \"$CLAUDECODE\" \"$CLAUDE_CODE_FOO\"\n\
             open https://example.com; printf 'OPEN_RC=%d\\n' $?",
        );

        let cmd = Command {
            program: script,
            arguments: vec![],
            environment: vec![
                (
                    "ANTHROPIC_API_KEY".to_string(),
                    "sk-should-be-hidden".to_string(),
                ),
                ("ANTHROPIC_AUTH_TOKEN".to_string(), "tok-hidden".to_string()),
                ("CLAUDECODE".to_string(), "1".to_string()),
                ("CLAUDE_CODE_FOO".to_string(), "bar".to_string()),
            ],
            timeout: Duration::from_secs(5),
        };
        let out = run(&cmd).expect("run inspect");
        let lines: std::collections::HashMap<&str, &str> = out
            .stdout
            .lines()
            .filter_map(|l| l.split_once('='))
            .collect();

        let open_path = lines.get("OPEN").copied().unwrap_or("");
        assert!(open_path.ends_with("/open"), "unexpected open: {open_path}");
        assert_eq!(lines.get("BROWSER").copied(), Some(open_path));
        assert_eq!(lines.get("OPEN_RC").copied(), Some("1"));
        assert_eq!(lines.get("KEY").copied(), Some(""));
        assert_eq!(lines.get("TOKEN").copied(), Some(""));
        assert_eq!(lines.get("CC").copied(), Some(""));
        assert_eq!(lines.get("CCX").copied(), Some(""));

        let _ = fs::remove_dir_all(&dir);
    }
}
