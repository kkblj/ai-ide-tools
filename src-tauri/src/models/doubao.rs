use serde::{Deserialize, Serialize};

pub const DOUBAO_CHAT_URL: &str =
    "https://www.doubao.com/chat/?channel=pc_lx_db_03&source=pc_lx_db_03";
pub const DOUBAO_ORIGIN: &str = "https://www.doubao.com";
pub const DOUBAO_STATUS_LOGGED_IN: &str = "logged_in";
pub const DOUBAO_STATUS_PENDING: &str = "pending";
pub const DOUBAO_STATUS_EXPIRED: &str = "expired";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoubaoAccount {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cookie_header: Option<String>,
    #[serde(default = "default_login_status")]
    pub login_status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_expires_at: Option<i64>,
    #[serde(default)]
    pub cookie_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    pub created_at: i64,
    pub last_used: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_login_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_switched_at: Option<i64>,
}

fn default_login_status() -> String {
    DOUBAO_STATUS_PENDING.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoubaoAccountSummary {
    pub id: String,
    pub label: String,
    #[serde(default = "default_login_status")]
    pub login_status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    pub created_at: i64,
    pub last_used: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoubaoAccountIndex {
    pub version: String,
    pub accounts: Vec<DoubaoAccountSummary>,
    #[serde(skip)]
    pub(crate) storage_revision: crate::modules::provider_account_index::Revision,
}

impl DoubaoAccountIndex {
    pub fn new() -> Self {
        Self {
            version: "1.0".to_string(),
            accounts: Vec::new(),
            storage_revision: Default::default(),
        }
    }
}

impl Default for DoubaoAccountIndex {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoubaoSessionInfo {
    pub id: String,
    pub account_id: String,
    pub label: String,
    pub webview_label: String,
    pub chat_url: String,
    pub started_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoubaoCookieImportEntry {
    pub cookie: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoubaoBatchImportFailure {
    pub preview: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoubaoBatchImportResult {
    pub imported: Vec<DoubaoAccount>,
    pub failed: Vec<DoubaoBatchImportFailure>,
}

#[derive(Debug, Clone)]
pub struct DoubaoSessionSyncSnapshot {
    pub session_id: Option<String>,
    pub uid: Option<String>,
    pub cookie_header: Option<String>,
    pub cookie_count: usize,
    pub session_expires_at: Option<i64>,
    pub is_logged_in: bool,
}

impl DoubaoAccount {
    pub fn summary(&self) -> DoubaoAccountSummary {
        DoubaoAccountSummary {
            id: self.id.clone(),
            label: self.label.clone(),
            login_status: self.login_status.clone(),
            tags: self.tags.clone(),
            created_at: self.created_at,
            last_used: self.last_used,
        }
    }

    pub fn is_logged_in(&self) -> bool {
        if self.login_status.eq_ignore_ascii_case(DOUBAO_STATUS_EXPIRED) {
            return false;
        }
        self.login_status.eq_ignore_ascii_case(DOUBAO_STATUS_LOGGED_IN)
            || self
                .session_id
                .as_deref()
                .map(str::trim)
                .is_some_and(|s| !s.is_empty())
    }
}
