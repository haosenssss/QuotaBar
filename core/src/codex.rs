use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value};

use crate::clock;
use crate::locate;
use crate::model::{Failure, Kind, Reading, Source, Window};
use crate::process::{self, Command};

pub const VERSION_TIMEOUT: Duration = Duration::from_secs(20);
pub const QUERY_TIMEOUT: Duration = Duration::from_secs(30);
pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);

const APP_PATH: &str = "/Applications/Codex.app/Contents/Resources/codex";
const FIVE_HOUR_MINS: i64 = 300;
const WEEKLY_MINS: i64 = 10_080;
const MIN_MONTH_MINS: i64 = 28 * 1_440;
const MAX_MONTH_MINS: i64 = 31 * 1_440;

const APP_SERVER_INPUT: &str = concat!(
    r#"{"method":"initialize","id":0,"params":{"clientInfo":{"name":"quotabar","title":"QuotaBar","version":"0.1.0"}}}"#,
    "\n",
    r#"{"method":"initialized","params":{}}"#,
    "\n",
    r#"{"method":"account/read","id":1,"params":{"refreshToken":false}}"#,
    "\n",
    r#"{"method":"account/rateLimits/read","id":2}"#,
    "\n"
);

pub fn find_program() -> Option<PathBuf> {
    let extra = [PathBuf::from(APP_PATH)];
    locate::candidates("codex", "QUOTABAR_CODEX", &extra)
        .into_iter()
        .find(|path| check_version(path))
}

fn check_version(program: &Path) -> bool {
    let cmd = Command {
        program: program.to_path_buf(),
        arguments: vec!["--version".to_string()],
        environment: Vec::new(),
        timeout: VERSION_TIMEOUT,
        allows_browser: false,
        is_isolated: false,
        files: Vec::new(),
        stdin: None,
        ends_when: None,
    };
    process::run(&cmd).is_ok()
}

pub fn login_command(program: &Path, codex_home: &Path) -> Command {
    Command {
        program: program.to_path_buf(),
        arguments: vec!["login".to_string()],
        environment: vec![(
            "CODEX_HOME".to_string(),
            codex_home.to_string_lossy().into_owned(),
        )],
        timeout: LOGIN_TIMEOUT,
        allows_browser: true,
        is_isolated: false,
        files: Vec::new(),
        stdin: None,
        ends_when: None,
    }
}

pub fn account_id(email: &str) -> String {
    format!("codex:{}", email.to_lowercase())
}

pub fn query(program: &Path, codex_home: Option<&Path>) -> Result<Reading, Failure> {
    query_with_timeout(program, codex_home, QUERY_TIMEOUT)
}

pub fn query_with_timeout(
    program: &Path,
    codex_home: Option<&Path>,
    timeout: Duration,
) -> Result<Reading, Failure> {
    let (_, _, reading) = query_inner(program, codex_home, timeout)?;
    reading
}

pub(crate) fn query_for_add(
    program: &Path,
    codex_home: &Path,
) -> Result<(String, String, Result<Reading, Failure>), Failure> {
    query_inner(program, Some(codex_home), QUERY_TIMEOUT)
}

pub(crate) fn default_account_id(program: &Path) -> Option<String> {
    query_inner(program, None, QUERY_TIMEOUT)
        .ok()
        .map(|(id, _, _)| id)
}

fn query_inner(
    program: &Path,
    codex_home: Option<&Path>,
    timeout: Duration,
) -> Result<(String, String, Result<Reading, Failure>), Failure> {
    let output = process::run(&app_server_command(program, codex_home, timeout))?;
    let (acc_resp, limits_resp) = extract_responses(&output.stdout);
    let email = parse_account_response(acc_resp.as_ref())?;
    let id = account_id(&email);
    let now = clock::now_unix();
    let reading = parse_limits_response(limits_resp.as_ref()).map(|windows| Reading {
        id: id.clone(),
        source: Source::Codex,
        label: Some(email.clone()),
        read_at: now,
        changed_at: now,
        is_current: codex_home.is_none(),
        is_managed: codex_home.is_some(),
        last_error: None,
        balance: None,
        region: None,
        windows,
    });
    Ok((id, email, reading))
}

fn app_server_command(program: &Path, codex_home: Option<&Path>, timeout: Duration) -> Command {
    let mut environment = Vec::new();
    if let Some(dir) = codex_home {
        environment.push(("CODEX_HOME".to_string(), dir.to_string_lossy().into_owned()));
    }
    Command {
        program: program.to_path_buf(),
        arguments: vec!["app-server".to_string()],
        environment,
        timeout,
        allows_browser: false,
        is_isolated: false,
        files: Vec::new(),
        stdin: Some(APP_SERVER_INPUT.to_string()),
        ends_when: Some(has_both_responses),
    }
}

fn has_both_responses(stdout: &str) -> bool {
    let (r1, r2) = extract_responses(stdout);
    r1.is_some() && r2.is_some()
}

fn extract_responses(stdout: &str) -> (Option<Value>, Option<Value>) {
    let mut resp_1 = None;
    let mut resp_2 = None;
    for line in stdout.lines() {
        let Ok(val) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(obj) = val.as_object() else {
            continue;
        };
        if !obj.contains_key("result") && !obj.contains_key("error") {
            continue;
        }
        match obj.get("id").and_then(Value::as_i64) {
            Some(1) => resp_1 = Some(val),
            Some(2) => resp_2 = Some(val),
            _ => {}
        }
    }
    (resp_1, resp_2)
}

fn parse_account_response(resp: Option<&Value>) -> Result<String, Failure> {
    let resp = resp.ok_or(Failure::Failed)?;
    if let Some(err) = resp.get("error") {
        return Err(error_failure(err));
    }
    let result = resp
        .get("result")
        .and_then(Value::as_object)
        .ok_or(Failure::Failed)?;
    let Some(account) = result.get("account").filter(|v| !v.is_null()) else {
        return Err(Failure::SignedOut);
    };
    let obj = account.as_object().ok_or(Failure::Failed)?;
    if obj.get("type").and_then(Value::as_str) != Some("chatgpt") {
        return Err(Failure::Failed);
    }
    obj.get("email")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .ok_or(Failure::Failed)
}

fn parse_limits_response(resp: Option<&Value>) -> Result<Vec<Window>, Failure> {
    let resp = resp.ok_or(Failure::Failed)?;
    if let Some(err) = resp.get("error") {
        return Err(error_failure(err));
    }
    let result = resp
        .get("result")
        .and_then(Value::as_object)
        .ok_or(Failure::Unreadable)?;
    let snapshot = result
        .get("rateLimitsByLimitId")
        .and_then(Value::as_object)
        .and_then(|map| map.get("codex"))
        .and_then(Value::as_object)
        .or_else(|| result.get("rateLimits").and_then(Value::as_object))
        .ok_or(Failure::Unreadable)?;

    let windows: Vec<Window> = ["primary", "secondary"]
        .iter()
        .filter_map(|key| snapshot.get(*key)?.as_object())
        .filter_map(parse_window)
        .collect();
    if windows.is_empty() {
        return Err(Failure::Unreadable);
    }
    Ok(windows)
}

fn parse_window(obj: &Map<String, Value>) -> Option<Window> {
    let mins = obj.get("windowDurationMins")?.as_i64()?;
    let kind = match mins {
        FIVE_HOUR_MINS => Kind::FiveHour,
        WEEKLY_MINS => Kind::Weekly,
        m if (MIN_MONTH_MINS..=MAX_MONTH_MINS).contains(&m) => Kind::Monthly,
        _ => return None,
    };
    let used = obj.get("usedPercent")?.as_f64()?;
    if !used.is_finite() {
        return None;
    }
    let resets_at = obj.get("resetsAt").and_then(Value::as_i64);
    Some(Window {
        group: None,
        kind,
        used_percent: used.clamp(0.0, 100.0),
        resets_at,
    })
}

fn error_failure(err: &Value) -> Failure {
    let msg = err.get("message").and_then(Value::as_str).unwrap_or("");
    if process::is_signed_out(msg) {
        Failure::SignedOut
    } else {
        Failure::Failed
    }
}
