use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as StdCommand, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use crate::model::Failure;
use crate::store;

const MAX_OUTPUT_BYTES: usize = 1024 * 1024;
const TERM_GRACE: Duration = Duration::from_secs(2);
const END_EARLY_GRACE: Duration = Duration::from_millis(500);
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
static CANCELLED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_term(_: libc::c_int) {
    CANCELLED.store(true, Ordering::Relaxed);
}

pub fn install_term_handler() {
    // SAFETY: handle_term only performs an atomic store, which is async-signal-safe.
    unsafe {
        libc::signal(
            libc::SIGTERM,
            handle_term as *const () as libc::sighandler_t,
        );
    }
}

pub fn is_cancelled() -> bool {
    CANCELLED.load(Ordering::Relaxed)
}

#[derive(Clone)]
pub struct Command {
    pub program: PathBuf,
    pub arguments: Vec<String>,
    pub environment: Vec<(String, String)>,
    pub timeout: Duration,
    pub allows_browser: bool,
    pub is_isolated: bool,
    pub files: Vec<(String, String)>,
    pub stdin: Option<String>,
    pub ends_when: Option<fn(&str) -> bool>,
}

impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let env_keys: Vec<&str> = self.environment.iter().map(|(k, _)| k.as_str()).collect();
        let file_names: Vec<&str> = self.files.iter().map(|(name, _)| name.as_str()).collect();
        f.debug_struct("Command")
            .field("program", &self.program)
            .field("arguments", &self.arguments)
            .field("environment_keys", &env_keys)
            .field("timeout", &self.timeout)
            .field("allows_browser", &self.allows_browser)
            .field("is_isolated", &self.is_isolated)
            .field("files", &file_names)
            .field("has_stdin", &self.stdin.is_some())
            .field("has_ends_when", &self.ends_when.is_some())
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
}

struct SandboxDir(PathBuf);

impl SandboxDir {
    fn new(command: &Command) -> io::Result<Self> {
        let id = SANDBOX_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("quotabar-run-{}-{}", std::process::id(), id));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir)?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        let sandbox = Self(dir);
        if !command.is_isolated {
            let opener = if command.allows_browser {
                browser_script()
            } else {
                // A signed-out CLI must not pop open a browser window by itself.
                "#!/bin/sh\nexit 1\n".to_string()
            };
            write_script(&sandbox.0.join("open"), &opener)?;
            write_script(&sandbox.0.join("xdg-open"), &opener)?;
        }
        for (name, content) in &command.files {
            if name.is_empty() || name.contains('/') || name == "." || name == ".." {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid file"));
            }
            store::write_private(&sandbox.0.join(name), content.as_bytes())?;
        }
        Ok(sandbox)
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

fn write_script(path: &Path, text: &str) -> io::Result<()> {
    fs::write(path, text)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

/// Signing in runs with another HOME, which a browser started from it must not inherit.
fn browser_script() -> String {
    let variables: Vec<String> = ["HOME", "USER", "PATH"]
        .iter()
        .filter_map(|name| Some(format!("{name}={}", shell_quote(&env::var(name).ok()?))))
        .collect();
    format!(
        "#!/bin/sh\nexec /usr/bin/env -i {} open \"$@\"\n",
        variables.join(" ")
    )
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

pub fn run(command: &Command) -> Result<Output, Failure> {
    let (status, output) = run_inner(command)?;
    match status {
        None => Ok(output),
        Some(s) if s.success() => Ok(output),
        Some(_) if is_signed_out(&output.stdout) || is_signed_out(&output.stderr) => {
            Err(Failure::SignedOut)
        }
        Some(_) => Err(Failure::Failed),
    }
}

pub(crate) fn run_raw(command: &Command) -> Result<(ExitStatus, Output), Failure> {
    let (status, output) = run_inner(command)?;
    Ok((status.ok_or(Failure::Failed)?, output))
}

fn run_inner(command: &Command) -> Result<(Option<ExitStatus>, Output), Failure> {
    let sandbox = SandboxDir::new(command).map_err(|_| Failure::Failed)?;
    let mut child = spawn_child(command, sandbox.path())?;
    let close_stdin = write_stdin(&mut child, &command.stdin, command.ends_when.is_some());
    let stdout = Drain::start(child.stdout.take().ok_or(Failure::Failed)?);
    let stderr = Drain::start(child.stderr.take().ok_or(Failure::Failed)?);

    let status = wait_with_timeout(&mut child, command, &stdout, close_stdin)?;
    let drained_by = Instant::now() + DRAIN_GRACE;
    // Anything it left running would keep the pipes open and never be cleaned up.
    signal_group(&child, libc::SIGKILL);
    let output = Output {
        stdout: stdout.finish(drained_by),
        stderr: stderr.finish(drained_by),
    };
    Ok((status, output))
}

fn write_stdin(
    child: &mut Child,
    data: &Option<String>,
    keep_open: bool,
) -> Option<mpsc::Sender<()>> {
    let data = data.clone()?;
    let mut pipe = child.stdin.take()?;
    let (tx, rx) = keep_open.then(mpsc::channel).unzip();
    thread::spawn(move || {
        let _ = pipe.write_all(data.as_bytes());
        let _ = pipe.flush();
        if let Some(rx) = rx {
            let _ = rx.recv();
        }
    });
    tx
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
    if command.is_isolated {
        let mut vars = BTreeMap::new();
        vars.insert("HOME".to_string(), sandbox.as_os_str().to_os_string());
        vars.insert("PATH".to_string(), OsString::from("/usr/bin:/bin"));
        if let Some(tmpdir) = env::var_os("TMPDIR") {
            vars.insert("TMPDIR".to_string(), tmpdir);
        }
        for (k, v) in &command.environment {
            vars.insert(k.clone(), OsString::from(v));
        }
        return vars;
    }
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
    // Put the program's own folder on PATH so npm wrappers find their sibling `node`.
    if let Some(dir) = command
        .program
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
    {
        path_entries.push(dir.to_path_buf());
    }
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
        .stdin(if command.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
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

    fn matches(&self, predicate: fn(&str) -> bool) -> bool {
        let text = self.text.lock().unwrap_or_else(PoisonError::into_inner);
        predicate(&String::from_utf8_lossy(&text))
    }

    fn finish(self, by: Instant) -> String {
        while !self.reader.is_finished() && Instant::now() < by {
            thread::sleep(POLL_INTERVAL);
        }
        let text = self.text.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&text).into_owned()
    }
}

fn wait_with_timeout(
    child: &mut Child,
    command: &Command,
    stdout: &Drain,
    close_stdin: Option<mpsc::Sender<()>>,
) -> Result<Option<ExitStatus>, Failure> {
    let deadline = Instant::now() + command.timeout;
    loop {
        if is_cancelled() {
            drop(close_stdin);
            terminate_group(child);
            return Err(Failure::TimedOut);
        }
        if let Some(check) = command.ends_when
            && stdout.matches(check)
        {
            drop(close_stdin);
            end_after_match(child);
            return Ok(None);
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok(Some(status)),
            Ok(None) if Instant::now() >= deadline => {
                drop(close_stdin);
                terminate_group(child);
                return Err(Failure::TimedOut);
            }
            Ok(None) => thread::sleep(POLL_INTERVAL),
            Err(_) => {
                drop(close_stdin);
                terminate_group(child);
                return Err(Failure::Failed);
            }
        }
    }
}

fn end_after_match(child: &mut Child) {
    let grace_until = Instant::now() + END_EARLY_GRACE;
    while Instant::now() < grace_until {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        thread::sleep(POLL_INTERVAL);
    }
    terminate_group(child);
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
    use super::*;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("quotabar-proc-{name}-{}-{id}", std::process::id()));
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

    /// Uses the system shell directly: macOS checks a new script before its first
    /// run, which can take seconds and would upset the timing.
    fn shell(body: &str, timeout: Duration) -> Command {
        Command {
            program: PathBuf::from("/bin/sh"),
            arguments: vec!["-c".to_string(), body.to_string()],
            environment: vec![],
            timeout,
            allows_browser: false,
            is_isolated: false,
            files: vec![],
            stdin: None,
            ends_when: None,
        }
    }

    #[test]
    fn run_times_out_and_kills_grandchildren() {
        let dir = temp_dir("timeout");
        let pid_file = dir.join("grandchild.pid");
        let body = format!("sleep 60 &\necho $! > '{}'\nwait", pid_file.display());
        let result = run(&shell(&body, Duration::from_secs(2)));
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

    fn assert_ends_promptly(body: &str) {
        let started = Instant::now();
        let result = run(&shell(body, Duration::from_secs(20)));
        let took = started.elapsed();
        assert_eq!(result.expect("run").stdout, "ready\n");
        assert!(took < Duration::from_secs(10), "took {took:?}");
    }

    #[test]
    fn run_does_not_wait_for_a_background_process() {
        assert_ends_promptly("sleep 15 &\necho ready");
    }

    #[test]
    fn run_does_not_wait_for_a_detached_process() {
        assert_ends_promptly(
            "perl -e 'use POSIX; exit if fork; POSIX::setsid(); sleep 15'\necho ready",
        );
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
            timeout: Duration::from_secs(30),
            allows_browser: false,
            is_isolated: false,
            files: vec![],
            stdin: None,
            ends_when: None,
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
