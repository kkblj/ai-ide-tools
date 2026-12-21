//! Multi-platform Pelican ("账号测智") inference adapters and model discovery.
//!
//! Keeps platform-specific credential resolution, token refresh, and streaming
//! SSE parsers isolated from the core batch scheduler in `codex_pelican.rs`.
//! Credentials and API keys are never persisted into batch snapshots or SQLite.

use futures_util::StreamExt;
use reqwest::header::{ACCEPT_ENCODING, HeaderMap, HeaderName, HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE, USER_AGENT};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::timeout;

use crate::models::claude::ClaudeAuthMode;
use crate::models::zcode::ZcodeAuthMode;
use crate::modules::codex_local_access::{PelicanChatOutput, PELICAN_DELIVERY_INSTRUCTIONS};
use crate::modules::workbuddy_model_probe::{
    self, ProbeAccount, CODEBUDDY_CHAT_ENDPOINT, CODEBUDDY_CN_CHAT_ENDPOINT,
    CODEBUDDY_CN_WEB_ENDPOINT, CODEBUDDY_WEB_ENDPOINT, WORKBUDDY_AI_CHAT_ENDPOINT,
    WORKBUDDY_AI_WEB_ENDPOINT, WORKBUDDY_CHAT_ENDPOINT, WORKBUDDY_USER_AGENT,
    WORKBUDDY_WEB_ENDPOINT,
};

const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
const IDLE_TIMEOUT: Duration = Duration::from_secs(120);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const ACP_TIMEOUT_SECS: u64 = 15 * 60;
const ANTIGRAVITY_STREAM_PATH: &str = "/v1internal:streamGenerateContent?alt=sse";
const ANTIGRAVITY_SYSTEM_PROMPT: &str = "You are Antigravity, a powerful agentic AI coding assistant designed by the Google Deepmind team working on Advanced Agentic Coding.";
const DEFAULT_COPILOT_API_BASE: &str = "https://api.individual.githubcopilot.com";
const DEFAULT_ANTHROPIC_API_BASE: &str = "https://api.anthropic.com";
const DEFAULT_XAI_API_BASE: &str = "https://api.x.ai/v1";
const GROK_CLI_CHAT_PROXY_BASE: &str = "https://cli-chat-proxy.grok.com/v1";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomEndpointConfig {
    #[serde(default)]
    pub label: String,
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    pub wire_api: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_scheme: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomEndpointSnapshot {
    pub label: String,
    pub base_url: String,
    pub wire_api: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_scheme: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PelicanModelOption {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<bool>,
}

pub fn normalize_platform(raw: Option<&str>) -> Result<String, String> {
    let trimmed = raw.map(str::trim).unwrap_or("");
    if trimmed.is_empty() {
        return Ok("codex".to_string());
    }
    let normalized = trimmed.to_ascii_lowercase().replace('-', "_");
    match normalized.as_str() {
        "codex"
        | "antigravity"
        | "claude"
        | "grok"
        | "zcode"
        | "workbuddy"
        | "codebuddy_cn"
        | "codebuddy"
        | "workbuddy_ai"
        | "github_copilot"
        | "t3code"
        | "cursor"
        | "windsurf"
        | "kiro"
        | "qoder"
        | "trae"
        | "trae_solo"
        | "trae_cn"
        | "trae_solo_cn"
        | "zed"
        | "minimaxcode"
        | "gemini"
        | "opencode"
        | "openclaw"
        | "hermes"
        | "kimi"
        | "pi"
        | "omp"
        | "deepseek" => Ok(normalized),
        _ => Err("pelican.error.invalidPlatform".into()),
    }
}

pub fn supports_direct_accounts(platform: &str) -> bool {
    matches!(
        platform,
        "codex"
            | "antigravity"
            | "claude"
            | "grok"
            | "zcode"
            | "workbuddy"
            | "codebuddy_cn"
            | "codebuddy"
            | "workbuddy_ai"
            | "github_copilot"
            | "t3code"
            | "deepseek"
            | "kiro"
            | "zed"
            | "minimaxcode"
            | "gemini"
            | "opencode"
            | "openclaw"
            | "hermes"
            | "kimi"
            | "pi"
            | "omp"
    )
}

pub fn validate_custom_endpoint(
    config: &CustomEndpointConfig,
) -> Result<CustomEndpointSnapshot, String> {
    let raw_url = config.base_url.trim();
    if raw_url.is_empty() || raw_url.len() > 2048 {
        return Err("pelican.error.invalidEndpoint".into());
    }
    let url = reqwest::Url::parse(raw_url).map_err(|_| "pelican.error.invalidEndpoint")?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("pelican.error.invalidEndpoint".into());
    }
    let wire_api = match config.wire_api.trim().to_ascii_lowercase().as_str() {
        "chat_completions" | "chat" | "openai" => "chat_completions",
        "responses" => "responses",
        "anthropic" | "claude" => "anthropic",
        _ => return Err("pelican.error.invalidEndpoint".into()),
    };
    let auth_scheme = config
        .auth_scheme
        .as_deref()
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty())
        .map(|value| match value.as_str() {
            "x-api-key" | "x_api_key" => Ok("x-api-key".to_string()),
            "bearer" => Ok("bearer".to_string()),
            _ => Err("pelican.error.invalidEndpoint".to_string()),
        })
        .transpose()?;
    let base_url = raw_url.trim_end_matches('/').to_string();
    let label = if config.label.trim().is_empty() {
        url.host_str().unwrap_or("Custom").to_string()
    } else {
        config.label.trim().chars().take(80).collect()
    };
    Ok(CustomEndpointSnapshot {
        label,
        base_url,
        wire_api: wire_api.to_string(),
        auth_scheme,
    })
}

pub fn parse_t3code_composite_id(account_id: &str) -> Option<(&str, &str)> {
    let rest = account_id.strip_prefix("t3code__")?;
    let (driver, real_id) = rest.split_once("__")?;
    if real_id.trim().is_empty() {
        return None;
    }
    match driver {
        "codex" => Some(("codex", real_id)),
        "antigravity" => Some(("antigravity", real_id)),
        "claude" | "claudeAgent" => Some(("claude", real_id)),
        "grok" => Some(("grok", real_id)),
        "workbuddy" => Some(("workbuddy", real_id)),
        "workbuddy_ai" => Some(("workbuddy_ai", real_id)),
        "codebuddy" => Some(("codebuddy", real_id)),
        "codebuddy_cn" => Some(("codebuddy_cn", real_id)),
        _ => None,
    }
}

/// Resolve display identity for any platform's account without exposing credentials.
pub fn resolve_account_label(platform: &str, account_id: &str) -> Result<String, String> {
    match platform {
        "antigravity" => {
            let account = crate::modules::load_account(account_id)
                .map_err(|_| "pelican.error.accountUnavailable".to_string())?;
            Ok(non_empty_or(&account.email, account_id))
        }
        "claude" => {
            let account = crate::modules::claude_account::load_account(account_id)
                .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
            if account.auth_mode == ClaudeAuthMode::DesktopOAuth {
                return Err("PELICAN_CLAUDE_DESKTOP_OAUTH_UNSUPPORTED".into());
            }
            Ok(non_empty_or(&account.email, account_id))
        }
        "grok" => {
            let account = crate::modules::grok_account::load_account(account_id)
                .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
            Ok(non_empty_or(&account.email, account_id))
        }
        "zcode" => {
            let account = crate::modules::zcode_account::load_account(account_id)
                .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
            let label = account
                .display_name
                .as_deref()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or(&account.email);
            Ok(non_empty_or(label, account_id))
        }
        "workbuddy" => {
            let account = crate::modules::workbuddy_account::load_account(account_id)
                .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
            Ok(non_empty_or(
                account.nickname.as_deref().unwrap_or(&account.email),
                account_id,
            ))
        }
        "codebuddy_cn" => {
            let account = crate::modules::codebuddy_cn_account::load_account(account_id)
                .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
            Ok(non_empty_or(
                account.nickname.as_deref().unwrap_or(&account.email),
                account_id,
            ))
        }
        "codebuddy" => {
            let account = crate::modules::codebuddy_account::load_account(account_id)
                .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
            Ok(non_empty_or(
                account.nickname.as_deref().unwrap_or(&account.email),
                account_id,
            ))
        }
        "workbuddy_ai" => {
            let account = crate::modules::workbuddy_ai_account::load(account_id)
                .map_err(|_| "pelican.error.accountUnavailable".to_string())?;
            Ok(non_empty_or(
                account.nickname.as_deref().unwrap_or(&account.email),
                account_id,
            ))
        }
        "github_copilot" => {
            let account = crate::modules::github_copilot_account::load_account(account_id)
                .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
            let label = account
                .github_email
                .as_deref()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or(&account.github_login);
            Ok(non_empty_or(label, account_id))
        }
        "gemini" | "opencode" | "openclaw" | "hermes" | "kimi" | "pi" | "omp" => {
            let (record, _) = crate::modules::cli_accounts::prepare_launch(platform, account_id)
                .map_err(|_| "pelican.error.accountUnavailable".to_string())?;
            Ok(non_empty_or(&record.name, account_id))
        }
        "zed" => {
            let stored = crate::modules::zed_account::load_stored_account(account_id)
                .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
            let account = &stored.public_account;
            let label = account
                .display_name
                .as_deref()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or(&account.github_login);
            Ok(non_empty_or(label, account_id))
        }
        "minimaxcode" => {
            let account = crate::modules::minimax_code_account::load_account(account_id)
                .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
            let label = account
                .nickname
                .as_deref()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or(&account.email);
            Ok(non_empty_or(label, account_id))
        }
        "kiro" => {
            let account = crate::modules::kiro_account::load_account(account_id)
                .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
            Ok(non_empty_or(&account.email, account_id))
        }
        "deepseek" => {
            let account = crate::modules::deepseek_account::load_account(account_id)
                .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
            let label = account
                .nickname
                .as_deref()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or(&account.email);
            Ok(non_empty_or(label, account_id))
        }
        "t3code" => {
            let (driver, real_id) = parse_t3code_composite_id(account_id)
                .ok_or_else(|| "pelican.error.invalidAccount".to_string())?;
            let inner_label = if driver == "codex" {
                crate::modules::codex_account::load_account(real_id)
                    .map(|a| non_empty_or(&a.email, real_id))
                    .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?
            } else {
                resolve_account_label(driver, real_id)?
            };
            let prefix = match driver {
                "codex" => "Codex",
                "antigravity" => "Antigravity",
                "claude" => "Claude",
                "grok" => "Grok",
                "workbuddy" => "WorkBuddy",
                "workbuddy_ai" => "WorkBuddy AI",
                "codebuddy" => "CodeBuddy",
                "codebuddy_cn" => "CodeBuddy CN",
                _ => driver,
            };
            Ok(format!("[{prefix}] {inner_label}"))
        }
        _ => Err("PELICAN_PLATFORM_DIRECT_UNSUPPORTED".into()),
    }
}

fn non_empty_or(value: &str, fallback: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

async fn with_cancel<T>(
    mut cancel: watch::Receiver<bool>,
    total_timeout: Duration,
    operation: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    if *cancel.borrow() {
        return Err("PELICAN_CANCELLED".into());
    }
    tokio::select! {
        biased;
        _ = cancel.changed() => Err("PELICAN_CANCELLED".into()),
        result = timeout(total_timeout, operation) => {
            result.map_err(|_| "PELICAN_TIMEOUT: stage=total operation deadline".to_string())?
        }
    }
}

fn redact_secrets(mut text: String, secrets: &[&str]) -> String {
    for secret in secrets {
        let trimmed = secret.trim();
        if trimmed.len() >= 4 {
            text = text.replace(trimmed, "[redacted]");
        }
    }
    text
}

fn truncate_text(text: &str, max_chars: usize) -> String {
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        out.push('…');
    }
    out
}

fn build_http_client() -> Result<reqwest::Client, String> {
    // Pelican replies are long streaming generations (reasoning + HTML/SVG), so a
    // 180s whole-request timeout aborted them. Bound by connect timeout here and let
    // IDLE_TIMEOUT / TOTAL_TIMEOUT (with_cancel) govern the stream instead.
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .timeout(TOTAL_TIMEOUT)
        .build()
        .map_err(|e| format!("创建测智 HTTP 客户端失败: {e}"))
}

trait PipeExt: Sized {
    fn pipe<R>(self, f: impl FnOnce(Self) -> R) -> R {
        f(self)
    }
}
impl<T> PipeExt for T {}

fn extract_error_message(body: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(body) {
        for ptr in [
            "/error/message",
            "/message",
            "/msg",
            "/detail",
            "/error_description",
        ] {
            if let Some(msg) = value.pointer(ptr).and_then(Value::as_str) {
                let trimmed = msg.trim();
                if !trimmed.is_empty() {
                    return truncate_text(trimmed, 1000);
                }
            }
        }
        if let Some(err) = value.get("error").and_then(Value::as_str) {
            if !err.trim().is_empty() {
                return truncate_text(err.trim(), 1000);
            }
        }
    }
    truncate_text(body.trim(), 1000)
}

fn join_endpoint(base: &str, suffix: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    if base.ends_with(suffix) {
        return base.to_string();
    }
    if suffix.starts_with("/v1/") && base.ends_with("/v1") {
        return format!("{}{}", base, &suffix[3..]);
    }
    format!("{base}{suffix}")
}

/// Dispatch a non-Codex platform account benchmark run.
pub async fn run_platform_pelican_chat(
    platform: &str,
    account_id: &str,
    model: &str,
    effort: &str,
    prompt: &str,
    cancel: watch::Receiver<bool>,
    on_delta: impl Fn(String) + Send + Sync + 'static,
) -> Result<PelicanChatOutput, String> {
    match platform {
        "antigravity" => {
            with_cancel(
                cancel,
                TOTAL_TIMEOUT,
                run_antigravity_chat(account_id, model, prompt, on_delta),
            )
            .await
        }
        "claude" => {
            with_cancel(
                cancel,
                TOTAL_TIMEOUT,
                run_claude_chat(account_id, model, prompt, on_delta),
            )
            .await
        }
        "grok" => {
            with_cancel(
                cancel,
                TOTAL_TIMEOUT,
                run_grok_chat(account_id, model, effort, prompt, on_delta),
            )
            .await
        }
        "gemini" | "opencode" | "openclaw" | "hermes" | "kimi" | "pi" | "omp" => {
            with_cancel(
                cancel,
                TOTAL_TIMEOUT,
                run_cli_chat(platform, account_id, model, prompt, on_delta),
            )
            .await
        }
        "zed" => {
            with_cancel(
                cancel,
                TOTAL_TIMEOUT,
                run_zed_chat(account_id, model, prompt, on_delta),
            )
            .await
        }
        "minimaxcode" => {
            with_cancel(
                cancel,
                TOTAL_TIMEOUT,
                run_minimax_code_chat(account_id, model, prompt, on_delta),
            )
            .await
        }
        "kiro" => {
            with_cancel(
                cancel,
                TOTAL_TIMEOUT,
                run_kiro_chat(account_id, model, prompt, on_delta),
            )
            .await
        }
        "zcode" => {
            with_cancel(
                cancel,
                TOTAL_TIMEOUT,
                run_zcode_chat(account_id, model, prompt, on_delta),
            )
            .await
        }
        "workbuddy" => {
            run_acp_platform_chat("workbuddy", account_id, model, prompt, cancel, on_delta).await
        }
        "codebuddy_cn" => {
            run_acp_platform_chat("codebuddy_cn", account_id, model, prompt, cancel, on_delta).await
        }
        "codebuddy" => {
            run_acp_platform_chat("codebuddy", account_id, model, prompt, cancel, on_delta).await
        }
        "workbuddy_ai" => {
            run_acp_platform_chat("workbuddy_ai", account_id, model, prompt, cancel, on_delta).await
        }
        "github_copilot" => {
            with_cancel(
                cancel,
                TOTAL_TIMEOUT,
                run_github_copilot_chat(account_id, model, prompt, on_delta),
            )
            .await
        }
        "deepseek" => {
            with_cancel(
                cancel,
                TOTAL_TIMEOUT,
                run_deepseek_chat(account_id, model, prompt, on_delta),
            )
            .await
        }
        "t3code" => {
            let (driver, real_id) = parse_t3code_composite_id(account_id)
                .ok_or_else(|| "pelican.error.invalidAccount".to_string())?;
            if driver == "codex" {
                crate::modules::codex_local_access::run_pelican_chat(
                    real_id, model, effort, prompt, cancel, on_delta,
                )
                .await
            } else {
                Box::pin(run_platform_pelican_chat(
                    driver, real_id, model, effort, prompt, cancel, on_delta,
                ))
                .await
            }
        }
        _ => Err("PELICAN_PLATFORM_DIRECT_UNSUPPORTED".into()),
    }
}

/// Dispatch a user-supplied custom OpenAI / Anthropic compatible endpoint run.
pub async fn run_custom_endpoint_pelican_chat(
    endpoint: &CustomEndpointSnapshot,
    api_key: &str,
    model: &str,
    effort: &str,
    prompt: &str,
    cancel: watch::Receiver<bool>,
    on_delta: impl Fn(String) + Send + Sync + 'static,
) -> Result<PelicanChatOutput, String> {
    let secret = api_key.trim().to_string();
    let result = with_cancel(cancel, TOTAL_TIMEOUT, async {
        let client = build_http_client()?;
        let mut headers = HeaderMap::new();
        if !secret.is_empty() {
            let use_x_api_key = endpoint.auth_scheme.as_deref() == Some("x-api-key")
                || (endpoint.auth_scheme.is_none() && endpoint.wire_api == "anthropic");
            if use_x_api_key {
                let mut value =
                    HeaderValue::from_str(&secret).map_err(|_| "pelican.error.invalidEndpoint")?;
                value.set_sensitive(true);
                headers.insert("x-api-key", value);
            } else {
                let mut value = HeaderValue::from_str(&format!("Bearer {secret}"))
                    .map_err(|_| "pelican.error.invalidEndpoint")?;
                value.set_sensitive(true);
                headers.insert(AUTHORIZATION, value);
            }
        }
        match endpoint.wire_api.as_str() {
            "anthropic" => {
                stream_anthropic_messages(
                    &client,
                    &endpoint.base_url,
                    headers,
                    model,
                    prompt,
                    &[secret.as_str()],
                    &on_delta,
                )
                .await
            }
            "responses" => {
                stream_openai_responses(
                    &client,
                    &endpoint.base_url,
                    headers,
                    model,
                    effort,
                    prompt,
                    &[secret.as_str()],
                    &on_delta,
                )
                .await
            }
            _ => {
                stream_openai_chat_completions(
                    &client,
                    &endpoint.base_url,
                    headers,
                    model,
                    prompt,
                    true,
                    &[secret.as_str()],
                    &on_delta,
                )
                .await
            }
        }
    })
    .await;
    result.map_err(|err| redact_secrets(err, &[secret.as_str()]))
}

// ---------------------------------------------------------------------------
// 1. Antigravity Cloud Code SSE streaming adapter
// ---------------------------------------------------------------------------

async fn run_deepseek_chat(
    account_id: &str,
    model: &str,
    prompt: &str,
    on_delta: impl Fn(String) + Send + Sync + 'static,
) -> Result<PelicanChatOutput, String> {
    let account = crate::modules::deepseek_account::load_account(account_id)
        .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
    if !account.is_api_key() {
        return Err(
            "DeepSeek OAuth 账号仅用于 DeepSeek Harness 路由，测智请选用 DeepSeek API Key (sk-...) 账号或使用自定义端点"
                .to_string(),
        );
    }
    let api_key = account.access_token.trim().to_string();
    if api_key.is_empty() {
        return Err("pelican.error.accountUnavailable".to_string());
    }
    let base = crate::modules::deepseek_oauth::normalize_api_base_url(
        account.api_base_url.as_deref(),
    );
    let url = format!("{base}/v1");
    let client = reqwest::Client::builder()
        .timeout(TOTAL_TIMEOUT)
        .build()
        .map_err(|e| format!("创建 DeepSeek 测智客户端失败: {e}"))?;
    let mut headers = HeaderMap::new();
    headers.insert(
        AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {api_key}"))
            .map_err(|_| "DeepSeek API Key 包含非法字符".to_string())?,
    );
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(ACCEPT, HeaderValue::from_static("text/event-stream"));
    headers.insert(USER_AGENT, HeaderValue::from_static("ai-ide-tools/pelican"));

    stream_openai_chat_completions(
        &client,
        &url,
        headers,
        model,
        prompt,
        true,
        &[api_key.as_str()],
        &on_delta,
    )
    .await
    .map_err(|err| redact_secrets(err, &[api_key.as_str()]))
}

async fn run_antigravity_chat(
    account_id: &str,
    model: &str,
    prompt: &str,
    on_delta: impl Fn(String) + Send + Sync + 'static,
) -> Result<PelicanChatOutput, String> {
    let mut account = crate::modules::load_account(account_id)
        .map_err(|_| "pelican.error.accountUnavailable".to_string())?;
    let mut token = crate::modules::oauth::ensure_fresh_token(&account.token).await?;
    let (project_id, _, _) =
        crate::modules::quota::fetch_project_id_for_token(&token, &account.email).await;
    if token.project_id.is_none() && project_id.is_some() {
        token.project_id = project_id.clone();
    }
    if token.access_token != account.token.access_token
        || token.expiry_timestamp != account.token.expiry_timestamp
        || token.project_id != account.token.project_id
    {
        account.token = token.clone();
        let _ = crate::modules::save_account(&account);
    }

    let context = crate::modules::quota::QuotaCloudCodeContext::from_token(&token);
    let base_url = crate::modules::quota::resolve_cloud_code_base_url(&context);
    let url = format!("{}{}", base_url.trim_end_matches('/'), ANTIGRAVITY_STREAM_PATH);

    let now_ms = chrono::Utc::now().timestamp_millis();
    let suffix = uuid::Uuid::new_v4().simple().to_string();
    let mut body = json!({
        "requestId": format!("req_{}_{}", now_ms, &suffix[..8]),
        "model": model,
        "userAgent": "antigravity",
        "requestType": "agent",
        "request": {
            "contents": [
                { "role": "user", "parts": [{ "text": prompt }] }
            ],
            "session_id": format!("sess_{}_{}", now_ms, &suffix[8..16]),
            "systemInstruction": {
                "parts": [
                    { "text": format!("{ANTIGRAVITY_SYSTEM_PROMPT}\n\n{PELICAN_DELIVERY_INSTRUCTIONS}") }
                ]
            },
            "generationConfig": { "temperature": 0 }
        }
    });
    if let Some(pid) = project_id.as_deref().or(context.preferred_project_id.as_deref()) {
        body["project"] = json!(pid);
    }

    let client = build_http_client()?;
    let secret = token.access_token.clone();
    let response = timeout(
        Duration::from_secs(300),
        client
            .post(url)
            .bearer_auth(&secret)
            .header(
                USER_AGENT,
                crate::modules::quota::build_cloud_code_user_agent(),
            )
            .header(ACCEPT_ENCODING, "gzip")
            .json(&body)
            .send(),
    )
    .await
    .map_err(|_| "PELICAN_TIMEOUT: stage=waiting for Antigravity headers".to_string())?
    .map_err(|e| redact_secrets(e.without_url().to_string(), &[&secret]))?;

    let status = response.status();
    if !status.is_success() {
        let raw = read_bounded_body(response).await.unwrap_or_default();
        let safe = redact_secrets(raw, &[&secret]);
        return Err(format!(
            "HTTP {}: {}",
            status.as_u16(),
            extract_error_message(&safe)
        ));
    }

    consume_antigravity_stream(response, model, &[&secret], &on_delta).await
}

async fn consume_antigravity_stream(
    mut response: reqwest::Response,
    model: &str,
    secrets: &[&str],
    on_delta: &impl Fn(String),
) -> Result<PelicanChatOutput, String> {
    let mut decoder = AntigravitySseDecoder::default();
    while let Some(chunk) = timeout(IDLE_TIMEOUT, response.chunk())
        .await
        .map_err(|_| "PELICAN_TIMEOUT: stage=reading Antigravity stream".to_string())?
        .map_err(|e| redact_secrets(e.without_url().to_string(), secrets))?
    {
        decoder.push(&chunk, on_delta)?;
    }
    decoder.finish(model, on_delta)
}

#[derive(Default)]
struct AntigravitySseDecoder {
    pending: Vec<u8>,
    received: usize,
    reply: String,
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    total_tokens: Option<u64>,
    response_id: Option<String>,
    got_event: bool,
}

impl AntigravitySseDecoder {
    fn push(&mut self, bytes: &[u8], on_delta: &impl Fn(String)) -> Result<(), String> {
        self.received = self.received.saturating_add(bytes.len());
        if self.received > MAX_RESPONSE_BYTES {
            return Err("PELICAN_RESPONSE_TOO_LARGE".into());
        }
        self.pending.extend_from_slice(bytes);
        while let Some(pos) = self.pending.iter().position(|b| *b == b'\n') {
            let line = String::from_utf8_lossy(&self.pending[..=pos])
                .trim()
                .to_string();
            self.pending.drain(..=pos);
            self.process_line(&line, on_delta);
        }
        Ok(())
    }

    fn process_line(&mut self, line: &str, on_delta: &impl Fn(String)) {
        if line.is_empty() {
            return;
        }
        let payload = if let Some(rest) = line.strip_prefix("data:") {
            let rest = rest.trim();
            if rest.is_empty() || rest == "[DONE]" {
                return;
            }
            rest
        } else if line.starts_with('{') {
            line
        } else {
            return;
        };
        let Ok(obj) = serde_json::from_str::<Value>(payload) else {
            return;
        };
        self.got_event = true;
        let candidate = obj
            .pointer("/response/candidates/0")
            .or_else(|| obj.pointer("/candidates/0"));
        if let Some(parts) = candidate
            .and_then(|c| c.pointer("/content/parts"))
            .and_then(Value::as_array)
        {
            for part in parts {
                if part.get("thought").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                if let Some(text) = part.get("text").and_then(Value::as_str) {
                    if !text.is_empty() {
                        self.reply.push_str(text);
                        on_delta(text.to_string());
                    }
                }
            }
        }
        let usage = obj
            .pointer("/response/usageMetadata")
            .or_else(|| obj.get("usageMetadata"));
        if let Some(usage) = usage {
            if let Some(v) = usage.get("promptTokenCount").and_then(Value::as_u64) {
                self.input_tokens = Some(v);
            }
            if let Some(v) = usage.get("candidatesTokenCount").and_then(Value::as_u64) {
                self.output_tokens = Some(v);
            }
            if let Some(v) = usage.get("totalTokenCount").and_then(Value::as_u64) {
                self.total_tokens = Some(v);
            }
        }
        if self.response_id.is_none() {
            self.response_id = obj
                .pointer("/response/responseId")
                .or_else(|| obj.get("responseId"))
                .and_then(Value::as_str)
                .map(str::to_owned);
        }
    }

    fn finish(mut self, model: &str, on_delta: &impl Fn(String)) -> Result<PelicanChatOutput, String> {
        if !self.pending.is_empty() {
            let tail = String::from_utf8_lossy(&self.pending).trim().to_string();
            self.pending.clear();
            self.process_line(&tail, on_delta);
        }
        if !self.got_event || self.reply.trim().is_empty() {
            return Err("PELICAN_STREAM_INCOMPLETE: Antigravity returned empty response".into());
        }
        let usage = (self.input_tokens.is_some()
            || self.output_tokens.is_some()
            || self.total_tokens.is_some())
        .then(|| {
            json!({
                "input_tokens": self.input_tokens.unwrap_or(0),
                "output_tokens": self.output_tokens.unwrap_or(0),
                "total_tokens": self.total_tokens.unwrap_or_else(|| self.input_tokens.unwrap_or(0).saturating_add(self.output_tokens.unwrap_or(0))),
            })
        });
        Ok(PelicanChatOutput {
            uses_official_authorization: false,
            reply: self.reply,
            usage,
            response_id: self.response_id,
            response_model: Some(model.to_string()),
            quota: None,
        })
    }
}

// ---------------------------------------------------------------------------
// 2. Claude (ApiKey / DesktopGateway / OAuth / SetupToken) adapter
// ---------------------------------------------------------------------------

async fn run_claude_chat(
    account_id: &str,
    model: &str,
    prompt: &str,
    on_delta: impl Fn(String) + Send + Sync + 'static,
) -> Result<PelicanChatOutput, String> {
    let mut account = crate::modules::claude_account::load_account(account_id)
        .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
    let client = build_http_client()?;

    match account.auth_mode {
        ClaudeAuthMode::DesktopOAuth => Err("PELICAN_CLAUDE_DESKTOP_OAUTH_UNSUPPORTED".into()),
        ClaudeAuthMode::ApiKey | ClaudeAuthMode::DesktopGateway => {
            let api_key = account
                .api_key
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?
                .to_string();
            let base_url = account
                .api_base_url
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .unwrap_or(DEFAULT_ANTHROPIC_API_BASE)
                .to_string();
            let use_bearer = if account.auth_mode == ClaudeAuthMode::DesktopGateway {
                account
                    .desktop_gateway_auth_scheme
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("bearer"))
            } else {
                account
                    .api_key_field
                    .as_deref()
                    .is_some_and(|f| f.eq_ignore_ascii_case("ANTHROPIC_AUTH_TOKEN"))
            };
            let mut headers = HeaderMap::new();
            if use_bearer {
                let mut val = HeaderValue::from_str(&format!("Bearer {api_key}"))
                    .map_err(|_| "Invalid Claude auth token")?;
                val.set_sensitive(true);
                headers.insert(AUTHORIZATION, val);
            } else {
                let mut val =
                    HeaderValue::from_str(&api_key).map_err(|_| "Invalid Claude API key")?;
                val.set_sensitive(true);
                headers.insert("x-api-key", val);
            }
            stream_anthropic_messages(
                &client,
                &base_url,
                headers,
                model,
                prompt,
                &[&api_key],
                &on_delta,
            )
            .await
        }
        ClaudeAuthMode::OAuth | ClaudeAuthMode::SetupToken => {
            let mut access_token = extract_claude_oauth_token(&account);
            let expired = claude_oauth_is_expired(&account);
            if access_token.is_none() || expired {
                if let Ok(refreshed) =
                    crate::modules::claude_account::refresh_account_quota(account_id).await
                {
                    account = refreshed;
                    access_token = extract_claude_oauth_token(&account);
                }
            }
            let token = access_token
                .ok_or_else(|| "Claude OAuth access token missing; please re-authorize".to_string())?;
            let mut headers = HeaderMap::new();
            let mut bearer = HeaderValue::from_str(&format!("Bearer {token}"))
                .map_err(|_| "Invalid Claude OAuth token")?;
            bearer.set_sensitive(true);
            headers.insert(AUTHORIZATION, bearer);
            headers.insert(
                HeaderName::from_static("anthropic-beta"),
                HeaderValue::from_static("oauth-2025-04-20,claude-code-20250219"),
            );
            headers.insert(
                USER_AGENT,
                HeaderValue::from_static("claude-cli/2.1.2 (external, cli)"),
            );
            stream_anthropic_messages(
                &client,
                DEFAULT_ANTHROPIC_API_BASE,
                headers,
                model,
                prompt,
                &[&token],
                &on_delta,
            )
            .await
        }
    }
}

fn extract_claude_oauth_token(account: &crate::models::claude::ClaudeAccount) -> Option<String> {
    account
        .claude_credentials_raw
        .as_ref()?
        .pointer("/claudeAiOauth/accessToken")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
}

fn claude_oauth_is_expired(account: &crate::models::claude::ClaudeAccount) -> bool {
    let Some(expires_at) = account
        .claude_credentials_raw
        .as_ref()
        .and_then(|v| v.pointer("/claudeAiOauth/expiresAt"))
        .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
    else {
        return false;
    };
    chrono::Utc::now().timestamp_millis() + 5 * 60 * 1000 >= expires_at
}

// ---------------------------------------------------------------------------
// 3. Grok CLI (OAuth Responses / API Key Chat Completions) adapter
// ---------------------------------------------------------------------------

async fn run_grok_chat(
    account_id: &str,
    model: &str,
    effort: &str,
    prompt: &str,
    on_delta: impl Fn(String) + Send + Sync + 'static,
) -> Result<PelicanChatOutput, String> {
    let mut account = crate::modules::grok_account::load_account(account_id)
        .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
    let client = build_http_client()?;

    if account.is_api_key_auth() {
        let api_key = account
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?
            .to_string();
        let base_url = account
            .api_base_url
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(DEFAULT_XAI_API_BASE)
            .to_string();
        let chosen_model = if model.trim().is_empty() {
            account.api_model.as_deref().unwrap_or("grok-4.7")
        } else {
            model
        };
        let mut headers = HeaderMap::new();
        let mut bearer = HeaderValue::from_str(&format!("Bearer {api_key}"))
            .map_err(|_| "Invalid Grok API key")?;
        bearer.set_sensitive(true);
        headers.insert(AUTHORIZATION, bearer);
        return stream_openai_chat_completions(
            &client,
            &base_url,
            headers,
            chosen_model,
            prompt,
            true,
            &[&api_key],
            &on_delta,
        )
        .await;
    }

    let now_ts = chrono::Utc::now().timestamp();
    let needs_refresh = account.access_token.trim().is_empty()
        || account.expires_at.is_some_and(|exp| exp <= now_ts + 120);
    if needs_refresh {
        let _ = crate::modules::grok_account::refresh_account(account_id).await;
        if let Some(reloaded) = crate::modules::grok_account::load_account(account_id) {
            account = reloaded;
        }
    }
    let token = account.access_token.trim().to_string();
    if token.is_empty() {
        return Err("Grok OAuth access token is empty; please sign in again".into());
    }
    let version = crate::modules::grok_client_version::cached();
    let mut headers = HeaderMap::new();
    let mut bearer =
        HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| "Invalid Grok token")?;
    bearer.set_sensitive(true);
    headers.insert(AUTHORIZATION, bearer);
    for (k, v) in [
        ("x-xai-token-auth", "xai-grok-cli".to_string()),
        ("x-grok-cli-version", version.clone()),
        ("x-grok-client-version", version.clone()),
        ("x-grok-client-surface", "grok-cli".to_string()),
        ("x-grok-client-identifier", "cockpit-tools".to_string()),
        ("x-authenticateresponse", "authenticate-response".to_string()),
        ("user-agent", format!("grok-cli/{version}")),
    ] {
        if let (Ok(name), Ok(val)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(&v),
        ) {
            headers.insert(name, val);
        }
    }
    stream_openai_responses(
        &client,
        GROK_CLI_CHAT_PROXY_BASE,
        headers,
        model,
        effort,
        prompt,
        &[&token],
        &on_delta,
    )
    .await
}

// ---------------------------------------------------------------------------
// 4. ZCode (API Key & Z.ai OAuth Start Plan Anthropic Messages) adapter
// ---------------------------------------------------------------------------

async fn run_zcode_chat(
    account_id: &str,
    model: &str,
    prompt: &str,
    on_delta: impl Fn(String) + Send + Sync + 'static,
) -> Result<PelicanChatOutput, String> {
    let account = crate::modules::zcode_account::load_account(account_id)
        .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
    let client = build_http_client()?;

    if account.auth_mode == ZcodeAuthMode::Oauth {
        let session_jwt = crate::modules::zcode_account::oauth_inference_session(&account)
            .map_err(|code| code.to_string())?
            .to_string();
        let mut headers = crate::modules::zcode_account::zcode_client_headers();
        let mut auth = HeaderValue::from_str(&format!("Bearer {session_jwt}"))
            .map_err(|_| "Invalid ZCode OAuth token")?;
        auth.set_sensitive(true);
        headers.insert(AUTHORIZATION, auth);
        return stream_anthropic_messages(
            &client,
            crate::modules::zcode_account::ZCODE_PLAN_API_BASE_URL,
            headers,
            model,
            prompt,
            &[&session_jwt],
            &on_delta,
        )
        .await;
    }

    let api_key = account
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "ZCode API Key is empty".to_string())?
        .to_string();
    let base_url = if account.provider.eq_ignore_ascii_case("bigmodel") {
        crate::modules::zcode_account::BIGMODEL_API_BASE_URL
    } else {
        crate::modules::zcode_account::ZAI_API_BASE_URL
    };
    let mut headers = HeaderMap::new();
    let mut key_val = HeaderValue::from_str(&api_key).map_err(|_| "Invalid ZCode API key")?;
    key_val.set_sensitive(true);
    headers.insert("x-api-key", key_val);
    stream_anthropic_messages(
        &client,
        base_url,
        headers,
        model,
        prompt,
        &[&api_key],
        &on_delta,
    )
    .await
}

// ---------------------------------------------------------------------------
// 5. WorkBuddy / CodeBuddy CN / CodeBuddy / WorkBuddy AI ACP adapter
// ---------------------------------------------------------------------------

struct OwnedAcpAccount {
    id: String,
    access_token: String,
    uid: Option<String>,
    enterprise_id: Option<String>,
    domain: Option<String>,
    base_url: &'static str,
}

impl OwnedAcpAccount {
    fn as_probe(&self) -> ProbeAccount<'_> {
        ProbeAccount {
            id: &self.id,
            access_token: &self.access_token,
            uid: self.uid.as_deref(),
            enterprise_id: self.enterprise_id.as_deref(),
            domain: self.domain.as_deref(),
        }
    }
}

fn load_acp_account(platform: &str, account_id: &str) -> Result<OwnedAcpAccount, String> {
    match platform {
        "workbuddy" => {
            let a = crate::modules::workbuddy_account::load_account(account_id)
                .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
            Ok(OwnedAcpAccount {
                id: a.id,
                access_token: a.access_token,
                uid: a.uid,
                enterprise_id: a.enterprise_id,
                domain: a.domain,
                base_url: WORKBUDDY_WEB_ENDPOINT,
            })
        }
        "codebuddy_cn" => {
            let a = crate::modules::codebuddy_cn_account::load_account(account_id)
                .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
            Ok(OwnedAcpAccount {
                id: a.id,
                access_token: a.access_token,
                uid: a.uid,
                enterprise_id: a.enterprise_id,
                domain: a.domain,
                base_url: CODEBUDDY_CN_WEB_ENDPOINT,
            })
        }
        "codebuddy" => {
            let a = crate::modules::codebuddy_account::load_account(account_id)
                .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
            Ok(OwnedAcpAccount {
                id: a.id,
                access_token: a.access_token,
                uid: a.uid,
                enterprise_id: a.enterprise_id,
                domain: a.domain,
                base_url: CODEBUDDY_WEB_ENDPOINT,
            })
        }
        "workbuddy_ai" => {
            let a = crate::modules::workbuddy_ai_account::load(account_id)
                .map_err(|_| "pelican.error.accountUnavailable".to_string())?;
            Ok(OwnedAcpAccount {
                id: a.id,
                access_token: a.access_token,
                uid: a.uid,
                enterprise_id: a.enterprise_id,
                domain: a.domain,
                base_url: WORKBUDDY_AI_WEB_ENDPOINT,
            })
        }
        _ => Err("pelican.error.invalidPlatform".into()),
    }
}

struct BuddyChatAccount {
    acp: OwnedAcpAccount,
    refresh_token: Option<String>,
    expires_at: Option<i64>,
    chat_base_url: &'static str,
}

fn buddy_chat_base_url(platform: &str) -> &'static str {
    match platform {
        "workbuddy" => WORKBUDDY_CHAT_ENDPOINT,
        "codebuddy_cn" => CODEBUDDY_CN_CHAT_ENDPOINT,
        "codebuddy" => CODEBUDDY_CHAT_ENDPOINT,
        "workbuddy_ai" => WORKBUDDY_AI_CHAT_ENDPOINT,
        _ => WORKBUDDY_CHAT_ENDPOINT,
    }
}

fn load_buddy_chat_account(platform: &str, account_id: &str) -> Result<BuddyChatAccount, String> {
    let acp = load_acp_account(platform, account_id)?;
    let (refresh_token, expires_at) = match platform {
        "workbuddy" => crate::modules::workbuddy_account::load_account(account_id)
            .map(|a| (a.refresh_token, a.expires_at))
            .unwrap_or((None, None)),
        "codebuddy_cn" => crate::modules::codebuddy_cn_account::load_account(account_id)
            .map(|a| (a.refresh_token, a.expires_at))
            .unwrap_or((None, None)),
        "codebuddy" => crate::modules::codebuddy_account::load_account(account_id)
            .map(|a| (a.refresh_token, a.expires_at))
            .unwrap_or((None, None)),
        "workbuddy_ai" => crate::modules::workbuddy_ai_account::load(account_id)
            .map(|a| (a.refresh_token, a.expires_at))
            .unwrap_or((None, None)),
        _ => (None, None),
    };
    Ok(BuddyChatAccount {
        acp,
        refresh_token,
        expires_at,
        chat_base_url: buddy_chat_base_url(platform),
    })
}

async fn refresh_buddy_chat_account(platform: &str, account_id: &str) -> Result<BuddyChatAccount, String> {
    match platform {
        "workbuddy" => {
            let _ = crate::modules::workbuddy_account::refresh_account_token(account_id).await?;
        }
        "codebuddy_cn" => {
            let _ = crate::modules::codebuddy_cn_account::refresh_account_token(account_id).await?;
        }
        "codebuddy" => {
            let _ = crate::modules::codebuddy_account::refresh_account_token(account_id).await?;
        }
        "workbuddy_ai" => {
            let _ = crate::commands::workbuddy_ai::refresh_workbuddy_ai_token(
                account_id.to_string(),
            )
            .await?;
        }
        _ => return Err("pelican.error.invalidPlatform".into()),
    }
    load_buddy_chat_account(platform, account_id)
}

fn is_buddy_auth_error(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    error.starts_with("HTTP 401")
        || lower.contains("unauthorized")
        || lower.contains("token expired")
        || lower.contains("invalid token")
}

fn is_buddy_rate_limit_error(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    error.starts_with("HTTP 429")
        || error.contains("超出频率限制")
        || error.contains("频率限制")
        || error.contains("限流")
        || error.contains("额度")
        || error.contains("上限")
        || lower.contains("rate limit")
        || lower.contains("too many requests")
        || lower.contains("quota")
}

fn build_buddy_direct_headers(account: &OwnedAcpAccount) -> Result<HeaderMap, String> {
    let probe = account.as_probe();
    let mut headers = workbuddy_model_probe::workbuddy_billing_headers(&probe, "zh")?;
    headers.insert(USER_AGENT, HeaderValue::from_static(WORKBUDDY_USER_AGENT));
    if let Ok(v) = HeaderValue::from_str(&uuid::Uuid::new_v4().to_string()) {
        headers.insert(HeaderName::from_static("x-conversation-id"), v);
    }
    if let Ok(v) = HeaderValue::from_str(&uuid::Uuid::new_v4().to_string()) {
        headers.insert(HeaderName::from_static("x-conversation-request-id"), v);
    }
    if let Ok(v) = HeaderValue::from_str(&uuid::Uuid::new_v4().to_string()) {
        headers.insert(HeaderName::from_static("x-request-id"), v);
    }
    headers.insert(
        HeaderName::from_static("x-requested-with"),
        HeaderValue::from_static("XMLHttpRequest"),
    );
    Ok(headers)
}

async fn run_buddy_acp_fallback_at(
    client: &reqwest::Client,
    acp_web_base_url: &str,
    account: &OwnedAcpAccount,
    model: &str,
    prompt: &str,
    cancel: watch::Receiver<bool>,
    on_delta: &(impl Fn(String) + Send + Sync),
) -> Result<PelicanChatOutput, String> {
    let full_prompt = format!("{PELICAN_DELIVERY_INSTRUCTIONS}\n\n{prompt}");
    let probe = account.as_probe();
    let conversation_id = with_cancel(
        cancel.clone(),
        Duration::from_secs(30),
        workbuddy_model_probe::create_conversation(
            client,
            acp_web_base_url,
            &probe,
            model,
            &full_prompt,
        ),
    )
    .await
    .map_err(|err| redact_secrets(err, &[&account.access_token]))?;

    let outcome = with_cancel(cancel, TOTAL_TIMEOUT, async {
        let (api_url, session_token, session_id) =
            workbuddy_model_probe::fetch_conversation_session(
                client,
                acp_web_base_url,
                &conversation_id,
                &probe,
            )
            .await
            .map_err(|err| redact_secrets(err, &[&account.access_token]))?;
        let reply = workbuddy_model_probe::read_conversation_reply_streaming(
            client,
            &api_url,
            &session_token,
            &session_id,
            model,
            &full_prompt,
            probe.enterprise_id,
            ACP_TIMEOUT_SECS,
            Some(on_delta),
        )
        .await
        .map_err(|err| redact_secrets(err, &[&account.access_token, &session_token]))?;
        if reply.text.trim().is_empty() {
            return Err("PELICAN_STREAM_INCOMPLETE: WorkBuddy ACP returned empty reply".into());
        }
        Ok(PelicanChatOutput {
            uses_official_authorization: false,
            reply: reply.text,
            usage: reply.usage.as_ref().and_then(normalize_openai_usage),
            response_id: Some(conversation_id.clone()),
            response_model: reply.response_model.or_else(|| Some(model.to_string())),
            quota: None,
        })
    })
    .await;

    // Best-effort cleanup of the temporary benchmark conversation even on cancel/error.
    let _ = workbuddy_model_probe::delete_conversation(
        client,
        acp_web_base_url,
        &probe,
        &conversation_id,
    )
    .await;

    outcome.map_err(|err| redact_secrets(err, &[&account.access_token]))
}

async fn run_buddy_chat_at(
    client: &reqwest::Client,
    chat_base_url: &str,
    acp_web_base_url: &str,
    account: &OwnedAcpAccount,
    model: &str,
    prompt: &str,
    cancel: watch::Receiver<bool>,
    on_delta: &(impl Fn(String) + Send + Sync),
) -> Result<PelicanChatOutput, String> {
    let emitted_any = std::sync::atomic::AtomicBool::new(false);
    let direct_headers = build_buddy_direct_headers(account)?;
    let direct_result = with_cancel(
        cancel.clone(),
        TOTAL_TIMEOUT,
        stream_openai_chat_completions(
            client,
            chat_base_url,
            direct_headers,
            model,
            prompt,
            true,
            &[&account.access_token],
            &|delta| {
                if !delta.is_empty() {
                    emitted_any.store(true, std::sync::atomic::Ordering::Release);
                }
                on_delta(delta);
            },
        ),
    )
    .await;

    match direct_result {
        Ok(output) => Ok(output),
        Err(direct_err) => {
            let safe_direct_err = redact_secrets(direct_err, &[&account.access_token]);
            if safe_direct_err == "PELICAN_CANCELLED"
                || *cancel.borrow()
                || emitted_any.load(std::sync::atomic::Ordering::Acquire)
                || is_buddy_auth_error(&safe_direct_err)
                || is_buddy_rate_limit_error(&safe_direct_err)
            {
                return Err(safe_direct_err);
            }
            crate::modules::logger::log_warn(&format!(
                "[Pelican][WorkBuddy] direct chat/completions failed before output ({safe_direct_err}); falling back to concurrent ACP"
            ));
            run_buddy_acp_fallback_at(
                client,
                acp_web_base_url,
                account,
                model,
                prompt,
                cancel,
                on_delta,
            )
            .await
            .map_err(|acp_err| format!("{acp_err} (direct: {safe_direct_err})"))
        }
    }
}

async fn run_acp_platform_chat(
    platform: &str,
    account_id: &str,
    model: &str,
    prompt: &str,
    cancel: watch::Receiver<bool>,
    on_delta: impl Fn(String) + Send + Sync + 'static,
) -> Result<PelicanChatOutput, String> {
    let mut account = load_buddy_chat_account(platform, account_id)?;
    let mut refreshed = false;
    if unix_expired(account.expires_at) && account.refresh_token.is_some() {
        refreshed = true;
        if let Ok(next) = refresh_buddy_chat_account(platform, account_id).await {
            account = next;
        }
    }
    if account.acp.access_token.trim().is_empty() {
        return Err("pelican.error.accountUnavailable".into());
    }
    let client = workbuddy_model_probe::build_client_with_timeout(ACP_TIMEOUT_SECS)?;
    let emitted_any = std::sync::atomic::AtomicBool::new(false);
    let tracked_delta = |delta: String| {
        if !delta.is_empty() {
            emitted_any.store(true, std::sync::atomic::Ordering::Release);
        }
        on_delta(delta);
    };
    let first = run_buddy_chat_at(
        &client,
        account.chat_base_url,
        account.acp.base_url,
        &account.acp,
        model,
        prompt,
        cancel.clone(),
        &tracked_delta,
    )
    .await;
    match first {
        Err(err)
            if !refreshed
                && !emitted_any.load(std::sync::atomic::Ordering::Acquire)
                && is_buddy_auth_error(&err)
                && account.refresh_token.is_some() =>
        {
            if let Ok(next) = refresh_buddy_chat_account(platform, account_id).await {
                if !next.acp.access_token.trim().is_empty() {
                    return run_buddy_chat_at(
                        &client,
                        next.chat_base_url,
                        next.acp.base_url,
                        &next.acp,
                        model,
                        prompt,
                        cancel,
                        &on_delta,
                    )
                    .await;
                }
            }
            Err(err)
        }
        other => other,
    }
}

// ---------------------------------------------------------------------------
// 6. GitHub Copilot (Copilot Token + OpenAI Chat Completions) adapter
// ---------------------------------------------------------------------------

async fn run_github_copilot_chat(
    account_id: &str,
    model: &str,
    prompt: &str,
    on_delta: impl Fn(String) + Send + Sync + 'static,
) -> Result<PelicanChatOutput, String> {
    let account = crate::modules::github_copilot_account::load_account(account_id)
        .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;

    let (copilot_token, api_base) = if !account.github_access_token.trim().is_empty() {
        let bundle =
            crate::modules::github_copilot_oauth::refresh_copilot_token(&account.github_access_token)
                .await
                .map_err(|e| redact_secrets(e, &[&account.github_access_token]))?;
        let base = bundle
            .api_endpoint
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_COPILOT_API_BASE.to_string());
        (bundle.token, base)
    } else if !account.copilot_token.trim().is_empty() {
        (account.copilot_token.clone(), DEFAULT_COPILOT_API_BASE.to_string())
    } else {
        return Err("pelican.error.accountUnavailable".into());
    };

    let client = build_http_client()?;
    let mut headers = HeaderMap::new();
    let mut auth = HeaderValue::from_str(&format!("Bearer {copilot_token}"))
        .map_err(|_| "Invalid Copilot token")?;
    auth.set_sensitive(true);
    headers.insert(AUTHORIZATION, auth);
    headers.insert(
        HeaderName::from_static("editor-version"),
        HeaderValue::from_static("vscode/1.99.0"),
    );
    headers.insert(
        HeaderName::from_static("editor-plugin-version"),
        HeaderValue::from_static("copilot-chat/0.26.0"),
    );
    headers.insert(
        HeaderName::from_static("copilot-integration-id"),
        HeaderValue::from_static("vscode-chat"),
    );
    headers.insert(
        HeaderName::from_static("openai-intent"),
        HeaderValue::from_static("conversation-panel"),
    );
    headers.insert(USER_AGENT, HeaderValue::from_static("GitHubCopilotChat/0.26.0"));

    stream_openai_chat_completions(
        &client,
        &api_base,
        headers,
        model,
        prompt,
        false,
        &[&copilot_token, &account.github_access_token],
        &on_delta,
    )
    .await
}

// ---------------------------------------------------------------------------
// Shared Streaming Protocol Executors (OpenAI Chat / Responses / Anthropic)
// ---------------------------------------------------------------------------

async fn read_bounded_body(mut response: reqwest::Response) -> Result<String, String> {
    let mut bytes = Vec::new();
    while let Some(chunk) = timeout(IDLE_TIMEOUT, response.chunk())
        .await
        .map_err(|_| "PELICAN_TIMEOUT: stage=reading error body".to_string())?
        .map_err(|e| e.without_url().to_string())?
    {
        let remaining = 64 * 1024 - bytes.len();
        bytes.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
        if bytes.len() >= 64 * 1024 {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn read_bounded_text(
    mut response: reqwest::Response,
    max_bytes: usize,
    idle_timeout: Duration,
    secrets: &[&str],
) -> Result<String, String> {
    let mut bytes = Vec::new();
    while let Some(chunk) = timeout(idle_timeout, response.chunk())
        .await
        .map_err(|_| "PELICAN_TIMEOUT: stage=reading JSON response".to_string())?
        .map_err(|e| redact_secrets(e.without_url().to_string(), secrets))?
    {
        if bytes.len().saturating_add(chunk.len()) > max_bytes {
            return Err("PELICAN_RESPONSE_TOO_LARGE".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn stream_openai_chat_completions(
    client: &reqwest::Client,
    base_url: &str,
    mut headers: HeaderMap,
    model: &str,
    prompt: &str,
    include_stream_options: bool,
    secrets: &[&str],
    on_delta: &impl Fn(String),
) -> Result<PelicanChatOutput, String> {
    let url = join_endpoint(base_url, "/chat/completions");
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("text/event-stream, application/json"),
    );
    let mut payload = json!({
        "model": model,
        "messages": [
            { "role": "system", "content": PELICAN_DELIVERY_INSTRUCTIONS },
            { "role": "user", "content": prompt }
        ],
        "stream": true
    });
    if include_stream_options {
        payload["stream_options"] = json!({ "include_usage": true });
    }

    let response = timeout(IDLE_TIMEOUT, client.post(url).headers(headers).json(&payload).send())
        .await
        .map_err(|_| "PELICAN_TIMEOUT: stage=waiting for response headers".to_string())?
        .map_err(|e| redact_secrets(e.without_url().to_string(), secrets))?;

    let status = response.status();
    if !status.is_success() {
        let raw = read_bounded_body(response).await.unwrap_or_default();
        let safe = redact_secrets(raw, secrets);
        return Err(format!(
            "HTTP {}: {}",
            status.as_u16(),
            extract_error_message(&safe)
        ));
    }

    let is_json = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("application/json"));
    if is_json {
        let text = read_bounded_text(response, MAX_RESPONSE_BYTES, IDLE_TIMEOUT, secrets).await?;
        return parse_openai_chat_json(&text, model, on_delta)
            .map_err(|err| redact_secrets(err, secrets));
    }

    let mut decoder = OpenAiChatSseDecoder::default();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = timeout(IDLE_TIMEOUT, stream.next())
        .await
        .map_err(|_| "PELICAN_TIMEOUT: stage=reading SSE stream".to_string())?
    {
        let chunk = chunk.map_err(|e| redact_secrets(e.without_url().to_string(), secrets))?;
        decoder
            .push(&chunk, on_delta)
            .map_err(|err| redact_secrets(err, secrets))?;
    }
    decoder
        .finish(model, on_delta)
        .map_err(|err| redact_secrets(err, secrets))
}

fn normalize_openai_usage(usage: &Value) -> Option<Value> {
    if usage.is_null() || !usage.is_object() {
        return None;
    }
    let input = usage
        .get("input_tokens")
        .or_else(|| usage.get("prompt_tokens"))
        .or_else(|| usage.get("inputTokens"))
        .and_then(Value::as_u64);
    let output = usage
        .get("output_tokens")
        .or_else(|| usage.get("completion_tokens"))
        .or_else(|| usage.get("outputTokens"))
        .and_then(Value::as_u64);
    let total = usage
        .get("total_tokens")
        .or_else(|| usage.get("totalTokens"))
        .and_then(Value::as_u64);
    if input.is_none() && output.is_none() && total.is_none() {
        return None;
    }
    Some(json!({
        "input_tokens": input.unwrap_or(0),
        "output_tokens": output.unwrap_or(0),
        "total_tokens": total.unwrap_or_else(|| input.unwrap_or(0).saturating_add(output.unwrap_or(0))),
    }))
}

fn parse_openai_chat_json(
    raw: &str,
    fallback_model: &str,
    on_delta: &impl Fn(String),
) -> Result<PelicanChatOutput, String> {
    let value: Value = serde_json::from_str(raw)
        .map_err(|_| "PELICAN_STREAM_INCOMPLETE: invalid JSON chat response".to_string())?;
    if let Some(err) = value.get("error").filter(|v| !v.is_null()) {
        return Err(format!("Upstream error: {}", extract_error_message(&err.to_string())));
    }
    if value.get("choices").is_none() {
        if let Some(code) = value
            .get("code")
            .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
        {
            if code != 0 && code != 200 {
                return Err(format!(
                    "Upstream error (code={code}): {}",
                    extract_error_message(raw)
                ));
            }
        }
    }
    let reply = value
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if reply.trim().is_empty() {
        return Err("PELICAN_STREAM_INCOMPLETE: empty chat response".into());
    }
    on_delta(reply.clone());
    Ok(PelicanChatOutput {
        uses_official_authorization: false,
        reply,
        usage: value.get("usage").and_then(normalize_openai_usage),
        response_id: value.get("id").and_then(Value::as_str).map(str::to_owned),
        response_model: value
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| Some(fallback_model.to_string())),
        quota: None,
    })
}

#[derive(Default)]
struct OpenAiChatSseDecoder {
    pending: Vec<u8>,
    received: usize,
    reply: String,
    usage: Option<Value>,
    response_id: Option<String>,
    response_model: Option<String>,
}

impl OpenAiChatSseDecoder {
    fn push(&mut self, bytes: &[u8], on_delta: &impl Fn(String)) -> Result<(), String> {
        self.received = self.received.saturating_add(bytes.len());
        if self.received > MAX_RESPONSE_BYTES {
            return Err("PELICAN_RESPONSE_TOO_LARGE".into());
        }
        self.pending.extend_from_slice(bytes);
        while let Some(pos) = self.pending.iter().position(|b| *b == b'\n') {
            let line = String::from_utf8_lossy(&self.pending[..=pos])
                .trim()
                .to_string();
            self.pending.drain(..=pos);
            self.process_line(&line, on_delta)?;
        }
        Ok(())
    }

    fn process_line(&mut self, line: &str, on_delta: &impl Fn(String)) -> Result<(), String> {
        let Some(data) = line.strip_prefix("data:") else {
            return Ok(());
        };
        let data = data.trim();
        if data.is_empty() || data == "[DONE]" {
            return Ok(());
        }
        let Ok(event) = serde_json::from_str::<Value>(data) else {
            return Ok(());
        };
        if let Some(err) = event.get("error").filter(|v| !v.is_null()) {
            return Err(format!("Upstream error: {}", extract_error_message(&err.to_string())));
        }
        if event.get("choices").is_none() {
            if let Some(code) = event
                .get("code")
                .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
            {
                if code != 0 && code != 200 {
                    return Err(format!(
                        "Upstream error (code={code}): {}",
                        extract_error_message(data)
                    ));
                }
            }
        }
        if self.response_id.is_none() {
            self.response_id = event.get("id").and_then(Value::as_str).map(str::to_owned);
        }
        if self.response_model.is_none() {
            self.response_model = event.get("model").and_then(Value::as_str).map(str::to_owned);
        }
        if let Some(usage) = event.get("usage").and_then(normalize_openai_usage) {
            self.usage = Some(usage);
        }
        if let Some(content) = event
            .pointer("/choices/0/delta/content")
            .and_then(Value::as_str)
        {
            if !content.is_empty() {
                self.reply.push_str(content);
                on_delta(content.to_string());
            }
        }
        Ok(())
    }

    fn finish(
        mut self,
        fallback_model: &str,
        on_delta: &impl Fn(String),
    ) -> Result<PelicanChatOutput, String> {
        if !self.pending.is_empty() {
            let tail = String::from_utf8_lossy(&self.pending).trim().to_string();
            self.pending.clear();
            self.process_line(&tail, on_delta)?;
        }
        if self.reply.trim().is_empty() {
            return Err("PELICAN_STREAM_INCOMPLETE: chat stream contained no text".into());
        }
        Ok(PelicanChatOutput {
            uses_official_authorization: false,
            reply: self.reply,
            usage: self.usage,
            response_id: self.response_id,
            response_model: self
                .response_model
                .or_else(|| Some(fallback_model.to_string())),
            quota: None,
        })
    }
}

async fn stream_openai_responses(
    client: &reqwest::Client,
    base_url: &str,
    mut headers: HeaderMap,
    model: &str,
    effort: &str,
    prompt: &str,
    secrets: &[&str],
    on_delta: &impl Fn(String),
) -> Result<PelicanChatOutput, String> {
    let url = join_endpoint(base_url, "/responses");
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("text/event-stream, application/json"),
    );
    let mut payload = json!({
        "model": model,
        "input": [{ "type": "message", "role": "user", "content": [{ "type": "input_text", "text": prompt }] }],
        "instructions": PELICAN_DELIVERY_INSTRUCTIONS,
        "store": false,
        "stream": true
    });
    if effort != "none" {
        payload["reasoning"] = json!({ "effort": effort });
    }

    let response = timeout(IDLE_TIMEOUT, client.post(url).headers(headers).json(&payload).send())
        .await
        .map_err(|_| "PELICAN_TIMEOUT: stage=waiting for responses headers".to_string())?
        .map_err(|e| redact_secrets(e.without_url().to_string(), secrets))?;

    let status = response.status();
    if !status.is_success() {
        let raw = read_bounded_body(response).await.unwrap_or_default();
        let safe = redact_secrets(raw, secrets);
        return Err(format!(
            "HTTP {}: {}",
            status.as_u16(),
            extract_error_message(&safe)
        ));
    }

    let is_json = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("application/json"));
    if is_json {
        let text = read_bounded_text(response, MAX_RESPONSE_BYTES, IDLE_TIMEOUT, secrets).await?;
        return parse_openai_responses_json(&text, model, on_delta)
            .map_err(|err| redact_secrets(err, secrets));
    }

    let mut decoder = OpenAiResponsesSseDecoder::default();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = timeout(IDLE_TIMEOUT, stream.next())
        .await
        .map_err(|_| "PELICAN_TIMEOUT: stage=reading responses SSE stream".to_string())?
    {
        let chunk = chunk.map_err(|e| redact_secrets(e.without_url().to_string(), secrets))?;
        decoder
            .push(&chunk, on_delta)
            .map_err(|err| redact_secrets(err, secrets))?;
    }
    decoder
        .finish(model, on_delta)
        .map_err(|err| redact_secrets(err, secrets))
}

fn extract_responses_output_text(resp: &Value) -> String {
    resp.get("output")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| item.get("type").and_then(Value::as_str) == Some("message"))
                .flat_map(|item| {
                    item.get("content")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                })
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn parse_openai_responses_json(
    raw: &str,
    fallback_model: &str,
    on_delta: &impl Fn(String),
) -> Result<PelicanChatOutput, String> {
    let value: Value = serde_json::from_str(raw)
        .map_err(|_| "PELICAN_STREAM_INCOMPLETE: invalid JSON responses body".to_string())?;
    if value.get("error").is_some_and(|v| !v.is_null())
        || matches!(
            value.get("status").and_then(Value::as_str),
            Some("failed" | "incomplete")
        )
    {
        return Err(format!("Upstream error: {}", extract_error_message(raw)));
    }
    let reply = value
        .get("output_text")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| extract_responses_output_text(&value));
    if reply.trim().is_empty() {
        return Err("PELICAN_STREAM_INCOMPLETE: empty responses body".into());
    }
    on_delta(reply.clone());
    Ok(PelicanChatOutput {
        uses_official_authorization: false,
        reply,
        usage: value.get("usage").and_then(normalize_openai_usage),
        response_id: value.get("id").and_then(Value::as_str).map(str::to_owned),
        response_model: value
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| Some(fallback_model.to_string())),
        quota: None,
    })
}

#[derive(Default)]
struct OpenAiResponsesSseDecoder {
    pending: Vec<u8>,
    received: usize,
    reply: String,
    completed: Option<Value>,
}

impl OpenAiResponsesSseDecoder {
    fn push(&mut self, bytes: &[u8], on_delta: &impl Fn(String)) -> Result<(), String> {
        self.received = self.received.saturating_add(bytes.len());
        if self.received > MAX_RESPONSE_BYTES {
            return Err("PELICAN_RESPONSE_TOO_LARGE".into());
        }
        self.pending.extend_from_slice(bytes);
        while let Some(pos) = self.pending.iter().position(|b| *b == b'\n') {
            let line = String::from_utf8_lossy(&self.pending[..=pos])
                .trim()
                .to_string();
            self.pending.drain(..=pos);
            self.process_line(&line, on_delta)?;
        }
        Ok(())
    }

    fn process_line(&mut self, line: &str, on_delta: &impl Fn(String)) -> Result<(), String> {
        let Some(data) = line.strip_prefix("data:") else {
            return Ok(());
        };
        let data = data.trim();
        if data.is_empty() || data == "[DONE]" {
            return Ok(());
        }
        let Ok(event) = serde_json::from_str::<Value>(data) else {
            return Ok(());
        };
        match event.get("type").and_then(Value::as_str) {
            Some("response.output_text.delta" | "response.refusal.delta") => {
                if let Some(delta) = event.get("delta").and_then(Value::as_str) {
                    if !delta.is_empty() {
                        self.reply.push_str(delta);
                        on_delta(delta.to_string());
                    }
                }
            }
            Some("response.completed") => {
                if let Some(resp) = event.get("response").filter(|v| v.is_object()) {
                    self.completed = Some(resp.clone());
                }
            }
            Some("response.failed" | "response.incomplete" | "error") => {
                return Err(format!("Upstream error: {}", extract_error_message(data)));
            }
            _ => {}
        }
        Ok(())
    }

    fn finish(
        mut self,
        fallback_model: &str,
        on_delta: &impl Fn(String),
    ) -> Result<PelicanChatOutput, String> {
        if !self.pending.is_empty() {
            let tail = String::from_utf8_lossy(&self.pending).trim().to_string();
            self.pending.clear();
            self.process_line(&tail, on_delta)?;
        }
        let completed_text = self
            .completed
            .as_ref()
            .map(extract_responses_output_text)
            .unwrap_or_default();
        let reply = if !completed_text.is_empty() {
            if self.reply.is_empty() {
                on_delta(completed_text.clone());
            }
            completed_text
        } else {
            self.reply
        };
        if reply.trim().is_empty() {
            return Err("PELICAN_STREAM_INCOMPLETE: responses stream contained no text".into());
        }
        let usage = self
            .completed
            .as_ref()
            .and_then(|r| r.get("usage"))
            .and_then(normalize_openai_usage);
        let response_id = self
            .completed
            .as_ref()
            .and_then(|r| r.get("id"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let response_model = self
            .completed
            .as_ref()
            .and_then(|r| r.get("model"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| Some(fallback_model.to_string()));
        Ok(PelicanChatOutput {
            uses_official_authorization: false,
            reply,
            usage,
            response_id,
            response_model,
            quota: None,
        })
    }
}

async fn stream_anthropic_messages(
    client: &reqwest::Client,
    base_url: &str,
    mut headers: HeaderMap,
    model: &str,
    prompt: &str,
    secrets: &[&str],
    on_delta: &impl Fn(String),
) -> Result<PelicanChatOutput, String> {
    let url = join_endpoint(base_url, "/v1/messages");
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("text/event-stream, application/json"),
    );
    headers
        .entry(HeaderName::from_static("anthropic-version"))
        .or_insert_with(|| HeaderValue::from_static("2023-06-01"));

    let payload = json!({
        "model": model,
        "max_tokens": 16384,
        "system": PELICAN_DELIVERY_INSTRUCTIONS,
        "messages": [
            { "role": "user", "content": prompt }
        ],
        "stream": true
    });

    let response = timeout(IDLE_TIMEOUT, client.post(url).headers(headers).json(&payload).send())
        .await
        .map_err(|_| "PELICAN_TIMEOUT: stage=waiting for Anthropic headers".to_string())?
        .map_err(|e| redact_secrets(e.without_url().to_string(), secrets))?;

    let status = response.status();
    if !status.is_success() {
        let raw = read_bounded_body(response).await.unwrap_or_default();
        let safe = redact_secrets(raw, secrets);
        return Err(format!(
            "HTTP {}: {}",
            status.as_u16(),
            extract_error_message(&safe)
        ));
    }

    let is_json = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("application/json"));
    if is_json {
        let text = read_bounded_text(response, MAX_RESPONSE_BYTES, IDLE_TIMEOUT, secrets).await?;
        return parse_anthropic_json(&text, model, on_delta)
            .map_err(|err| redact_secrets(err, secrets));
    }

    let mut decoder = AnthropicSseDecoder::default();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = timeout(IDLE_TIMEOUT, stream.next())
        .await
        .map_err(|_| "PELICAN_TIMEOUT: stage=reading Anthropic SSE stream".to_string())?
    {
        let chunk = chunk.map_err(|e| redact_secrets(e.without_url().to_string(), secrets))?;
        decoder
            .push(&chunk, on_delta)
            .map_err(|err| redact_secrets(err, secrets))?;
    }
    decoder
        .finish(model, on_delta)
        .map_err(|err| redact_secrets(err, secrets))
}

fn parse_anthropic_json(
    raw: &str,
    fallback_model: &str,
    on_delta: &impl Fn(String),
) -> Result<PelicanChatOutput, String> {
    let value: Value = serde_json::from_str(raw)
        .map_err(|_| "PELICAN_STREAM_INCOMPLETE: invalid Anthropic JSON".to_string())?;
    if value.get("type").and_then(Value::as_str) == Some("error")
        || value.get("error").is_some_and(|v| !v.is_null())
    {
        return Err(format!("Anthropic error: {}", extract_error_message(raw)));
    }
    let reply = value
        .get("content")
        .and_then(Value::as_array)
        .map(|blocks| {
            blocks
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default();
    if reply.trim().is_empty() {
        return Err("PELICAN_STREAM_INCOMPLETE: empty Anthropic response".into());
    }
    on_delta(reply.clone());
    let usage = value.get("usage").and_then(normalize_openai_usage);
    Ok(PelicanChatOutput {
        uses_official_authorization: false,
        reply,
        usage,
        response_id: value.get("id").and_then(Value::as_str).map(str::to_owned),
        response_model: value
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| Some(fallback_model.to_string())),
        quota: None,
    })
}

#[derive(Default)]
struct AnthropicSseDecoder {
    pending: Vec<u8>,
    received: usize,
    reply: String,
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    response_id: Option<String>,
    response_model: Option<String>,
}

impl AnthropicSseDecoder {
    fn push(&mut self, bytes: &[u8], on_delta: &impl Fn(String)) -> Result<(), String> {
        self.received = self.received.saturating_add(bytes.len());
        if self.received > MAX_RESPONSE_BYTES {
            return Err("PELICAN_RESPONSE_TOO_LARGE".into());
        }
        self.pending.extend_from_slice(bytes);
        while let Some(pos) = self.pending.iter().position(|b| *b == b'\n') {
            let line = String::from_utf8_lossy(&self.pending[..=pos])
                .trim()
                .to_string();
            self.pending.drain(..=pos);
            self.process_line(&line, on_delta)?;
        }
        Ok(())
    }

    fn process_line(&mut self, line: &str, on_delta: &impl Fn(String)) -> Result<(), String> {
        let Some(data) = line.strip_prefix("data:") else {
            return Ok(());
        };
        let data = data.trim();
        if data.is_empty() || data == "[DONE]" {
            return Ok(());
        }
        let Ok(event) = serde_json::from_str::<Value>(data) else {
            return Ok(());
        };
        match event.get("type").and_then(Value::as_str) {
            Some("message_start") => {
                if let Some(msg) = event.get("message") {
                    if self.response_id.is_none() {
                        self.response_id = msg.get("id").and_then(Value::as_str).map(str::to_owned);
                    }
                    if self.response_model.is_none() {
                        self.response_model =
                            msg.get("model").and_then(Value::as_str).map(str::to_owned);
                    }
                    if let Some(input) = msg.pointer("/usage/input_tokens").and_then(Value::as_u64)
                    {
                        self.input_tokens = Some(input);
                    }
                    if let Some(output) =
                        msg.pointer("/usage/output_tokens").and_then(Value::as_u64)
                    {
                        self.output_tokens = Some(output);
                    }
                }
            }
            Some("content_block_delta") => {
                if event.pointer("/delta/type").and_then(Value::as_str) == Some("text_delta") {
                    if let Some(text) = event.pointer("/delta/text").and_then(Value::as_str) {
                        if !text.is_empty() {
                            self.reply.push_str(text);
                            on_delta(text.to_string());
                        }
                    }
                }
            }
            Some("message_delta") => {
                if let Some(output) = event
                    .pointer("/usage/output_tokens")
                    .and_then(Value::as_u64)
                {
                    self.output_tokens = Some(output);
                }
            }
            Some("error") => {
                return Err(format!(
                    "Anthropic error: {}",
                    extract_error_message(data)
                ));
            }
            _ => {}
        }
        Ok(())
    }

    fn finish(
        mut self,
        fallback_model: &str,
        on_delta: &impl Fn(String),
    ) -> Result<PelicanChatOutput, String> {
        if !self.pending.is_empty() {
            let tail = String::from_utf8_lossy(&self.pending).trim().to_string();
            self.pending.clear();
            self.process_line(&tail, on_delta)?;
        }
        if self.reply.trim().is_empty() {
            return Err("PELICAN_STREAM_INCOMPLETE: Anthropic stream contained no text".into());
        }
        let usage = (self.input_tokens.is_some() || self.output_tokens.is_some()).then(|| {
            let input = self.input_tokens.unwrap_or(0);
            let output = self.output_tokens.unwrap_or(0);
            json!({
                "input_tokens": input,
                "output_tokens": output,
                "total_tokens": input.saturating_add(output),
            })
        });
        Ok(PelicanChatOutput {
            uses_official_authorization: false,
            reply: self.reply,
            usage,
            response_id: self.response_id,
            response_model: self
                .response_model
                .or_else(|| Some(fallback_model.to_string())),
            quota: None,
        })
    }
}

// ---------------------------------------------------------------------------
// Live / Default Model Catalog Discovery per Platform
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Kiro (AWS Q runtime `generateAssistantResponse`, binary event-stream)
// ---------------------------------------------------------------------------

fn kiro_profile_arn(account: &crate::models::kiro::KiroAccount) -> Option<String> {
    for source in [account.kiro_profile_raw.as_ref(), account.kiro_auth_token_raw.as_ref()]
        .into_iter()
        .flatten()
    {
        for key in ["arn", "profileArn", "profile_arn"] {
            if let Some(arn) = source.get(key).and_then(Value::as_str) {
                let arn = arn.trim();
                if !arn.is_empty() {
                    return Some(arn.to_string());
                }
            }
        }
    }
    None
}

fn kiro_region(account: &crate::models::kiro::KiroAccount) -> (String, Option<String>) {
    let arn = kiro_profile_arn(account);
    let region = arn
        .as_deref()
        .and_then(|a| a.split(':').nth(3))
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
        .or_else(|| {
            account
                .idc_region
                .as_deref()
                .map(|r| r.trim().to_string())
                .filter(|r| !r.is_empty())
        })
        .filter(|r| r.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .unwrap_or_else(|| "us-east-1".to_string());
    (region, arn)
}

fn kiro_auth(
    request: reqwest::RequestBuilder,
    account: &crate::models::kiro::KiroAccount,
    version: &str,
) -> reqwest::RequestBuilder {
    use sha2::{Digest, Sha256};
    let machine_id = format!("{:x}", Sha256::digest(format!("KotlinNativeAPI/{}", account.id).as_bytes()));
    let mut request = request
        .bearer_auth(account.access_token.trim())
        .header(
            USER_AGENT,
            format!("aws-sdk-js/1.0.27 ua/2.1 os/win32#10.0.19044 lang/js md/nodejs#22.21.1 api/codewhispererstreaming#1.0.27 m/E KiroIDE-{version}-{machine_id}"),
        )
        .header("x-amz-user-agent", format!("aws-sdk-js/1.0.27 KiroIDE-{version}-{machine_id}"))
        .header("x-amzn-kiro-agent-mode", "vibe")
        .header("x-amzn-codewhisperer-optout", "true")
        .header("amz-sdk-invocation-id", uuid::Uuid::new_v4().to_string())
        .header("amz-sdk-request", "attempt=1; max=3");
    let auth_method = account
        .kiro_auth_token_raw
        .as_ref()
        .and_then(|raw| raw.get("authMethod"))
        .and_then(Value::as_str);
    if auth_method == Some("external_idp") {
        request = request.header("TokenType", "EXTERNAL_IDP");
    }
    request
}

const KIRO_FALLBACK_VERSION: &str = "1.5.49";
static KIRO_VERSION_CACHE: std::sync::Mutex<Option<(String, std::time::Instant)>> =
    std::sync::Mutex::new(None);

/// Kiro rejects clients that report an outdated IDE version, so track the
/// version published on Kiro's own update feed (cached for 6 hours).
async fn kiro_client_version() -> String {
    if let Ok(cache) = KIRO_VERSION_CACHE.lock() {
        if let Some((version, at)) = cache.as_ref() {
            if at.elapsed() < Duration::from_secs(6 * 3600) {
                return version.clone();
            }
        }
    }
    let fetched = async {
        let body: Value = MODEL_DISCOVERY_CLIENT
            .get("https://prod.download.desktop.kiro.dev/stable/metadata-win32-x64-user-stable.json")
            .timeout(Duration::from_millis(2500))
            .send()
            .await
            .ok()?
            .json()
            .await
            .ok()?;
        let version = body.get("currentRelease")?.as_str()?.trim().to_string();
        (!version.is_empty() && version.chars().all(|c| c.is_ascii_digit() || c == '.'))
            .then_some(version)
    }
    .await
    .unwrap_or_else(|| KIRO_FALLBACK_VERSION.to_string());
    if let Ok(mut cache) = KIRO_VERSION_CACHE.lock() {
        *cache = Some((fetched.clone(), std::time::Instant::now()));
    }
    fetched
}

fn kiro_token_expired(account: &crate::models::kiro::KiroAccount) -> bool {
    let Some(mut exp) = account.expires_at else {
        return false;
    };
    if exp > 1_000_000_000_000 {
        exp /= 1000;
    }
    exp <= chrono::Utc::now().timestamp() + 60
}

async fn kiro_load_fresh(account_id: &str) -> Result<crate::models::kiro::KiroAccount, String> {
    let account = crate::modules::kiro_account::load_account(account_id)
        .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
    if kiro_token_expired(&account) && account.refresh_token.is_some() {
        return crate::modules::kiro_account::refresh_account_token(account_id).await;
    }
    Ok(account)
}

async fn fetch_kiro_models(account_id: &str) -> Result<Vec<PelicanModelOption>, String> {
    let mut account = kiro_load_fresh(account_id).await?;
    let version = kiro_client_version().await;
    let client = &*MODEL_DISCOVERY_CLIENT;
    let mut refreshed = false;
    let body: Value = loop {
        let (region, arn) = kiro_region(&account);
        let mut url = reqwest::Url::parse(&format!(
            "https://q.{region}.amazonaws.com/ListAvailableModels"
        ))
        .map_err(|e| e.to_string())?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("origin", "AI_EDITOR");
            if let Some(arn) = arn.as_deref() {
                query.append_pair("profileArn", arn);
            }
        }
        let response = timeout(
            Duration::from_secs(7),
            kiro_auth(client.get(url), &account, &version).send(),
        )
        .await
        .map_err(|_| "PELICAN_TIMEOUT: stage=Kiro model list".to_string())?
        .map_err(|e| e.without_url().to_string())?;
        let status = response.status();
        if matches!(status.as_u16(), 401 | 403) && !refreshed && account.refresh_token.is_some() {
            refreshed = true;
            account = crate::modules::kiro_account::refresh_account_token(account_id).await?;
            continue;
        }
        if !status.is_success() {
            return Err(format!("HTTP {}", status.as_u16()));
        }
        break response.json().await.map_err(|e| e.to_string())?;
    };
    let mut out: Vec<PelicanModelOption> = Vec::new();
    let default_id = body
        .pointer("/defaultModel/modelId")
        .and_then(Value::as_str)
        .map(str::to_string);
    for item in body.get("models").and_then(Value::as_array).into_iter().flatten() {
        let Some(id) = item.get("modelId").and_then(Value::as_str).map(str::trim) else {
            continue;
        };
        if id.is_empty() || out.iter().any(|m| m.id == id) {
            continue;
        }
        let label = item
            .get("modelName")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(id)
            .to_string();
        out.push(PelicanModelOption {
            id: id.to_string(),
            label,
            recommended: default_id.as_deref().map(|d| d == id),
        });
    }
    Ok(out)
}

async fn run_kiro_chat(
    account_id: &str,
    model: &str,
    prompt: &str,
    on_delta: impl Fn(String) + Send + Sync + 'static,
) -> Result<PelicanChatOutput, String> {
    let mut account = kiro_load_fresh(account_id).await?;
    let version = kiro_client_version().await;
    let client = build_http_client()?;
    let content = format!("{PELICAN_DELIVERY_INSTRUCTIONS}\n\n{prompt}");
    let mut refreshed = false;
    let response = loop {
        let (region, arn) = kiro_region(&account);
        let url = format!("https://q.{region}.amazonaws.com/generateAssistantResponse");
        let mut body = json!({
            "conversationState": {
                "conversationId": uuid::Uuid::new_v4().to_string(),
                "chatTriggerType": "MANUAL",
                "currentMessage": {
                    "userInputMessage": {
                        "content": content,
                        "modelId": model,
                        "origin": "AI_EDITOR"
                    }
                }
            }
        });
        if let Some(arn) = arn {
            body["profileArn"] = json!(arn);
        }
        let secret = account.access_token.clone();
        let response = timeout(
            Duration::from_secs(300),
            kiro_auth(client.post(url), &account, &version)
                .header(ACCEPT, "application/vnd.amazon.eventstream")
                .json(&body)
                .send(),
        )
        .await
        .map_err(|_| "PELICAN_TIMEOUT: stage=waiting for Kiro headers".to_string())?
        .map_err(|e| redact_secrets(e.without_url().to_string(), &[&secret]))?;
        let status = response.status();
        if matches!(status.as_u16(), 401 | 403) && !refreshed && account.refresh_token.is_some() {
            refreshed = true;
            account = crate::modules::kiro_account::refresh_account_token(account_id).await?;
            continue;
        }
        if !status.is_success() {
            let raw = read_bounded_body(response).await.unwrap_or_default();
            let safe = redact_secrets(raw, &[&secret]);
            return Err(format!("HTTP {}: {}", status.as_u16(), extract_error_message(&safe)));
        }
        break response;
    };
    let secret = account.access_token.clone();
    consume_kiro_stream(response, model, &[&secret], &on_delta).await
}

async fn consume_kiro_stream(
    mut response: reqwest::Response,
    model: &str,
    secrets: &[&str],
    on_delta: &impl Fn(String),
) -> Result<PelicanChatOutput, String> {
    let mut decoder = KiroEventDecoder::default();
    while let Some(chunk) = timeout(IDLE_TIMEOUT, response.chunk())
        .await
        .map_err(|_| "PELICAN_TIMEOUT: stage=reading Kiro stream".to_string())?
        .map_err(|e| redact_secrets(e.without_url().to_string(), secrets))?
    {
        decoder
            .push(&chunk, on_delta)
            .map_err(|err| redact_secrets(err, secrets))?;
    }
    if !decoder.buf.is_empty() {
        return Err("PELICAN_STREAM_INCOMPLETE: truncated Kiro event frame".into());
    }
    if decoder.reply.trim().is_empty() {
        return Err("PELICAN_STREAM_INCOMPLETE: Kiro stream contained no text".into());
    }
    Ok(PelicanChatOutput {
        uses_official_authorization: false,
        reply: decoder.reply,
        usage: None,
        response_id: None,
        response_model: Some(model.to_string()),
        quota: None,
    })
}

#[derive(Default)]
struct KiroEventDecoder {
    buf: Vec<u8>,
    received: usize,
    reply: String,
}

impl KiroEventDecoder {
    fn push(&mut self, bytes: &[u8], on_delta: &impl Fn(String)) -> Result<(), String> {
        self.received = self.received.saturating_add(bytes.len());
        if self.received > MAX_RESPONSE_BYTES {
            return Err("PELICAN_RESPONSE_TOO_LARGE".into());
        }
        self.buf.extend_from_slice(bytes);
        loop {
            if self.buf.len() < 12 {
                return Ok(());
            }
            let total = u32::from_be_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]]) as usize;
            let hlen = u32::from_be_bytes([self.buf[4], self.buf[5], self.buf[6], self.buf[7]]) as usize;
            if total < 16 || hlen.checked_add(16).map_or(true, |n| n > total) || total > MAX_RESPONSE_BYTES {
                return Err("PELICAN_STREAM_INCOMPLETE: invalid Kiro event frame".into());
            }
            if self.buf.len() < total {
                return Ok(());
            }
            let frame: Vec<u8> = self.buf.drain(..total).collect();
            self.handle(&frame[12..12 + hlen], &frame[12 + hlen..total - 4], on_delta)?;
        }
    }

    fn handle(&mut self, headers: &[u8], payload: &[u8], on_delta: &impl Fn(String)) -> Result<(), String> {
        let message_type = kiro_event_header(headers, ":message-type").unwrap_or_default();
        if message_type == "exception" || message_type == "error" {
            let text = String::from_utf8_lossy(payload).to_string();
            let kind = kiro_event_header(headers, ":exception-type")
                .or_else(|| kiro_event_header(headers, ":error-code"))
                .unwrap_or_else(|| "KiroError".into());
            return Err(format!("{kind}: {}", extract_error_message(&text)));
        }
        if kiro_event_header(headers, ":event-type").as_deref() != Some("assistantResponseEvent") {
            return Ok(());
        }
        if let Ok(value) = serde_json::from_slice::<Value>(payload) {
            if let Some(text) = value.get("content").and_then(Value::as_str) {
                if !text.is_empty() {
                    self.reply.push_str(text);
                    on_delta(text.to_string());
                }
            }
        }
        Ok(())
    }
}

/// Read a string-typed (type 7) header from an AWS event-stream header block.
fn kiro_event_header(headers: &[u8], wanted: &str) -> Option<String> {
    let len = headers.len();
    let mut i = 0;
    while i < len {
        let name_len = headers[i] as usize;
        i += 1;
        if i + name_len + 1 > len {
            return None;
        }
        let name = &headers[i..i + name_len];
        i += name_len;
        let kind = headers[i];
        i += 1;
        let value_len = match kind {
            0 | 1 => 0,
            2 => 1,
            3 => 2,
            4 => 4,
            5 | 8 => 8,
            9 => 16,
            6 | 7 => {
                if i + 2 > len {
                    return None;
                }
                let l = u16::from_be_bytes([headers[i], headers[i + 1]]) as usize;
                i += 2;
                l
            }
            _ => return None,
        };
        if i + value_len > len {
            return None;
        }
        if kind == 7 && name == wanted.as_bytes() {
            return Some(String::from_utf8_lossy(&headers[i..i + value_len]).to_string());
        }
        i += value_len;
    }
    None
}

// ---------------------------------------------------------------------------
// CLI platforms (Gemini / OpenCode / OpenClaw / Hermes / Kimi / Pi / Oh My Pi):
// run the account's isolated client in its non-interactive print mode.
// ---------------------------------------------------------------------------

const CLI_CHAT_TIMEOUT: Duration = Duration::from_secs(300);

fn cli_chat_args(platform: &str, model: &str, prompt: &str) -> Vec<String> {
    let pick = !(model.trim().is_empty() || model.eq_ignore_ascii_case("auto"));
    let model = model.trim().to_string();
    let prompt = prompt.to_string();
    match platform {
        "gemini" => {
            let mut args = vec!["--skip-trust".to_string(), "-p".to_string(), prompt];
            if pick {
                args.extend(["-m".to_string(), model]);
            }
            args
        }
        "opencode" => {
            let mut args = vec!["run".to_string()];
            if pick {
                args.extend(["-m".to_string(), model]);
            }
            args.push(prompt);
            args
        }
        "openclaw" => {
            let mut args = vec![
                "agent".to_string(),
                "--local".to_string(),
                "--message".to_string(),
                prompt,
            ];
            if pick {
                args.extend(["--model".to_string(), model]);
            }
            args
        }
        "hermes" => {
            let mut args = vec!["chat".to_string(), "-q".to_string(), prompt];
            if pick {
                args.extend(["-m".to_string(), model]);
            }
            args
        }
        "kimi" => {
            let mut args = vec!["--print".to_string(), "-p".to_string(), prompt];
            if pick {
                args.extend(["-m".to_string(), model]);
            }
            args
        }
        // pi / omp
        _ => {
            let mut args = vec!["-p".to_string(), prompt];
            if pick {
                args.extend(["--model".to_string(), model]);
            }
            args
        }
    }
}

fn strip_ansi(text: &str) -> String {
    static ANSI: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new("\u{1b}\\[[0-9;?]*[ -/]*[@-~]").unwrap());
    ANSI.replace_all(text, "").to_string()
}

#[cfg(any(windows, test))]
const WINDOWS_BATCH_FALLBACK_PS_SCRIPT: &str = concat!(
    "$ErrorActionPreference = 'Stop'\n",
    "[Console]::InputEncoding = [System.Text.Encoding]::UTF8\n",
    "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8\n",
    "$p = [System.Text.Encoding]::UTF8.GetString([System.Convert]::FromBase64String($env:PELICAN_LAUNCH_PAYLOAD_B64))\n",
    "Remove-Item -LiteralPath 'Env:PELICAN_LAUNCH_PAYLOAD_B64' -ErrorAction SilentlyContinue\n",
    "$spec = [System.IO.File]::ReadAllText($p, [System.Text.Encoding]::UTF8) | ConvertFrom-Json\n",
    "Remove-Item -LiteralPath $p -Force -ErrorAction SilentlyContinue\n",
    "Set-Location -LiteralPath $spec.working\n",
    "$argv = @()\n",
    "if ($null -ne $spec.args) { $argv = @($spec.args) }\n",
    "& $spec.binary @argv\n",
    "if ($null -eq $LASTEXITCODE) { exit 0 } else { exit $LASTEXITCODE }\n",
);

#[cfg(any(windows, test))]
fn encode_powershell_utf16le(script: &str) -> String {
    use base64::Engine;
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[cfg(any(windows, test))]
fn is_windows_batch_script(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
}

#[cfg(any(windows, test))]
fn resolve_windows_cmd_shim(
    binary: &std::path::Path,
) -> Option<(std::path::PathBuf, Vec<std::ffi::OsString>)> {
    static NPM_SHIM: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r#"(?i)"%_prog%"\s+((?:--[A-Za-z0-9._=-]+\s+)*)"%~?dp0%[\\/]?([^"\r\n*?<>|%]+?\.(?:c|m)?js)"\s+%\*"#,
        )
        .unwrap()
    });
    let metadata = std::fs::metadata(binary).ok()?;
    if !metadata.is_file() || metadata.len() > 64 * 1024 {
        return None;
    }
    let parent = binary.parent()?;
    let canonical_parent = std::fs::canonicalize(parent).ok()?;
    let content = std::fs::read_to_string(binary).ok()?;
    let lower = content.to_ascii_lowercase();
    if !lower.contains("set \"_prog=node\"") && !lower.contains("set \"_prog=%dp0%\\node.exe\"") {
        return None;
    }
    let captures = NPM_SHIM.captures(&content)?;
    let raw_flags = captures.get(1).map(|m| m.as_str()).unwrap_or("");
    let rel = captures.get(2)?.as_str();
    let mut script_path = parent.to_path_buf();
    let mut has_segment = false;
    for segment in rel.split(['\\', '/']) {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." || segment.contains(':') {
            return None;
        }
        script_path.push(segment);
        has_segment = true;
    }
    if !has_segment {
        return None;
    }
    let canonical_script = std::fs::canonicalize(&script_path).ok()?;
    if !canonical_script.is_file() || !canonical_script.starts_with(&canonical_parent) {
        return None;
    }
    let mut prefix_args: Vec<std::ffi::OsString> = raw_flags
        .split_ascii_whitespace()
        .map(std::ffi::OsString::from)
        .collect();
    prefix_args.push(script_path.into_os_string());
    let sibling_node = parent.join("node.exe");
    let program = if sibling_node.is_file() {
        sibling_node
    } else {
        std::path::PathBuf::from("node")
    };
    Some((program, prefix_args))
}

#[cfg(windows)]
struct TempFileGuard(std::path::PathBuf);

#[cfg(windows)]
impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

async fn run_cli_chat(
    platform: &str,
    account_id: &str,
    model: &str,
    prompt: &str,
    on_delta: impl Fn(String) + Send + Sync + 'static,
) -> Result<PelicanChatOutput, String> {
    use crate::modules::{cli_accounts as accounts, cli_accounts_native as native};
    let (platform_owned, account_owned) = (platform.to_string(), account_id.to_string());
    let (binary, profile, env, opencode_standalone) = tokio::task::spawn_blocking(move || {
        let (record, binary) = accounts::prepare_launch(&platform_owned, &account_owned)
            .map_err(|_| "pelican.error.accountUnavailable".to_string())?;
        let profile = accounts::profile_dir(&record)?;
        for name in ["config", "data", "cache", "state", "workspace"] {
            accounts::private_dir(&profile.join(name))?;
        }
        let opencode_standalone = if platform_owned == "opencode" {
            crate::commands::cli_accounts::opencode_uses_service(&binary)?
        } else {
            false
        };
        let env = native::environment(&platform_owned, &profile);
        Ok::<_, String>((binary, profile, env, opencode_standalone))
    })
    .await
    .map_err(|e| e.to_string())??;
    let full_prompt = format!("{PELICAN_DELIVERY_INSTRUCTIONS}\n\n{prompt}");
    let mut args = cli_chat_args(platform, model, &full_prompt);
    if opencode_standalone {
        args.insert(0, "--standalone".to_string());
    }
    let working = profile.join("workspace");

    #[cfg(windows)]
    let (mut command, _payload_guard): (tokio::process::Command, Option<TempFileGuard>) =
        if is_windows_batch_script(&binary) {
            if let Some((program, prefix_args)) = resolve_windows_cmd_shim(&binary) {
                let mut command = tokio::process::Command::new(&program);
                command
                    .args(&prefix_args)
                    .args(&args)
                    .current_dir(&working);
                (command, None)
            } else {
                use base64::Engine;
                use std::io::Write;
                let binary_str = binary
                    .to_str()
                    .ok_or_else(|| "pelican.error.invalidRequest".to_string())?;
                let working_str = working
                    .to_str()
                    .ok_or_else(|| "pelican.error.invalidRequest".to_string())?;
                let payload_path = profile
                    .join("cache")
                    .join(format!("pelican-cli-{}.json", uuid::Uuid::new_v4()));
                let payload_str = payload_path
                    .to_str()
                    .ok_or_else(|| "pelican.error.invalidRequest".to_string())?;
                let payload = serde_json::to_vec(&json!({
                    "binary": binary_str,
                    "working": working_str,
                    "args": args,
                }))
                .map_err(|e| format!("序列化 {platform} 启动参数失败: {e}"))?;
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&payload_path)
                    .map_err(|e| format!("写入 {platform} 启动参数失败: {e}"))?;
                let encoded_path =
                    base64::engine::general_purpose::STANDARD.encode(payload_str.as_bytes());
                let guard = TempFileGuard(payload_path);
                file.write_all(&payload)
                    .map_err(|e| format!("写入 {platform} 启动参数失败: {e}"))?;
                drop(file);
                let encoded_script = encode_powershell_utf16le(WINDOWS_BATCH_FALLBACK_PS_SCRIPT);
                let mut command = tokio::process::Command::new("powershell");
                command
                    .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &encoded_script])
                    .current_dir(&working)
                    .env("PELICAN_LAUNCH_PAYLOAD_B64", encoded_path);
                (command, Some(guard))
            }
        } else {
            let mut command = tokio::process::Command::new(&binary);
            command.args(&args).current_dir(&working);
            (command, None)
        };
    #[cfg(not(windows))]
    let mut command = {
        let mut command = tokio::process::Command::new(&binary);
        command.args(&args).current_dir(&working);
        command
    };
    for name in native::CLEAR_ENV {
        command.env_remove(name);
    }
    for (key, value) in &env {
        command.env(key, value);
    }
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .env("NO_COLOR", "1")
        .env("CI", "1")
        .kill_on_drop(true);
    let output = timeout(CLI_CHAT_TIMEOUT, command.output())
        .await
        .map_err(|_| "PELICAN_TIMEOUT: stage=CLI client did not finish in 300s".to_string())?
        .map_err(|e| format!("启动 {platform} 客户端失败: {e}"))?;
    let stdout = strip_ansi(&String::from_utf8_lossy(&output.stdout)).trim().to_string();
    if !output.status.success() || stdout.is_empty() {
        let stderr = strip_ansi(&String::from_utf8_lossy(&output.stderr));
        let detail = if stderr.trim().is_empty() { stdout.clone() } else { stderr };
        let tail: String = detail.trim().chars().rev().take(800).collect::<Vec<_>>().into_iter().rev().collect();
        return Err(if output.status.success() {
            format!("PELICAN_STREAM_INCOMPLETE: {platform} 客户端没有输出。{tail}")
        } else {
            format!("{platform} 客户端退出码 {}：{tail}", output.status.code().unwrap_or(-1))
        });
    }
    on_delta(stdout.clone());
    Ok(PelicanChatOutput {
        uses_official_authorization: false,
        reply: stdout,
        usage: None,
        response_id: None,
        response_model: Some(model.to_string()),
        quota: None,
    })
}

// ---------------------------------------------------------------------------
// MiniMax Code (OAuth token -> Anthropic-compatible Messages API)
// ---------------------------------------------------------------------------

fn minimax_api_base(region: &str) -> &'static str {
    if region == "en" {
        "https://api.minimax.io/anthropic"
    } else {
        "https://api.minimaxi.com/anthropic"
    }
}

fn unix_expired(expires_at: Option<i64>) -> bool {
    let Some(mut exp) = expires_at else {
        return false;
    };
    if exp > 1_000_000_000_000 {
        exp /= 1000;
    }
    exp <= chrono::Utc::now().timestamp() + 60
}

async fn run_minimax_code_chat(
    account_id: &str,
    model: &str,
    prompt: &str,
    on_delta: impl Fn(String) + Send + Sync + 'static,
) -> Result<PelicanChatOutput, String> {
    let mut account = crate::modules::minimax_code_account::load_account(account_id)
        .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
    if unix_expired(account.expires_at) && account.refresh_token.is_some() {
        account = crate::modules::minimax_code_account::refresh_account_token(account_id).await?;
    }
    let client = build_http_client()?;
    let mut refreshed = false;
    loop {
        let token = account.access_token.trim().to_string();
        if token.is_empty() {
            return Err("pelican.error.accountUnavailable".into());
        }
        let mut headers = HeaderMap::new();
        let mut auth = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|_| "Invalid MiniMax token".to_string())?;
        auth.set_sensitive(true);
        headers.insert(AUTHORIZATION, auth);
        let base = minimax_api_base(account.region.as_deref().unwrap_or(""));
        match stream_anthropic_messages(&client, base, headers, model, prompt, &[&token], &on_delta).await {
            Err(error) if error.starts_with("HTTP 401") && !refreshed && account.refresh_token.is_some() => {
                refreshed = true;
                account = crate::modules::minimax_code_account::refresh_account_token(account_id).await?;
            }
            other => return other,
        }
    }
}

// ---------------------------------------------------------------------------
// Zed (cloud.zed.dev LLM token -> /completions, newline-delimited events)
// ---------------------------------------------------------------------------

async fn run_zed_chat(
    account_id: &str,
    model: &str,
    prompt: &str,
    on_delta: impl Fn(String) + Send + Sync + 'static,
) -> Result<PelicanChatOutput, String> {
    let stored = crate::modules::zed_account::load_stored_account(account_id)
        .ok_or_else(|| "pelican.error.accountUnavailable".to_string())?;
    let access_token = stored.access_token.trim().to_string();
    if access_token.is_empty() {
        return Err("pelican.error.accountUnavailable".into());
    }
    let authorization = format!("{} {}", stored.public_account.user_id.trim(), access_token);
    let client = build_http_client()?;
    let secrets = [access_token.as_str()];

    let token_response = timeout(
        Duration::from_secs(30),
        client
            .post("https://cloud.zed.dev/client/llm_tokens")
            .header("Authorization", &authorization)
            .header(CONTENT_TYPE, "application/json")
            .send(),
    )
    .await
    .map_err(|_| "PELICAN_TIMEOUT: stage=Zed LLM token".to_string())?
    .map_err(|e| redact_secrets(e.without_url().to_string(), &secrets))?;
    if !token_response.status().is_success() {
        let status = token_response.status().as_u16();
        let raw = read_bounded_body(token_response).await.unwrap_or_default();
        return Err(format!(
            "HTTP {status}: {}",
            extract_error_message(&redact_secrets(raw, &secrets))
        ));
    }
    let token_body: Value = token_response
        .json()
        .await
        .map_err(|e| redact_secrets(e.without_url().to_string(), &secrets))?;
    let llm_token = token_body
        .get("token")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "Zed did not return an LLM token".to_string())?;
    let secrets = [access_token.as_str(), llm_token.as_str()];

    let body = json!({
        "thread_id": null,
        "prompt_id": null,
        "provider": "anthropic",
        "model": model,
        "provider_request": {
            "model": model,
            "max_tokens": 16384,
            "system": PELICAN_DELIVERY_INSTRUCTIONS,
            "messages": [
                { "role": "user", "content": [{ "type": "text", "text": prompt }] }
            ],
            "stream": true
        }
    });
    let response = timeout(
        Duration::from_secs(300),
        client
            .post("https://cloud.zed.dev/completions")
            .bearer_auth(&llm_token)
            .header("x-zed-version", "0.215.0")
            .json(&body)
            .send(),
    )
    .await
    .map_err(|_| "PELICAN_TIMEOUT: stage=waiting for Zed headers".to_string())?
    .map_err(|e| redact_secrets(e.without_url().to_string(), &secrets))?;
    let status = response.status();
    if !status.is_success() {
        let raw = read_bounded_body(response).await.unwrap_or_default();
        return Err(format!(
            "HTTP {}: {}",
            status.as_u16(),
            extract_error_message(&redact_secrets(raw, &secrets))
        ));
    }

    let mut stream = response.bytes_stream();
    let mut pending: Vec<u8> = Vec::new();
    let mut reply = String::new();
    let mut received = 0usize;
    while let Some(chunk) = timeout(IDLE_TIMEOUT, stream.next())
        .await
        .map_err(|_| "PELICAN_TIMEOUT: stage=reading Zed stream".to_string())?
    {
        let chunk = chunk.map_err(|e| redact_secrets(e.without_url().to_string(), &secrets))?;
        received = received.saturating_add(chunk.len());
        if received > MAX_RESPONSE_BYTES {
            return Err("PELICAN_RESPONSE_TOO_LARGE".into());
        }
        pending.extend_from_slice(&chunk);
        while let Some(pos) = pending.iter().position(|b| *b == b'\n') {
            let line = String::from_utf8_lossy(&pending[..pos]).trim().to_string();
            pending.drain(..=pos);
            zed_process_line(&line, &mut reply, &on_delta)
                .map_err(|err| redact_secrets(err, &secrets))?;
        }
    }
    let tail = String::from_utf8_lossy(&pending).trim().to_string();
    zed_process_line(&tail, &mut reply, &on_delta)
        .map_err(|err| redact_secrets(err, &secrets))?;
    if reply.trim().is_empty() {
        return Err("PELICAN_STREAM_INCOMPLETE: Zed stream contained no text".into());
    }
    Ok(PelicanChatOutput {
        uses_official_authorization: false,
        reply,
        usage: None,
        response_id: None,
        response_model: Some(model.to_string()),
        quota: None,
    })
}

fn zed_process_line(line: &str, reply: &mut String, on_delta: &impl Fn(String)) -> Result<(), String> {
    if line.is_empty() {
        return Ok(());
    }
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return Ok(());
    };
    // Zed wraps provider events; accept both wrapped and bare shapes.
    let event = value.get("event").unwrap_or(&value);
    match event.get("type").and_then(Value::as_str) {
        Some("content_block_delta") => {
            if let Some(text) = event.pointer("/delta/text").and_then(Value::as_str) {
                if !text.is_empty() {
                    reply.push_str(text);
                    on_delta(text.to_string());
                }
            }
        }
        Some("error") => {
            let message = event
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or("Zed upstream error");
            return Err(truncate_text(message, 1000));
        }
        _ => {}
    }
    if value.get("status").and_then(Value::as_str) == Some("failed") {
        let message = value
            .pointer("/failed/message")
            .or_else(|| value.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("Zed request failed");
        return Err(truncate_text(message, 1000));
    }
    Ok(())
}

const PLATFORM_MODELS_CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const MODEL_DISCOVERY_BUDGET: Duration = Duration::from_secs(10);

static MODEL_DISCOVERY_CLIENT: std::sync::LazyLock<reqwest::Client> =
    std::sync::LazyLock::new(|| {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(8))
            .pool_idle_timeout(Duration::from_secs(90))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    });

#[derive(Clone)]
struct CachedPlatformModels {
    models: Vec<PelicanModelOption>,
    fetched_at: std::time::Instant,
}

type ModelCacheMap = std::collections::HashMap<String, CachedPlatformModels>;
type ModelLockMap =
    std::collections::HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>;

static PLATFORM_MODELS_CACHE: std::sync::LazyLock<std::sync::Mutex<ModelCacheMap>> =
    std::sync::LazyLock::new(Default::default);

static PLATFORM_MODELS_LOCKS: std::sync::LazyLock<std::sync::Mutex<ModelLockMap>> =
    std::sync::LazyLock::new(Default::default);

fn normalize_model_options(options: Vec<PelicanModelOption>) -> Vec<PelicanModelOption> {
    let mut deduped: Vec<PelicanModelOption> = Vec::with_capacity(options.len());
    let mut seen_ids = std::collections::HashSet::new();
    for item in options {
        let id = item.id.trim().to_string();
        if id.is_empty() || !seen_ids.insert(id.clone()) {
            continue;
        }
        let label = item.label.trim().to_string();
        deduped.push(PelicanModelOption {
            label: if label.is_empty() { id.clone() } else { label },
            id,
            recommended: item.recommended,
        });
    }

    let mut label_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for item in &deduped {
        *label_counts
            .entry(item.label.to_ascii_lowercase())
            .or_insert(0) += 1;
    }
    for item in &mut deduped {
        let key = item.label.to_ascii_lowercase();
        if label_counts.get(&key).copied().unwrap_or(0) > 1
            && key != item.id.to_ascii_lowercase()
        {
            item.label = format!("{} ({})", item.label, item.id);
        }
    }
    deduped
}

fn cache_get_fresh(
    cache: &std::sync::Mutex<ModelCacheMap>,
    key: &str,
    ttl: Duration,
) -> Option<Vec<PelicanModelOption>> {
    let guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .get(key)
        .filter(|entry| entry.fetched_at.elapsed() < ttl)
        .map(|entry| entry.models.clone())
}

fn cache_get_any(
    cache: &std::sync::Mutex<ModelCacheMap>,
    key: &str,
) -> Option<Vec<PelicanModelOption>> {
    let guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    guard.get(key).map(|entry| entry.models.clone())
}

fn cache_put(
    cache: &std::sync::Mutex<ModelCacheMap>,
    key: String,
    models: Vec<PelicanModelOption>,
) {
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    guard.insert(
        key,
        CachedPlatformModels {
            models,
            fetched_at: std::time::Instant::now(),
        },
    );
}

fn lock_for_key(
    locks: &std::sync::Mutex<ModelLockMap>,
    key: &str,
) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    let mut guard = locks.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .entry(key.to_string())
        .or_insert_with(|| std::sync::Arc::new(tokio::sync::Mutex::new(())))
        .clone()
}

async fn cached_or_fetch_models_in<F, Fut, G>(
    cache: &std::sync::Mutex<ModelCacheMap>,
    locks: &std::sync::Mutex<ModelLockMap>,
    cache_key: &str,
    ttl: Duration,
    force_refresh: bool,
    fetcher: F,
    fallback: G,
) -> Vec<PelicanModelOption>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Option<(Vec<PelicanModelOption>, bool)>>,
    G: FnOnce() -> Vec<PelicanModelOption>,
{
    if !force_refresh {
        if let Some(hit) = cache_get_fresh(cache, cache_key, ttl) {
            return hit;
        }
    }

    let key_lock = lock_for_key(locks, cache_key);
    let _guard = key_lock.lock().await;

    if !force_refresh {
        if let Some(hit) = cache_get_fresh(cache, cache_key, ttl) {
            return hit;
        }
    }

    if let Some((raw, is_live)) = fetcher().await {
        let normalized = normalize_model_options(raw);
        if !normalized.is_empty() {
            if is_live {
                cache_put(cache, cache_key.to_string(), normalized.clone());
                return normalized;
            }
            if let Some(stale) = cache_get_any(cache, cache_key) {
                return stale;
            }
            return normalized;
        }
    }

    if let Some(stale) = cache_get_any(cache, cache_key) {
        return stale;
    }

    normalize_model_options(fallback())
}

fn token_is_expired(expires_at: Option<i64>, margin_secs: i64) -> bool {
    let Some(mut exp) = expires_at else {
        return false;
    };
    if exp <= 0 {
        return false;
    }
    if exp > 1_000_000_000_000 {
        exp /= 1000;
    }
    exp <= chrono::Utc::now().timestamp() + margin_secs
}

struct AcpModelCandidate {
    account: OwnedAcpAccount,
    expires_at: Option<i64>,
    has_refresh_token: bool,
    last_used: i64,
}

fn acp_scope(enterprise_id: Option<&str>) -> String {
    enterprise_id
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or("personal")
        .to_string()
}

fn collect_acp_model_candidates(
    platform: &str,
    preferred_account_id: Option<&str>,
) -> (String, Vec<AcpModelCandidate>) {
    let preferred = preferred_account_id
        .map(str::trim)
        .filter(|v| !v.is_empty());

    let mut all: Vec<AcpModelCandidate> = match platform {
        "workbuddy" => crate::modules::workbuddy_account::list_accounts()
            .into_iter()
            .filter(|a| {
                !a.access_token.trim().is_empty()
                    || a.refresh_token
                        .as_deref()
                        .is_some_and(|v| !v.trim().is_empty())
            })
            .map(|a| AcpModelCandidate {
                account: OwnedAcpAccount {
                    id: a.id,
                    access_token: a.access_token,
                    uid: a.uid,
                    enterprise_id: a.enterprise_id,
                    domain: a.domain,
                    base_url: WORKBUDDY_WEB_ENDPOINT,
                },
                expires_at: a.expires_at,
                has_refresh_token: a
                    .refresh_token
                    .as_deref()
                    .is_some_and(|v| !v.trim().is_empty()),
                last_used: a.last_used,
            })
            .collect(),
        "codebuddy_cn" => crate::modules::codebuddy_cn_account::list_accounts()
            .into_iter()
            .filter(|a| {
                !a.access_token.trim().is_empty()
                    || a.refresh_token
                        .as_deref()
                        .is_some_and(|v| !v.trim().is_empty())
            })
            .map(|a| AcpModelCandidate {
                account: OwnedAcpAccount {
                    id: a.id,
                    access_token: a.access_token,
                    uid: a.uid,
                    enterprise_id: a.enterprise_id,
                    domain: a.domain,
                    base_url: CODEBUDDY_CN_WEB_ENDPOINT,
                },
                expires_at: a.expires_at,
                has_refresh_token: a
                    .refresh_token
                    .as_deref()
                    .is_some_and(|v| !v.trim().is_empty()),
                last_used: a.last_used,
            })
            .collect(),
        "codebuddy" => crate::modules::codebuddy_account::list_accounts()
            .into_iter()
            .filter(|a| {
                !a.access_token.trim().is_empty()
                    || a.refresh_token
                        .as_deref()
                        .is_some_and(|v| !v.trim().is_empty())
            })
            .map(|a| AcpModelCandidate {
                account: OwnedAcpAccount {
                    id: a.id,
                    access_token: a.access_token,
                    uid: a.uid,
                    enterprise_id: a.enterprise_id,
                    domain: a.domain,
                    base_url: CODEBUDDY_WEB_ENDPOINT,
                },
                expires_at: a.expires_at,
                has_refresh_token: a
                    .refresh_token
                    .as_deref()
                    .is_some_and(|v| !v.trim().is_empty()),
                last_used: a.last_used,
            })
            .collect(),
        "workbuddy_ai" => crate::modules::workbuddy_ai_account::list()
            .unwrap_or_default()
            .into_iter()
            .filter(|a| {
                !a.access_token.trim().is_empty()
                    || a.refresh_token
                        .as_deref()
                        .is_some_and(|v| !v.trim().is_empty())
                    || a.auth_raw.is_some()
            })
            .map(|a| AcpModelCandidate {
                account: OwnedAcpAccount {
                    id: a.id,
                    access_token: a.access_token,
                    uid: a.uid,
                    enterprise_id: a.enterprise_id,
                    domain: a.domain,
                    base_url: WORKBUDDY_AI_WEB_ENDPOINT,
                },
                expires_at: a.expires_at,
                has_refresh_token: a
                    .refresh_token
                    .as_deref()
                    .is_some_and(|v| !v.trim().is_empty())
                    || a.auth_raw.is_some(),
                last_used: a.last_used,
            })
            .collect(),
        _ => Vec::new(),
    };

    if all.is_empty() {
        return ("personal".to_string(), all);
    }

    let target_scope = preferred
        .and_then(|id| all.iter().find(|c| c.account.id == id))
        .map(|c| acp_scope(c.account.enterprise_id.as_deref()))
        .unwrap_or_else(|| acp_scope(all[0].account.enterprise_id.as_deref()));

    all.retain(|c| acp_scope(c.account.enterprise_id.as_deref()) == target_scope);
    all.sort_by(|left, right| {
        let left_fresh =
            !left.account.access_token.trim().is_empty() && !token_is_expired(left.expires_at, 30);
        let right_fresh =
            !right.account.access_token.trim().is_empty() && !token_is_expired(right.expires_at, 30);
        let left_preferred = preferred.is_some_and(|id| left.account.id == id);
        let right_preferred = preferred.is_some_and(|id| right.account.id == id);

        right_fresh
            .cmp(&left_fresh)
            .then_with(|| right_preferred.cmp(&left_preferred))
            .then_with(|| right.last_used.cmp(&left.last_used))
    });

    let mut selected: Vec<AcpModelCandidate> = Vec::with_capacity(3);
    for candidate in all {
        if selected.len() < 3 {
            selected.push(candidate);
        } else if preferred.is_some_and(|id| candidate.account.id == id)
            && !selected.iter().any(|c| c.account.id == candidate.account.id)
        {
            selected.pop();
            selected.push(candidate);
            break;
        }
    }
    (target_scope, selected)
}

async fn refresh_acp_account_for_models(
    platform: &str,
    account_id: &str,
) -> Option<OwnedAcpAccount> {
    match platform {
        "workbuddy" => {
            let refreshed =
                crate::modules::workbuddy_account::refresh_account_token(account_id)
                    .await
                    .ok()?;
            Some(OwnedAcpAccount {
                id: refreshed.id,
                access_token: refreshed.access_token,
                uid: refreshed.uid,
                enterprise_id: refreshed.enterprise_id,
                domain: refreshed.domain,
                base_url: WORKBUDDY_WEB_ENDPOINT,
            })
        }
        "codebuddy_cn" => {
            let refreshed =
                crate::modules::codebuddy_cn_account::refresh_account_token(account_id)
                    .await
                    .ok()?;
            Some(OwnedAcpAccount {
                id: refreshed.id,
                access_token: refreshed.access_token,
                uid: refreshed.uid,
                enterprise_id: refreshed.enterprise_id,
                domain: refreshed.domain,
                base_url: CODEBUDDY_CN_WEB_ENDPOINT,
            })
        }
        "codebuddy" => {
            let refreshed =
                crate::modules::codebuddy_account::refresh_account_token(account_id)
                    .await
                    .ok()?;
            Some(OwnedAcpAccount {
                id: refreshed.id,
                access_token: refreshed.access_token,
                uid: refreshed.uid,
                enterprise_id: refreshed.enterprise_id,
                domain: refreshed.domain,
                base_url: CODEBUDDY_WEB_ENDPOINT,
            })
        }
        "workbuddy_ai" => {
            let refreshed = crate::commands::workbuddy_ai::refresh_workbuddy_ai_token(
                account_id.to_string(),
            )
            .await
            .ok()?;
            Some(OwnedAcpAccount {
                id: refreshed.id,
                access_token: refreshed.access_token,
                uid: refreshed.uid,
                enterprise_id: refreshed.enterprise_id,
                domain: refreshed.domain,
                base_url: WORKBUDDY_AI_WEB_ENDPOINT,
            })
        }
        _ => None,
    }
}

fn map_workbuddy_models(
    models: Vec<workbuddy_model_probe::WorkbuddyCloudModel>,
) -> Vec<PelicanModelOption> {
    models
        .into_iter()
        .map(|m| PelicanModelOption {
            label: m
                .name
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| m.id.clone()),
            id: m.id,
            recommended: Some(m.is_default),
        })
        .collect()
}

async fn fetch_acp_platform_models(
    platform: &str,
    candidates: Vec<AcpModelCandidate>,
) -> Option<(Vec<PelicanModelOption>, bool)> {
    if candidates.is_empty() {
        return None;
    }
    timeout(MODEL_DISCOVERY_BUDGET, async {
        for candidate in &candidates {
            if candidate.account.access_token.trim().is_empty() {
                continue;
            }
            let probe = candidate.account.as_probe();
            if let Ok(models) = workbuddy_model_probe::fetch_cloud_models_for_timeout(
                candidate.account.base_url,
                &probe,
                Duration::from_secs(6),
            )
            .await
            {
                if !models.is_empty() {
                    return Some((map_workbuddy_models(models), true));
                }
            }
        }

        if let Some(refreshable) = candidates.iter().find(|c| c.has_refresh_token) {
            if let Some(refreshed) =
                refresh_acp_account_for_models(platform, &refreshable.account.id).await
            {
                let probe = refreshed.as_probe();
                if let Ok(models) = workbuddy_model_probe::fetch_cloud_models_for_timeout(
                    refreshed.base_url,
                    &probe,
                    Duration::from_secs(5),
                )
                .await
                {
                    if !models.is_empty() {
                        return Some((map_workbuddy_models(models), true));
                    }
                }
            }
        }
        None
    })
    .await
    .ok()
    .flatten()
}

fn collect_kiro_model_candidates(preferred_account_id: Option<&str>) -> (String, Vec<String>) {
    let preferred = preferred_account_id
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let mut accounts = crate::modules::kiro_account::list_accounts();
    accounts.retain(|a| !a.access_token.trim().is_empty() || a.refresh_token.is_some());
    accounts.sort_by(|left, right| {
        let left_pref = preferred.is_some_and(|id| left.id == id);
        let right_pref = preferred.is_some_and(|id| right.id == id);
        let left_fresh = !kiro_token_expired(left);
        let right_fresh = !kiro_token_expired(right);
        right_pref
            .cmp(&left_pref)
            .then_with(|| right_fresh.cmp(&left_fresh))
            .then_with(|| right.last_used.cmp(&left.last_used))
    });
    let kiro_scope = |a: &crate::models::kiro::KiroAccount| {
        let (region, arn) = kiro_region(a);
        format!("{region}:{}", if arn.is_some() { "idc" } else { "std" })
    };
    let scope = accounts
        .first()
        .map(&kiro_scope)
        .unwrap_or_else(|| "default".to_string());
    accounts.retain(|a| kiro_scope(a) == scope);
    let ids = accounts.into_iter().take(2).map(|a| a.id).collect();
    (scope, ids)
}

fn collect_copilot_model_candidates(
    preferred_account_id: Option<&str>,
) -> (String, Vec<crate::models::github_copilot::GitHubCopilotAccount>) {
    let preferred = preferred_account_id
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let mut accounts = crate::modules::github_copilot_account::list_accounts();
    accounts.retain(|a| {
        !a.copilot_token.trim().is_empty() || !a.github_access_token.trim().is_empty()
    });
    accounts.sort_by(|left, right| {
        let left_pref = preferred.is_some_and(|id| left.id == id);
        let right_pref = preferred.is_some_and(|id| right.id == id);
        right_pref
            .cmp(&left_pref)
            .then_with(|| right.last_used.cmp(&left.last_used))
    });
    let copilot_scope = |a: &crate::models::github_copilot::GitHubCopilotAccount| {
        a.copilot_plan
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(&a.id)
            .to_string()
    };
    let scope = accounts
        .first()
        .map(&copilot_scope)
        .unwrap_or_else(|| "default".to_string());
    accounts.retain(|a| copilot_scope(a) == scope);
    accounts.truncate(2);
    (scope, accounts)
}

pub async fn list_platform_models(
    platform: &str,
    account_id: Option<&str>,
) -> Result<Vec<PelicanModelOption>, String> {
    list_platform_models_with_options(platform, account_id, false).await
}

pub async fn list_platform_models_with_options(
    platform: &str,
    account_id: Option<&str>,
    force_refresh: bool,
) -> Result<Vec<PelicanModelOption>, String> {
    let platform = normalize_platform(Some(platform))?;
    match platform.as_str() {
        "antigravity" => {
            let preferred = account_id.map(str::to_string);
            Ok(cached_or_fetch_models_in(
                &PLATFORM_MODELS_CACHE,
                &PLATFORM_MODELS_LOCKS,
                "antigravity:global",
                PLATFORM_MODELS_CACHE_TTL,
                force_refresh,
                move || async move {
                    let (models, is_live) = crate::modules::wakeup::fetch_available_models_fast(
                        preferred.as_deref(),
                        2,
                        Duration::from_secs(6),
                    )
                    .await
                    .ok()?;
                    let mapped = models
                        .into_iter()
                        .map(|m| PelicanModelOption {
                            id: m.id,
                            label: m.display_name,
                            recommended: m.recommended,
                        })
                        .collect();
                    Some((mapped, is_live))
                },
                || default_models_for("antigravity"),
            )
            .await)
        }
        "workbuddy" | "codebuddy_cn" | "codebuddy" | "workbuddy_ai" => {
            let (scope, candidates) = collect_acp_model_candidates(&platform, account_id);
            let cache_key = format!("{platform}:{scope}");
            let platform_owned = platform.clone();
            Ok(cached_or_fetch_models_in(
                &PLATFORM_MODELS_CACHE,
                &PLATFORM_MODELS_LOCKS,
                &cache_key,
                PLATFORM_MODELS_CACHE_TTL,
                force_refresh,
                move || async move {
                    fetch_acp_platform_models(&platform_owned, candidates).await
                },
                || default_models_for(&platform),
            )
            .await)
        }
        "kiro" => {
            let (scope, candidate_ids) = collect_kiro_model_candidates(account_id);
            let cache_key = format!("kiro:{scope}");
            Ok(cached_or_fetch_models_in(
                &PLATFORM_MODELS_CACHE,
                &PLATFORM_MODELS_LOCKS,
                &cache_key,
                PLATFORM_MODELS_CACHE_TTL,
                force_refresh,
                move || async move {
                    timeout(MODEL_DISCOVERY_BUDGET, async {
                        for id in candidate_ids {
                            if let Ok(models) = fetch_kiro_models(&id).await {
                                if !models.is_empty() {
                                    return Some((models, true));
                                }
                            }
                        }
                        None
                    })
                    .await
                    .ok()
                    .flatten()
                },
                || default_models_for("kiro"),
            )
            .await)
        }
        "github_copilot" => {
            let (scope, candidates) = collect_copilot_model_candidates(account_id);
            let cache_key = format!("github_copilot:{scope}");
            Ok(cached_or_fetch_models_in(
                &PLATFORM_MODELS_CACHE,
                &PLATFORM_MODELS_LOCKS,
                &cache_key,
                PLATFORM_MODELS_CACHE_TTL,
                force_refresh,
                move || async move {
                    timeout(MODEL_DISCOVERY_BUDGET, async {
                        for acc in candidates {
                            if let Ok(models) = fetch_github_copilot_models_for_account(&acc).await
                            {
                                if !models.is_empty() {
                                    return Some((models, true));
                                }
                            }
                        }
                        None
                    })
                    .await
                    .ok()
                    .flatten()
                },
                || default_models_for("github_copilot"),
            )
            .await)
        }
        "claude" => {
            let mut models = Vec::new();
            if let Some(id) = account_id.filter(|v| !v.trim().is_empty()) {
                if let Some(acc) = crate::modules::claude_account::load_account(id) {
                    for list in [acc.desktop_gateway_models, acc.api_model_catalog]
                        .into_iter()
                        .flatten()
                    {
                        for item in list {
                            let trimmed = item.trim();
                            if !trimmed.is_empty()
                                && !models.iter().any(|m: &PelicanModelOption| m.id == trimmed)
                            {
                                models.push(PelicanModelOption {
                                    id: trimmed.to_string(),
                                    label: trimmed.to_string(),
                                    recommended: None,
                                });
                            }
                        }
                    }
                }
            }
            if models.is_empty() {
                models = default_models_for("claude");
            }
            Ok(normalize_model_options(models))
        }
        "grok" => {
            let mut models = default_models_for("grok");
            if let Some(id) = account_id.filter(|v| !v.trim().is_empty()) {
                if let Some(acc) = crate::modules::grok_account::load_account(id) {
                    if let Some(api_model) = acc
                        .api_model
                        .as_deref()
                        .map(str::trim)
                        .filter(|v| !v.is_empty())
                    {
                        if !models.iter().any(|m| m.id == api_model) {
                            models.insert(
                                0,
                                PelicanModelOption {
                                    id: api_model.to_string(),
                                    label: api_model.to_string(),
                                    recommended: Some(true),
                                },
                            );
                        }
                    }
                }
            }
            Ok(normalize_model_options(models))
        }
        other => Ok(normalize_model_options(default_models_for(other))),
    }
}

async fn request_copilot_models(
    base: &str,
    token: &str,
) -> Result<Vec<PelicanModelOption>, (Option<u16>, String)> {
    let resp = MODEL_DISCOVERY_CLIENT
        .get(join_endpoint(base, "/models"))
        .timeout(Duration::from_secs(6))
        .bearer_auth(token)
        .header("Editor-Version", "vscode/1.99.0")
        .header("Editor-Plugin-Version", "copilot-chat/0.26.0")
        .header("Copilot-Integration-Id", "vscode-chat")
        .send()
        .await
        .map_err(|e| (None, e.without_url().to_string()))?;
    if !resp.status().is_success() {
        let code = resp.status().as_u16();
        return Err((Some(code), format!("HTTP {code}")));
    }
    let body: Value = resp.json().await.map_err(|e| (None, e.to_string()))?;
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if let Some(items) = body.get("data").and_then(Value::as_array) {
        for item in items {
            let id = item
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if id.is_empty() || !seen.insert(id.to_string()) {
                continue;
            }
            let model_picker = item
                .get("model_picker_enabled")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if !model_picker {
                continue;
            }
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(id);
            out.push(PelicanModelOption {
                id: id.to_string(),
                label: name.to_string(),
                recommended: None,
            });
        }
    }
    Ok(out)
}

async fn fetch_github_copilot_models_for_account(
    account: &crate::models::github_copilot::GitHubCopilotAccount,
) -> Result<Vec<PelicanModelOption>, String> {
    if !account.copilot_token.trim().is_empty() && !token_is_expired(account.copilot_expires_at, 60)
    {
        match request_copilot_models(DEFAULT_COPILOT_API_BASE, account.copilot_token.trim()).await {
            Ok(models) if !models.is_empty() => return Ok(models),
            Err((Some(401 | 403), _)) => {}
            Err((_, err)) if account.github_access_token.trim().is_empty() => return Err(err),
            _ => {}
        }
    }

    if account.github_access_token.trim().is_empty() {
        return Err("pelican.error.accountUnavailable".to_string());
    }

    let bundle =
        crate::modules::github_copilot_oauth::refresh_copilot_token(&account.github_access_token)
            .await?;
    let base = bundle
        .api_endpoint
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_COPILOT_API_BASE.to_string());
    request_copilot_models(&base, &bundle.token)
        .await
        .map_err(|(_, err)| err)
}

fn default_models_for(platform: &str) -> Vec<PelicanModelOption> {
    let list: &[(&str, &str)] = match platform {
        "antigravity" => &[
            ("gemini-3.1-pro-high", "Gemini 3.1 Pro (High)"),
            ("gemini-3.1-pro-low", "Gemini 3.1 Pro (Low)"),
            ("gemini-2.5-flash", "Gemini 2.5 Flash"),
            ("claude-sonnet-4-6", "Claude Sonnet 4.6"),
            ("claude-opus-4-6-thinking", "Claude Opus 4.6 (Thinking)"),
        ],
        "claude" => &[
            ("claude-sonnet-4-5", "Claude Sonnet 4.5"),
            ("claude-opus-4-5", "Claude Opus 4.5"),
            ("claude-sonnet-4-20250514", "Claude Sonnet 4"),
            ("claude-3-7-sonnet-20250219", "Claude 3.7 Sonnet"),
            ("claude-3-5-haiku-20241022", "Claude 3.5 Haiku"),
        ],
        "grok" => &[
            ("grok-4.7", "Grok 4.7"),
            ("grok-4.6", "Grok 4.6"),
            ("grok-4.5", "Grok 4.5"),
            ("grok-4.3", "Grok 4.3"),
        ],
        "gemini" => &[
            ("auto", "客户端默认模型"),
            ("gemini-2.5-pro", "Gemini 2.5 Pro"),
            ("gemini-2.5-flash", "Gemini 2.5 Flash"),
        ],
        "opencode" | "openclaw" | "hermes" | "kimi" | "pi" | "omp" => &[("auto", "客户端默认模型")],
        "zed" => &[
            ("claude-sonnet-4-5", "Claude Sonnet 4.5"),
            ("claude-haiku-4-5", "Claude Haiku 4.5"),
            ("claude-opus-4-5", "Claude Opus 4.5"),
        ],
        "minimaxcode" => &[
            ("MiniMax-M2", "MiniMax M2"),
            ("MiniMax-M2.1", "MiniMax M2.1"),
        ],
        "kiro" => &[
            ("auto", "Auto"),
            ("claude-sonnet-4.5", "Claude Sonnet 4.5"),
            ("claude-sonnet-4", "Claude Sonnet 4"),
            ("claude-haiku-4.5", "Claude Haiku 4.5"),
            ("claude-opus-4.5", "Claude Opus 4.5"),
        ],
        "zcode" => &[
            ("GLM-5.2", "GLM-5.2"),
            ("glm-5-turbo", "GLM-5 Turbo"),
            ("glm-4.7", "GLM-4.7"),
        ],
        "deepseek" => &[
            ("deepseek-chat", "DeepSeek Chat"),
            ("deepseek-reasoner", "DeepSeek Reasoner"),
            ("deepseek-flash", "DeepSeek V4.1 Flash"),
            ("deepseek-v4-pro", "DeepSeek V4 Pro"),
        ],
        "github_copilot" => &[
            ("gpt-4.1", "GPT-4.1"),
            ("gpt-4o", "GPT-4o"),
            ("claude-sonnet-4", "Claude Sonnet 4"),
            ("o3-mini", "o3-mini"),
            ("gemini-2.5-pro", "Gemini 2.5 Pro"),
        ],
        "workbuddy" | "codebuddy_cn" | "codebuddy" | "workbuddy_ai" => &[
            ("auto", "Auto"),
            ("claude-sonnet-4-5", "Claude Sonnet 4.5"),
            ("deepseek-v3.2", "DeepSeek V3.2"),
            ("gpt-5", "GPT-5"),
        ],
        "t3code" => &[
            ("gpt-6-astra", "GPT-6 Astra (Codex)"),
            ("gemini-2.5-pro", "Gemini 2.5 Pro (Antigravity)"),
            ("claude-sonnet-4-5", "Claude Sonnet 4.5 (Claude)"),
        ],
        _ => &[
            ("gpt-4.1", "GPT-4.1"),
            ("claude-sonnet-4-5", "Claude Sonnet 4.5"),
            ("deepseek-chat", "DeepSeek Chat"),
        ],
    };
    list.iter()
        .enumerate()
        .map(|(idx, (id, label))| PelicanModelOption {
            id: (*id).to_string(),
            label: (*label).to_string(),
            recommended: (idx == 0).then_some(true),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_supported_platforms_and_rejects_unknown() {
        assert_eq!(normalize_platform(None).unwrap(), "codex");
        assert_eq!(normalize_platform(Some("")).unwrap(), "codex");
        assert_eq!(normalize_platform(Some("github-copilot")).unwrap(), "github_copilot");
        assert_eq!(normalize_platform(Some("codebuddy-cn")).unwrap(), "codebuddy_cn");
        assert_eq!(normalize_platform(Some("trae-solo-cn")).unwrap(), "trae_solo_cn");
        assert!(normalize_platform(Some("unknown_platform")).is_err());

        assert!(supports_direct_accounts("codex"));
        assert!(supports_direct_accounts("antigravity"));
        assert!(supports_direct_accounts("claude"));
        assert!(supports_direct_accounts("grok"));
        assert!(supports_direct_accounts("zcode"));
        assert!(supports_direct_accounts("workbuddy"));
        assert!(supports_direct_accounts("codebuddy_cn"));
        assert!(supports_direct_accounts("codebuddy"));
        assert!(supports_direct_accounts("workbuddy_ai"));
        assert!(supports_direct_accounts("github_copilot"));
        assert!(supports_direct_accounts("t3code"));

        assert!(!supports_direct_accounts("cursor"));
        assert!(!supports_direct_accounts("windsurf"));
        assert!(supports_direct_accounts("kiro"));
        assert!(!supports_direct_accounts("qoder"));
        assert!(!supports_direct_accounts("trae"));
        assert!(supports_direct_accounts("zed"));
        assert!(supports_direct_accounts("minimaxcode"));
    }

    #[test]
    fn validates_custom_endpoint_and_strips_api_key_from_snapshot() {
        let cfg = CustomEndpointConfig {
            label: "My Relay".into(),
            base_url: "https://relay.example.com/v1/".into(),
            api_key: "sk-super-secret-12345".into(),
            wire_api: "chat_completions".into(),
            auth_scheme: Some("bearer".into()),
        };
        let snap = validate_custom_endpoint(&cfg).unwrap();
        assert_eq!(snap.label, "My Relay");
        assert_eq!(snap.base_url, "https://relay.example.com/v1");
        assert_eq!(snap.wire_api, "chat_completions");
        assert_eq!(snap.auth_scheme.as_deref(), Some("bearer"));
        let serialized = serde_json::to_string(&snap).unwrap();
        assert!(!serialized.contains("sk-super-secret-12345"));

        // Reject embedded credentials or invalid scheme
        let mut bad = cfg.clone();
        bad.base_url = "https://user:pass@relay.example.com/v1".into();
        assert!(validate_custom_endpoint(&bad).is_err());
        bad.base_url = "ftp://relay.example.com/v1".into();
        assert!(validate_custom_endpoint(&bad).is_err());
    }

    #[test]
    fn parses_t3code_composite_ids() {
        assert_eq!(
            parse_t3code_composite_id("t3code__codex__acc_123"),
            Some(("codex", "acc_123"))
        );
        assert_eq!(
            parse_t3code_composite_id("t3code__antigravity__user_a"),
            Some(("antigravity", "user_a"))
        );
        assert_eq!(
            parse_t3code_composite_id("t3code__claude__claude_abc"),
            Some(("claude", "claude_abc"))
        );
        assert_eq!(parse_t3code_composite_id("t3code__unknown__x"), None);
        assert_eq!(parse_t3code_composite_id("codex_123"), None);
    }

    #[test]
    fn joins_endpoints_without_duplicating_v1_or_suffix() {
        assert_eq!(
            join_endpoint("https://api.openai.com/v1", "/chat/completions"),
            "https://api.openai.com/v1/chat/completions"
        );
        assert_eq!(
            join_endpoint("https://api.anthropic.com", "/v1/messages"),
            "https://api.anthropic.com/v1/messages"
        );
        assert_eq!(
            join_endpoint("https://proxy.example.com/v1", "/v1/messages"),
            "https://proxy.example.com/v1/messages"
        );
        assert_eq!(
            join_endpoint("https://api.x.ai/v1/responses", "/responses"),
            "https://api.x.ai/v1/responses"
        );
    }

    #[test]
    fn decodes_openai_chat_sse_stream_and_usage() {
        let mut decoder = OpenAiChatSseDecoder::default();
        let deltas = std::cell::RefCell::new(Vec::new());
        let sse = concat!(
            "data: {\"id\":\"chatcmpl-1\",\"model\":\"gpt-4.1\",\"choices\":[{\"delta\":{\"content\":\"Hello \"}}]}\n\n",
            "data: {\"id\":\"chatcmpl-1\",\"model\":\"gpt-4.1\",\"choices\":[{\"delta\":{\"content\":\"world\"}}]}\n\n",
            "data: {\"id\":\"chatcmpl-1\",\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":5,\"total_tokens\":17}}\n\n",
            "data: [DONE]\n\n"
        );
        decoder
            .push(sse.as_bytes(), &|d| deltas.borrow_mut().push(d))
            .unwrap();
        let out = decoder.finish("gpt-4.1", &|_| {}).unwrap();
        assert_eq!(out.reply, "Hello world");
        assert_eq!(deltas.into_inner(), vec!["Hello ", "world"]);
        assert_eq!(out.response_id.as_deref(), Some("chatcmpl-1"));
        assert_eq!(out.usage.unwrap()["total_tokens"], 17);
    }

    #[test]
    fn decodes_anthropic_sse_stream_and_usage() {
        let mut decoder = AnthropicSseDecoder::default();
        let deltas = std::cell::RefCell::new(Vec::new());
        let sse = concat!(
            "event: message_start\n",
            "data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"model\":\"claude-sonnet-4-5\",\"usage\":{\"input_tokens\":25,\"output_tokens\":0}}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"<svg></svg>\"}}\n\n",
            "event: message_delta\n",
            "data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":10}}\n\n"
        );
        decoder
            .push(sse.as_bytes(), &|d| deltas.borrow_mut().push(d))
            .unwrap();
        let out = decoder.finish("claude-sonnet-4-5", &|_| {}).unwrap();
        assert_eq!(out.reply, "<svg></svg>");
        assert_eq!(deltas.into_inner(), vec!["<svg></svg>"]);
        assert_eq!(out.response_id.as_deref(), Some("msg_1"));
        assert_eq!(out.usage.unwrap()["total_tokens"], 35);
    }

    #[test]
    fn decodes_antigravity_cloud_code_sse_skipping_thoughts() {
        let mut decoder = AntigravitySseDecoder::default();
        let deltas = std::cell::RefCell::new(Vec::new());
        let sse = concat!(
            "data: {\"response\":{\"responseId\":\"ag_1\",\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"thinking...\",\"thought\":true},{\"text\":\"21\"}]}}],\"usageMetadata\":{\"promptTokenCount\":10,\"candidatesTokenCount\":3,\"totalTokenCount\":13}}}\n\n"
        );
        decoder
            .push(sse.as_bytes(), &|d| deltas.borrow_mut().push(d))
            .unwrap();
        let out = decoder.finish("gemini-2.5-pro", &|_| {}).unwrap();
        assert_eq!(out.reply, "21");
        assert_eq!(deltas.into_inner(), vec!["21"]);
        assert_eq!(out.response_id.as_deref(), Some("ag_1"));
        assert_eq!(out.usage.unwrap()["total_tokens"], 13);
    }

    #[test]
    fn redacts_secrets_from_error_strings() {
        let msg = redact_secrets("failed with Bearer sk-secret-9999".into(), &["sk-secret-9999"]);
        assert!(!msg.contains("sk-secret-9999"));
        assert!(msg.contains("[redacted]"));
    }

    #[test]
    fn normalizes_and_disambiguates_duplicate_model_labels() {
        let normalized = normalize_model_options(vec![
            PelicanModelOption {
                id: "auto".into(),
                label: "Auto".into(),
                recommended: Some(true),
            },
            PelicanModelOption {
                id: "hy4-flash".into(),
                label: "Hy4 flash".into(),
                recommended: Some(false),
            },
            PelicanModelOption {
                id: "hy4-flash-free".into(),
                label: "Hy4 flash".into(),
                recommended: Some(false),
            },
            PelicanModelOption {
                id: "hy4-flash".into(),
                label: "Duplicate ID ignored".into(),
                recommended: None,
            },
            PelicanModelOption {
                id: "   ".into(),
                label: "Empty ID ignored".into(),
                recommended: None,
            },
        ]);
        assert_eq!(normalized.len(), 3);
        assert_eq!(normalized[0].label, "Auto");
        assert_eq!(normalized[1].label, "Hy4 flash (hy4-flash)");
        assert_eq!(normalized[2].label, "Hy4 flash (hy4-flash-free)");
    }

    #[tokio::test]
    async fn caches_live_models_coalesces_requests_and_keeps_stale_on_failure() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let cache = std::sync::Mutex::new(ModelCacheMap::new());
        let locks = std::sync::Mutex::new(ModelLockMap::new());
        let calls = std::sync::Arc::new(AtomicUsize::new(0));

        // 1. Cold miss -> invokes fetcher and caches live result
        let calls1 = calls.clone();
        let first = cached_or_fetch_models_in(
            &cache,
            &locks,
            "workbuddy:personal",
            Duration::from_secs(60),
            false,
            move || async move {
                calls1.fetch_add(1, Ordering::SeqCst);
                Some((
                    vec![PelicanModelOption {
                        id: "auto".into(),
                        label: "Auto".into(),
                        recommended: Some(true),
                    }],
                    true,
                ))
            },
            || default_models_for("workbuddy"),
        )
        .await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].id, "auto");

        // 2. Warm hit -> returns immediately without invoking fetcher
        let calls2 = calls.clone();
        let second = cached_or_fetch_models_in(
            &cache,
            &locks,
            "workbuddy:personal",
            Duration::from_secs(60),
            false,
            move || async move {
                calls2.fetch_add(1, Ordering::SeqCst);
                None
            },
            || default_models_for("workbuddy"),
        )
        .await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(second[0].id, "auto");

        // 3. Force refresh fails -> falls back to stale live cache, NOT tiny static fallback
        let calls3 = calls.clone();
        let third = cached_or_fetch_models_in(
            &cache,
            &locks,
            "workbuddy:personal",
            Duration::from_secs(60),
            true,
            move || async move {
                calls3.fetch_add(1, Ordering::SeqCst);
                None
            },
            || default_models_for("workbuddy"),
        )
        .await;
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(third.len(), 1);
        assert_eq!(third[0].id, "auto");

        // 4. Cold miss failure does NOT poison cache -> subsequent call retries live fetcher
        let calls4 = calls.clone();
        let fallback_only = cached_or_fetch_models_in(
            &cache,
            &locks,
            "workbuddy:empty",
            Duration::from_secs(60),
            false,
            move || async move {
                calls4.fetch_add(1, Ordering::SeqCst);
                None
            },
            || default_models_for("workbuddy"),
        )
        .await;
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert_eq!(fallback_only[0].id, "auto");

        let calls5 = calls.clone();
        let recovered = cached_or_fetch_models_in(
            &cache,
            &locks,
            "workbuddy:empty",
            Duration::from_secs(60),
            false,
            move || async move {
                calls5.fetch_add(1, Ordering::SeqCst);
                Some((
                    vec![PelicanModelOption {
                        id: "hy4".into(),
                        label: "Hy4".into(),
                        recommended: Some(true),
                    }],
                    true,
                ))
            },
            || default_models_for("workbuddy"),
        )
        .await;
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        assert_eq!(recovered[0].id, "hy4");
    }

    #[test]
    fn parse_openai_chat_json_surfaces_nonzero_business_code_errors() {
        let err = parse_openai_chat_json(
            r#"{"code":10085,"msg":"missing client header"}"#,
            "hy4std",
            &|_| {},
        )
        .err()
        .expect("nonzero code must error");
        assert!(err.contains("10085"), "{err}");
        assert!(err.contains("missing client header"), "{err}");
    }

    #[tokio::test]
    async fn buddy_chat_prefers_direct_v2_chat_completions_with_heartbeats_and_usage() {
        use axum::{http::header::CONTENT_TYPE, response::IntoResponse, routing::post, Router};
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };

        let acp_hits = Arc::new(AtomicUsize::new(0));
        let acp_hits_route = Arc::clone(&acp_hits);
        let app = Router::new()
            .route(
                "/v2/chat/completions",
                post(|| async {
                    let body = concat!(
                        ": heartbeat\n",
                        "data: {\"id\":\"cmb-1\",\"model\":\"hy4\",\"choices\":[{\"delta\":{\"reasoning_content\":\"thinking...\",\"content\":\"\"}}]}\n\n",
                        "data: {\"id\":\"cmb-1\",\"model\":\"hy4\",\"choices\":[{\"delta\":{\"content\":\"<!DOCTYPE html>\"}}]}\n\n",
                        "data: {\"id\":\"cmb-1\",\"model\":\"hy4\",\"choices\":[{\"delta\":{\"content\":\"<html><body>ok</body></html>\"}}],\"usage\":{\"prompt_tokens\":68,\"completion_tokens\":479,\"total_tokens\":547}}\n\n",
                        "data: [DONE]\n\n"
                    );
                    ([(CONTENT_TYPE, "text/event-stream")], body).into_response()
                }),
            )
            .route(
                "/console/as/conversations/",
                post(move || {
                    let hits = Arc::clone(&acp_hits_route);
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        axum::http::StatusCode::INTERNAL_SERVER_ERROR
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let account = OwnedAcpAccount {
            id: "wb-test".into(),
            access_token: "synthetic-wb-token".into(),
            uid: Some("uid-1".into()),
            enterprise_id: None,
            domain: Some("www.workbuddy.cn".into()),
            base_url: WORKBUDDY_WEB_ENDPOINT,
        };
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let (_tx, cancel) = watch::channel(false);
        let streamed = std::sync::Mutex::new(String::new());
        let out = run_buddy_chat_at(
            &client,
            &format!("{base}/v2"),
            &base,
            &account,
            "hy4std",
            "Create HTML",
            cancel,
            &|d| streamed.lock().unwrap().push_str(&d),
        )
        .await
        .expect("direct chat should succeed");
        server.abort();

        assert_eq!(acp_hits.load(Ordering::SeqCst), 0);
        assert_eq!(out.reply, "<!DOCTYPE html><html><body>ok</body></html>");
        assert_eq!(streamed.into_inner().unwrap(), out.reply);
        assert_eq!(out.response_model.as_deref(), Some("hy4"));
        assert_eq!(out.usage.unwrap()["total_tokens"], 547);
    }

    #[tokio::test]
    async fn buddy_chat_falls_back_to_acp_on_direct_404_and_cleans_up() {
        use axum::{
            body::Body,
            http::{header::CONTENT_TYPE, HeaderMap, StatusCode},
            response::IntoResponse,
            routing::{get, post},
            Json, Router,
        };
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc, Mutex,
        };

        let deleted = Arc::new(AtomicUsize::new(0));
        let deleted_route = Arc::clone(&deleted);
        let (get_tx, get_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let get_rx = Arc::new(Mutex::new(Some(get_rx)));
        let get_tx_post = get_tx.clone();

        let app = Router::new()
            .route(
                "/v2/chat/completions",
                post(|| async { (StatusCode::NOT_FOUND, "not found") }),
            )
            .route(
                "/console/as/conversations/",
                post(|| async { Json(json!({"code":0,"data":{"id":"conv-fb"}})) }),
            )
            .route(
                "/console/as/conversations/conv-fb/session",
                get(|headers: HeaderMap| async move {
                    Json(json!({"data":{"link":format!("http://{}/acp", headers["host"].to_str().unwrap()),"token":"stok","sessionId":"conv-fb"}}))
                }),
            )
            .route(
                "/console/as/conversations/conv-fb/delete",
                post(move || {
                    let deleted = Arc::clone(&deleted_route);
                    async move {
                        deleted.fetch_add(1, Ordering::SeqCst);
                        StatusCode::NO_CONTENT
                    }
                }),
            )
            .route(
                "/acp",
                get(move || {
                    let rx = get_rx.lock().unwrap().take().unwrap();
                    async move {
                        let stream = futures_util::stream::unfold(rx, |mut rx| async {
                            let msg = rx.recv().await?;
                            Some((Ok::<_, std::io::Error>(msg), rx))
                        });
                        ([(CONTENT_TYPE, "text/event-stream")], Body::from_stream(stream))
                            .into_response()
                    }
                })
                .post(move |Json(body): Json<Value>| {
                    let tx = get_tx_post.clone();
                    async move {
                        if body["method"] == "session/prompt" {
                            let _ = tx.send("data: {\"params\":{\"sessionId\":\"conv-fb\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"<svg/>\"}}}}\n\n".into());
                            let _ = tx.send("data: {\"jsonrpc\":\"2.0\",\"id\":4,\"result\":{\"stopReason\":\"end_turn\",\"usage\":{\"model\":\"hy4\",\"outputTokens\":9}}}\n\n".into());
                        }
                        StatusCode::OK
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let account = OwnedAcpAccount {
            id: "wb-fb".into(),
            access_token: "synthetic-wb-token".into(),
            uid: Some("uid-1".into()),
            enterprise_id: None,
            domain: None,
            base_url: WORKBUDDY_WEB_ENDPOINT,
        };
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let (_tx, cancel) = watch::channel(false);
        let out = run_buddy_chat_at(
            &client,
            &format!("{base}/v2"),
            &base,
            &account,
            "hy4std",
            "Create SVG",
            cancel,
            &|_| {},
        )
        .await
        .expect("fallback ACP should succeed");
        server.abort();

        assert_eq!(out.reply, "<svg/>");
        assert_eq!(out.response_model.as_deref(), Some("hy4"));
        assert_eq!(out.usage.unwrap()["output_tokens"], 9);
        assert_eq!(deleted.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn buddy_chat_does_not_fallback_on_rate_limit_429() {
        use axum::{http::StatusCode, routing::post, Router};
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };

        let acp_hits = Arc::new(AtomicUsize::new(0));
        let acp_hits_route = Arc::clone(&acp_hits);
        let app = Router::new()
            .route(
                "/v2/chat/completions",
                post(|| async { (StatusCode::TOO_MANY_REQUESTS, r#"{"message":"超出频率限制"}"#) }),
            )
            .route(
                "/console/as/conversations/",
                post(move || {
                    let hits = Arc::clone(&acp_hits_route);
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        StatusCode::OK
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let account = OwnedAcpAccount {
            id: "wb-429".into(),
            access_token: "synthetic-wb-token".into(),
            uid: None,
            enterprise_id: None,
            domain: None,
            base_url: WORKBUDDY_WEB_ENDPOINT,
        };
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let (_tx, cancel) = watch::channel(false);
        let err = run_buddy_chat_at(
            &client,
            &format!("{base}/v2"),
            &base,
            &account,
            "hy4std",
            "Create SVG",
            cancel,
            &|_| {},
        )
        .await
        .err()
        .expect("429 should fail immediately");
        server.abort();

        assert_eq!(acp_hits.load(Ordering::SeqCst), 0);
        assert!(err.contains("429"), "{err}");
    }

    #[test]
    fn resolve_windows_cmd_shim_unwraps_npm_shim_and_rejects_traversal() {
        let dir = std::env::temp_dir().join(format!("pelican-shim-test-{}", uuid::Uuid::new_v4()));
        let script_dir = dir.join("node_modules").join("@demo").join("cli");
        std::fs::create_dir_all(&script_dir).unwrap();
        let script = script_dir.join("index.js");
        std::fs::write(&script, "console.log('ok');\n").unwrap();
        let shim = dir.join("demo.cmd");
        std::fs::write(
            &shim,
            "IF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n)\r\n\"%_prog%\" --no-warnings \"%dp0%\\node_modules\\@demo\\cli\\index.js\" %*\r\n",
        )
        .unwrap();
        let (program, prefix) = resolve_windows_cmd_shim(&shim).expect("npm shim should resolve");
        assert_eq!(program, std::path::PathBuf::from("node"));
        assert_eq!(
            prefix,
            vec![
                std::ffi::OsString::from("--no-warnings"),
                script.into_os_string(),
            ]
        );

        let sibling_node = dir.join("node.exe");
        std::fs::write(&sibling_node, b"").unwrap();
        let (program_with_node, _) =
            resolve_windows_cmd_shim(&shim).expect("shim should prefer sibling node.exe");
        assert_eq!(program_with_node, sibling_node);

        let outside = dir
            .parent()
            .unwrap()
            .join(format!("pelican-outside-{}.js", uuid::Uuid::new_v4()));
        let _ = std::fs::write(&outside, "");
        let escape_shim = dir.join("escape.cmd");
        std::fs::write(
            &escape_shim,
            format!(
                "SET \"_prog=node\"\r\n\"%_prog%\" \"%dp0%\\..\\{}\" %*\r\n",
                outside.file_name().unwrap().to_string_lossy()
            ),
        )
        .unwrap();
        assert!(resolve_windows_cmd_shim(&escape_shim).is_none());
        let _ = std::fs::remove_file(&outside);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn windows_fallback_ps_script_avoids_raw_interpolation() {
        use base64::Engine;
        assert!(WINDOWS_BATCH_FALLBACK_PS_SCRIPT.is_ascii());
        assert!(WINDOWS_BATCH_FALLBACK_PS_SCRIPT.contains("PELICAN_LAUNCH_PAYLOAD_B64"));
        assert!(WINDOWS_BATCH_FALLBACK_PS_SCRIPT.contains("ConvertFrom-Json"));
        assert!(!WINDOWS_BATCH_FALLBACK_PS_SCRIPT.contains('\u{2018}'));
        assert!(!WINDOWS_BATCH_FALLBACK_PS_SCRIPT.contains('\u{2019}'));
        let encoded = encode_powershell_utf16le(WINDOWS_BATCH_FALLBACK_PS_SCRIPT);
        assert!(encoded.len() < 4_000);
        let raw = base64::engine::general_purpose::STANDARD
            .decode(&encoded)
            .expect("valid base64");
        let units: Vec<u16> = raw
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        assert_eq!(
            String::from_utf16(&units).unwrap(),
            WINDOWS_BATCH_FALLBACK_PS_SCRIPT
        );
        assert!(is_windows_batch_script(std::path::Path::new("gemini.CMD")));
        assert!(is_windows_batch_script(std::path::Path::new("tool.bat")));
        assert!(!is_windows_batch_script(std::path::Path::new("opencode.exe")));
    }
}
