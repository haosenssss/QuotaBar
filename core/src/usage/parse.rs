use std::mem::MaybeUninit;

use serde_json::{Map, Value};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::rows::Row;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedRow {
    pub id: String,
    pub row: Row,
}

#[derive(Default)]
pub struct CodexParser {
    current_model: Option<String>,
    last_total: Option<(u64, u64, u64, u64)>,
}

impl CodexParser {
    pub fn parse_line(&mut self, file_name: &str, line: &[u8]) -> Option<ParsedRow> {
        if !contains_bytes(line, b"\"turn_context\"") && !contains_bytes(line, b"\"token_count\"") {
            return None;
        }
        let val: Value = serde_json::from_slice(line).ok()?;
        let payload = val.get("payload").and_then(Value::as_object);
        let pay_type = payload.and_then(|p| p.get("type")).and_then(Value::as_str);
        let top_type = val.get("type").and_then(Value::as_str);

        if pay_type == Some("turn_context") || top_type == Some("turn_context") {
            if let Some(m) = payload
                .and_then(|p| p.get("model"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                self.current_model = Some(m.to_string());
            }
            return None;
        }
        if pay_type != Some("token_count") {
            return None;
        }

        let info = payload?.get("info")?.as_object()?;
        let total = info.get("total_token_usage").and_then(Value::as_object);
        if let Some(t) = total {
            let sig = codex_total_sig(t);
            if self.last_total == Some(sig) {
                return None;
            }
            self.last_total = Some(sig);
        }

        let last = info.get("last_token_usage")?.as_object()?;
        // The input already contains the cached part.
        let tokens =
            u64_field(last, "input_tokens").saturating_add(u64_field(last, "output_tokens"));
        let ts = val.get("timestamp")?;
        let cum = total.map(codex_cumulative).unwrap_or(0);
        let id = format!("codex:{file_name}:{}:{cum}", value_as_id(ts));
        let model = self.current_model.as_deref().unwrap_or("unknown");
        make_row(id, ts, model, tokens)
    }
}

pub fn parse_claude_line(line: &[u8]) -> Option<ParsedRow> {
    if !contains_bytes(line, b"\"assistant\"") || !contains_bytes(line, b"\"usage\"") {
        return None;
    }
    let val: Value = serde_json::from_slice(line).ok()?;
    if val.get("type").and_then(Value::as_str) != Some("assistant") {
        return None;
    }
    let msg = val.get("message")?.as_object()?;
    let usage = msg.get("usage")?.as_object()?;
    let model = msg
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    if model == "<synthetic>" {
        return None;
    }

    let tokens = u64_field(usage, "input_tokens")
        .saturating_add(u64_field(usage, "cache_creation_input_tokens"))
        .saturating_add(u64_field(usage, "cache_read_input_tokens"))
        .saturating_add(u64_field(usage, "output_tokens"));
    let msg_id = msg.get("id").and_then(Value::as_str).unwrap_or("");
    let req_id = val.get("requestId").and_then(Value::as_str).unwrap_or("");
    if msg_id.is_empty() && req_id.is_empty() {
        return None;
    }
    let ts = val.get("timestamp")?;
    make_row(format!("claude:{msg_id}:{req_id}"), ts, model, tokens)
}

pub fn parse_agy_line(session_dir: &str, line: &[u8]) -> Option<ParsedRow> {
    if !contains_bytes(line, b"\"input_tokens\"") {
        return None;
    }
    let val: Value = serde_json::from_slice(line).ok()?;
    let input = val.get("input_tokens")?.as_u64()?;
    let optional = |key| val.get(key).and_then(Value::as_u64).unwrap_or(0);
    let tokens = input
        .saturating_add(optional("cache_read_tokens"))
        .saturating_add(optional("output_tokens"));
    let step = value_as_id(val.get("step_index")?);
    let ts = val.get("timestamp").or_else(|| val.get("created_at"))?;
    let model = val
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    make_row(format!("agy:{session_dir}:{step}"), ts, model, tokens)
}

pub fn parse_gemini_jsonl_line(file_name: &str, line: &[u8]) -> Option<ParsedRow> {
    if !contains_bytes(line, b"\"tokens\"") {
        return None;
    }
    let val: Value = serde_json::from_slice(line).ok()?;
    parse_gemini_message(file_name, &val, None)
}

pub fn parse_gemini_json_file(file_name: &str, bytes: &[u8]) -> Vec<ParsedRow> {
    let Ok(val) = serde_json::from_slice::<Value>(bytes) else {
        return Vec::new();
    };
    let fallback_ts = val.get("lastUpdated").or_else(|| val.get("startTime"));
    let Some(messages) = val.get("messages").and_then(Value::as_array) else {
        return Vec::new();
    };
    messages
        .iter()
        .filter_map(|msg| parse_gemini_message(file_name, msg, fallback_ts))
        .collect()
}

pub fn parse_opencode_json(bytes: &[u8]) -> Option<ParsedRow> {
    let val: Value = serde_json::from_slice(bytes).ok()?;
    if val.get("role").and_then(Value::as_str) != Some("assistant") {
        return None;
    }
    let tokens_obj = val.get("tokens")?.as_object()?;
    let cache = tokens_obj
        .get("cache")
        .and_then(Value::as_object)
        .map(|c| u64_field(c, "read").saturating_add(u64_field(c, "write")))
        .unwrap_or(0);
    let tokens = u64_field(tokens_obj, "input")
        .saturating_add(u64_field(tokens_obj, "output"))
        .saturating_add(u64_field(tokens_obj, "reasoning"))
        .saturating_add(cache);
    let msg_id = value_as_id(val.get("id")?);
    let ts = val
        .pointer("/time/created")
        .or_else(|| val.pointer("/time/completed"))
        .or_else(|| val.get("timestamp"))?;
    let model = val
        .get("modelID")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    make_row(format!("opencode:{msg_id}"), ts, model, tokens)
}

pub fn parse_pi_line(file_name: &str, line: &[u8]) -> Option<ParsedRow> {
    if !contains_bytes(line, b"\"assistant\"") || !contains_bytes(line, b"\"usage\"") {
        return None;
    }
    let val: Value = serde_json::from_slice(line).ok()?;
    let msg = val.get("message")?.as_object()?;
    if msg.get("role").and_then(Value::as_str) != Some("assistant") {
        return None;
    }
    let usage = msg.get("usage")?.as_object()?;
    let tokens = u64_field(usage, "input")
        .saturating_add(u64_field(usage, "output"))
        .saturating_add(u64_field(usage, "cacheRead"))
        .saturating_add(u64_field(usage, "cacheWrite"));
    let line_id = value_as_id(val.get("id")?);
    let ts = val.get("timestamp").or_else(|| msg.get("timestamp"))?;
    let model = msg
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    make_row(format!("pi:{file_name}:{line_id}"), ts, model, tokens)
}

pub fn unix_to_local_day(unix_secs: i64) -> Option<String> {
    let t = unix_secs as libc::time_t;
    let mut tm = MaybeUninit::<libc::tm>::zeroed();
    // SAFETY: localtime_r writes into our stack-allocated tm without using shared static state.
    let ptr = unsafe { libc::localtime_r(&t, tm.as_mut_ptr()) };
    if ptr.is_null() {
        return None;
    }
    let tm = unsafe { tm.assume_init() };
    Some(format!(
        "{:04}-{:02}-{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday
    ))
}

fn parse_gemini_message(
    file_name: &str,
    msg: &Value,
    fallback_ts: Option<&Value>,
) -> Option<ParsedRow> {
    let tokens_obj = msg.get("tokens")?.as_object()?;
    // The input already contains the cached part.
    let tokens = u64_field(tokens_obj, "input")
        .saturating_add(u64_field(tokens_obj, "output"))
        .saturating_add(u64_field(tokens_obj, "thoughts"));
    let msg_id = value_as_id(msg.get("id")?);
    let ts = msg.get("timestamp").or(fallback_ts)?;
    let model = msg
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    make_row(format!("gemini:{file_name}:{msg_id}"), ts, model, tokens)
}

fn make_row(id: String, ts: &Value, model: &str, tokens: u64) -> Option<ParsedRow> {
    if tokens == 0 {
        return None;
    }
    let day = unix_to_local_day(parse_timestamp(ts)?)?;
    Some(ParsedRow {
        id,
        row: Row {
            day,
            model: sanitize_model(model),
            tokens,
        },
    })
}

fn parse_timestamp(val: &Value) -> Option<i64> {
    if let Some(s) = val.as_str() {
        return OffsetDateTime::parse(s, &Rfc3339)
            .ok()
            .map(OffsetDateTime::unix_timestamp);
    }
    let n = val
        .as_i64()
        .or_else(|| val.as_u64().and_then(|u| i64::try_from(u).ok()))?;
    // Values >= 1e11 are Unix milliseconds (after 1973 in ms, year 5138 in seconds).
    if n >= 100_000_000_000 {
        Some(n / 1000)
    } else {
        Some(n)
    }
}

fn codex_total_sig(total: &Map<String, Value>) -> (u64, u64, u64, u64) {
    (
        u64_field(total, "input_tokens"),
        u64_field(total, "cached_input_tokens"),
        u64_field(total, "output_tokens"),
        u64_field(total, "total_tokens"),
    )
}

fn codex_cumulative(total: &Map<String, Value>) -> u64 {
    let tt = u64_field(total, "total_tokens");
    if tt > 0 {
        tt
    } else {
        u64_field(total, "input_tokens").saturating_add(u64_field(total, "output_tokens"))
    }
}

fn u64_field(obj: &Map<String, Value>, key: &str) -> u64 {
    obj.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn value_as_id(val: &Value) -> String {
    match val {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn sanitize_model(model: &str) -> String {
    let cleaned: String = model
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '\t' | '\r' | '\n') {
                ' '
            } else {
                c
            }
        })
        .collect();
    if cleaned.is_empty() {
        "unknown".to_string()
    } else {
        cleaned
    }
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}
