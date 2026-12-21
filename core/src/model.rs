use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    Claude,
    Gemini,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    FiveHour,
    Weekly,
    Monthly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Failure {
    NotInstalled,
    SignedOut,
    TimedOut,
    Failed,
    Unreadable,
    NotUpdated,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub group: Option<String>,
    pub kind: Kind,
    pub used_percent: f64,
    pub resets_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    pub id: String,
    pub source: Source,
    pub label: Option<String>,
    pub read_at: i64,
    pub changed_at: i64,
    pub is_current: bool,
    #[serde(default)]
    pub is_managed: bool,
    /// Why the last query of this account failed, while others may have worked.
    #[serde(default)]
    pub last_error: Option<Failure>,
    pub windows: Vec<Window>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceStatus {
    pub source: Source,
    pub is_installed: bool,
    pub failures: u32,
    pub last_attempt_at: Option<i64>,
    pub last_success_at: Option<i64>,
    pub last_error: Option<Failure>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub schema: u32,
    pub accounts: Vec<Reading>,
    pub sources: Vec<SourceStatus>,
}

impl Snapshot {
    pub fn empty() -> Self {
        Self {
            schema: SCHEMA_VERSION,
            accounts: Vec::new(),
            sources: Vec::new(),
        }
    }
}
