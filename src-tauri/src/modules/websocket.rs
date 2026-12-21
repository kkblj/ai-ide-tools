//! WebSocket 服务模块
//! 提供本地 WebSocket 服务供 VS Code 扩展实时通信

use base64::{engine::general_purpose, Engine as _};
use futures_util::{SinkExt, StreamExt};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
#[cfg(target_os = "windows")]
use std::net::{IpAddr, Ipv4Addr};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, oneshot, Mutex, RwLock};
use tokio_tungstenite::tungstenite::Message;

use super::config::{get_preferred_port, init_server_status, PORT_RANGE};
use super::automation_protocol;

const WS_AUTH_TOKEN_BYTES: usize = 32;

/// 消息类型
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload")]
pub enum WsMessage {
    // ============ 事件通知（Tools -> 扩展） ============
    /// 服务就绪
    #[serde(rename = "event.ready")]
    Ready { version: String },

    /// 数据已变更，请刷新
    #[serde(rename = "event.data_changed")]
    DataChanged { source: String },

    /// 语言已变更
    #[serde(rename = "event.language_changed")]
    LanguageChanged { language: String, source: String },

    /// 账号切换完成
    #[serde(rename = "event.account_switched")]
    AccountSwitched { account_id: String, email: String },

    /// 切换账号错误
    #[serde(rename = "event.switch_error")]
    SwitchError { message: String },

    /// 唤醒功能互斥开关
    #[serde(rename = "event.wakeup_override")]
    WakeupOverride { enabled: bool },

    /// 触发扩展执行无感切号
    #[serde(rename = "event.plugin_switch_account")]
    PluginSwitchAccountEvent {
        request_id: String,
        target_email: String,
        switch_mode: String,
        trigger_type: String,
        trigger_source: String,
        reason: String,
    },

    // ============ 请求（扩展 -> Tools） ============
    /// 请求获取账号列表
    #[serde(rename = "request.get_accounts")]
    GetAccounts { request_id: String },

    /// 请求获取账号列表（包含 Token）
    #[serde(rename = "request.get_accounts_with_tokens")]
    GetAccountsWithTokens {
        request_id: String,
        #[serde(default)]
        auth_token: Option<String>,
    },

    /// 请求获取当前账号
    #[serde(rename = "request.get_current_account")]
    GetCurrentAccount { request_id: String },

    /// 请求切换账号（真正的切换）
    #[serde(rename = "request.switch_account")]
    SwitchAccount {
        account_id: String,
        #[serde(default)]
        request_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        runtime_target: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        launch_on_switch: Option<bool>,
    },

    #[serde(rename = "request.automation")]
    Automation(automation_protocol::Request),

    #[serde(rename = "response.automation")]
    AutomationReply(automation_protocol::Reply),

    /// 请求设置语言
    #[serde(rename = "request.set_language")]
    SetLanguage {
        request_id: String,
        language: String,
        source: Option<String>,
    },

    /// 请求添加/更新账号（扩展端登录后同步）
    #[serde(rename = "request.add_account")]
    AddAccount {
        request_id: String,
        #[serde(default)]
        auth_token: Option<String>,
        email: String,
        refresh_token: String,
        access_token: Option<String>,
        expires_at: Option<i64>,
    },

    /// 请求删除账号（扩展端删除后同步）
    #[serde(rename = "request.delete_account")]
    DeleteAccountByEmail {
        request_id: String,
        #[serde(default)]
        auth_token: Option<String>,
        email: String,
    },

    /// 通知数据已变更
    #[serde(rename = "request.data_changed")]
    NotifyDataChanged { source: String },

    /// Ping（心跳）
    #[serde(rename = "ping")]
    Ping,

    /// Pong（心跳响应）
    #[serde(rename = "pong")]
    Pong,

    // ============ 响应（Tools -> 扩展） ============
    /// 账号列表响应
    #[serde(rename = "response.accounts")]
    AccountsResponse {
        request_id: String,
        accounts: Vec<AccountInfo>,
        current_account_id: Option<String>,
    },

    /// 账号列表响应（包含 Token）
    #[serde(rename = "response.accounts_with_tokens")]
    AccountsWithTokensResponse {
        request_id: String,
        accounts: Vec<AccountTokenInfo>,
        current_account_id: Option<String>,
    },

    /// 当前账号响应
    #[serde(rename = "response.current_account")]
    CurrentAccountResponse {
        request_id: String,
        account: Option<AccountInfo>,
    },

    /// 操作成功响应
    #[serde(rename = "response.success")]
    SuccessResponse { request_id: String, message: String },

    /// 错误响应
    #[serde(rename = "response.error")]
    ErrorResponse { request_id: String, error: String },

    /// 扩展无感切号响应
    #[serde(rename = "response.plugin_switch_account")]
    PluginSwitchAccountResponse {
        execution_id: String,
        request_id: Option<String>,
        success: bool,
        effective_mode: String,
        from_email: Option<String>,
        to_email: String,
        duration_ms: u64,
        error_code: Option<String>,
        error_message: Option<String>,
        finished_at: String,
    },
}

/// 账号信息（用于 WebSocket 传输）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountInfo {
    pub id: String,
    pub email: String,
    pub name: Option<String>,
    pub is_current: bool,
    pub disabled: bool,
    pub last_used: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subscription_tier: Option<String>,
}

/// 账号信息（包含 Token，用于同步）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountTokenInfo {
    pub id: String,
    pub email: String,
    pub name: Option<String>,
    pub is_current: bool,
    pub disabled: bool,
    pub last_used: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subscription_tier: Option<String>,
    pub refresh_token: String,
    pub access_token: String,
    pub expires_at: i64,
    pub project_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSwitchAccountResponsePayload {
    pub execution_id: String,
    pub request_id: Option<String>,
    pub success: bool,
    pub effective_mode: String,
    pub from_email: Option<String>,
    pub to_email: String,
    pub duration_ms: u64,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub finished_at: String,
}

/// 已连接的客户端信息
#[derive(Debug)]
struct Client {
    _addr: SocketAddr,
}

/// WebSocket 服务状态
pub struct WsServer {
    /// 广播发送器
    tx: broadcast::Sender<String>,
    /// 已连接的客户端
    clients: Arc<RwLock<HashMap<SocketAddr, Client>>>,
}

impl WsServer {
    /// 创建新的 WebSocket 服务
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(100);
        Self {
            tx,
            clients: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// 广播消息给所有客户端
    pub fn broadcast(&self, message: WsMessage) {
        if let Ok(json) = serde_json::to_string(&message) {
            let _ = self.tx.send(json);
        }
    }
}

/// 全局 WebSocket 服务实例
static WS_SERVER: std::sync::OnceLock<Arc<WsServer>> = std::sync::OnceLock::new();
static WS_AUTH_TOKEN: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(generate_ws_auth_token);
static PLUGIN_SWITCH_PENDING: std::sync::LazyLock<
    Mutex<HashMap<String, oneshot::Sender<PluginSwitchAccountResponsePayload>>>,
> = std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
#[cfg(target_os = "windows")]
struct WslAllowedClients {
    exact_ips: Vec<Ipv4Addr>,
    fallback_gateways_20: Vec<Ipv4Addr>,
}

#[cfg(target_os = "windows")]
static WSL_ALLOWED_CLIENTS: std::sync::LazyLock<WslAllowedClients> =
    std::sync::LazyLock::new(resolve_wsl_allowed_clients);

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let mut diff = left.len() ^ right.len();
    let max_len = left.len().max(right.len());
    for i in 0..max_len {
        let a = left.get(i).copied().unwrap_or(0);
        let b = right.get(i).copied().unwrap_or(0);
        diff |= usize::from(a ^ b);
    }
    diff == 0
}

fn is_valid_ws_account_id(id: &str) -> bool {
    !id.is_empty()
        && id.trim() == id
        && id != "."
        && id != ".."
        && !id.contains(['/', '\\', ':', '\0'])
        && !id.chars().any(char::is_control)
}

fn is_allowed_ws_origin(origin: &str) -> bool {
    let trimmed = origin.trim();
    if trimmed.is_empty() {
        return true;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || !matches!(parsed.path(), "" | "/")
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return false;
    }
    match (parsed.scheme(), parsed.host_str()) {
        ("http" | "https", Some("localhost" | "127.0.0.1" | "tauri.localhost")) => true,
        ("tauri", Some("localhost")) => true,
        _ => false,
    }
}

fn reject_forbidden_origin() -> tokio_tungstenite::tungstenite::handshake::server::ErrorResponse {
    let mut response = tokio_tungstenite::tungstenite::handshake::server::ErrorResponse::new(Some(
        "Forbidden Origin".to_string(),
    ));
    *response.status_mut() = tokio_tungstenite::tungstenite::http::StatusCode::FORBIDDEN;
    response
}

fn generate_ws_auth_token() -> String {
    let mut bytes = [0u8; WS_AUTH_TOKEN_BYTES];
    rand::thread_rng().fill_bytes(&mut bytes);
    general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn ws_auth_token() -> &'static str {
    WS_AUTH_TOKEN.as_str()
}

fn require_ws_auth(auth_token: Option<&str>, operation: &str) -> Result<(), String> {
    let Some(token) = auth_token.map(str::trim).filter(|value| !value.is_empty()) else {
        crate::modules::logger::log_warn(&format!("[WS] 拒绝未鉴权高危请求: {}", operation));
        return Err("WebSocket 高危账号操作需要会话鉴权 token".to_string());
    };
    if !constant_time_eq(token.as_bytes(), ws_auth_token().as_bytes()) {
        crate::modules::logger::log_warn(&format!("[WS] 拒绝鉴权失败高危请求: {}", operation));
        return Err("WebSocket 会话鉴权失败".to_string());
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn push_private_ipv4(target: &mut Vec<Ipv4Addr>, ip_str: &str) {
    if let Ok(IpAddr::V4(v4)) = ip_str.parse::<IpAddr>() {
        if v4.is_private() && !target.contains(&v4) {
            target.push(v4);
        }
    }
}

#[cfg(target_os = "windows")]
fn is_safe_iface_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

#[cfg(target_os = "windows")]
fn hidden_wsl_output(args: &[&str]) -> std::io::Result<std::process::Output> {
    use std::os::windows::process::CommandExt;

    let mut command = std::process::Command::new("wsl.exe");
    command.creation_flags(0x08000000);
    command.args(args).output()
}

#[cfg(target_os = "windows")]
fn resolve_wsl_allowed_clients() -> WslAllowedClients {
    let mut exact_ips = Vec::new();
    let mut fallback_gateways_20 = Vec::new();
    let mut default_ifaces = Vec::new();

    if let Ok(output) = hidden_wsl_output(&["-e", "ip", "route", "show", "default"]) {
        if output.status.success() {
            let content = String::from_utf8_lossy(&output.stdout);
            for line in content.lines() {
                let tokens: Vec<&str> = line.split_whitespace().collect();
                for pair in tokens.windows(2) {
                    match pair[0] {
                        "via" => push_private_ipv4(&mut fallback_gateways_20, pair[1]),
                        "src" => push_private_ipv4(&mut exact_ips, pair[1]),
                        "dev" if is_safe_iface_name(pair[1]) => {
                            let iface = pair[1].to_string();
                            if !default_ifaces.contains(&iface) {
                                default_ifaces.push(iface);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    for iface in default_ifaces {
        if let Ok(output) = hidden_wsl_output(&[
            "-e", "ip", "-4", "-o", "addr", "show", "dev", &iface, "scope", "global",
        ]) {
            if output.status.success() {
                let content = String::from_utf8_lossy(&output.stdout);
                for line in content.lines() {
                    let tokens: Vec<&str> = line.split_whitespace().collect();
                    for pair in tokens.windows(2) {
                        if pair[0] == "inet" {
                            let ip_part = pair[1].split('/').next().unwrap_or("");
                            push_private_ipv4(&mut exact_ips, ip_part);
                        }
                    }
                }
            }
        }
    }

    WslAllowedClients {
        exact_ips,
        fallback_gateways_20,
    }
}

fn is_allowed_remote_client(addr: &SocketAddr) -> bool {
    let ip = addr.ip();
    if ip.is_loopback() {
        return true;
    }

    #[cfg(target_os = "windows")]
    {
        if let IpAddr::V4(peer_v4) = ip {
            if !peer_v4.is_private() {
                return false;
            }
            let allowed = &*WSL_ALLOWED_CLIENTS;
            if !allowed.exact_ips.is_empty() {
                return allowed.exact_ips.contains(&peer_v4);
            }
            const WSL_NAT_MASK_20: u32 = 0xFFFF_F000;
            let peer_bits = u32::from(peer_v4) & WSL_NAT_MASK_20;
            return allowed
                .fallback_gateways_20
                .iter()
                .any(|gw| (u32::from(*gw) & WSL_NAT_MASK_20) == peer_bits);
        }
    }

    false
}

async fn is_allowed_remote_client_async(addr: SocketAddr) -> bool {
    if addr.ip().is_loopback() {
        return true;
    }

    #[cfg(target_os = "windows")]
    {
        tokio::task::spawn_blocking(move || is_allowed_remote_client(&addr))
            .await
            .unwrap_or(false)
    }

    #[cfg(not(target_os = "windows"))]
    {
        is_allowed_remote_client(&addr)
    }
}

/// 获取全局 WebSocket 服务实例
pub fn get_server() -> &'static Arc<WsServer> {
    WS_SERVER.get_or_init(|| Arc::new(WsServer::new()))
}

/// 广播数据变更通知
pub fn broadcast_data_changed(source: &str) {
    let server = get_server();
    server.broadcast(WsMessage::DataChanged {
        source: source.to_string(),
    });
    crate::modules::logger::log_info(&format!("[WS] 广播数据变更: {}", source));

    // 同时发送 Tauri 事件通知前端刷新
    if let Some(app_handle) = crate::get_app_handle() {
        use tauri::Emitter;
        let _ = app_handle.emit("accounts:refresh", source);
    }
}

/// 广播语言变更
pub fn broadcast_language_changed(language: &str, source: &str) {
    let server = get_server();
    server.broadcast(WsMessage::LanguageChanged {
        language: language.to_string(),
        source: source.to_string(),
    });
    crate::modules::logger::log_info(&format!(
        "[WS] 广播语言变更: {} (source={})",
        language, source
    ));

    if let Some(app_handle) = crate::get_app_handle() {
        use tauri::Emitter;
        let _ = app_handle.emit("settings:language_changed", language);
    }
}

/// 广播账号切换完成
pub fn broadcast_account_switched(account_id: &str, email: &str) {
    let server = get_server();
    server.broadcast(WsMessage::AccountSwitched {
        account_id: account_id.to_string(),
        email: email.to_string(),
    });
    crate::modules::logger::log_info("[WS] 广播账号切换");
}

/// 广播唤醒互斥开关
pub fn broadcast_wakeup_override(enabled: bool) {
    let server = get_server();
    server.broadcast(WsMessage::WakeupOverride { enabled });
    crate::modules::logger::log_info(&format!("[WS] 广播唤醒互斥: enabled={}", enabled));
}

pub async fn connected_client_count() -> usize {
    let server = get_server();
    let clients = server.clients.read().await;
    clients.len()
}

pub async fn wait_for_connected_clients(timeout_ms: u64) -> Result<usize, String> {
    let initial_count = connected_client_count().await;
    if initial_count > 0 {
        return Ok(initial_count);
    }

    let started = std::time::Instant::now();
    let timeout = std::time::Duration::from_millis(timeout_ms);
    while started.elapsed() < timeout {
        let count = connected_client_count().await;
        if count > 0 {
            return Ok(count);
        }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }

    Err(format!("等待扩展连接超时（{}ms）", timeout_ms))
}

pub async fn request_plugin_switch_account(
    target_email: &str,
    switch_mode: &str,
    trigger_type: &str,
    trigger_source: &str,
    reason: &str,
    timeout_ms: u64,
) -> Result<PluginSwitchAccountResponsePayload, String> {
    let email = target_email.trim();
    if email.is_empty() {
        return Err("目标账号邮箱不能为空".to_string());
    }

    let request_id = format!("plugin_switch_{}", uuid::Uuid::new_v4());
    let (tx, rx) = oneshot::channel::<PluginSwitchAccountResponsePayload>();
    {
        let mut pending = PLUGIN_SWITCH_PENDING.lock().await;
        pending.insert(request_id.clone(), tx);
    }

    let msg = WsMessage::PluginSwitchAccountEvent {
        request_id: request_id.clone(),
        target_email: email.to_string(),
        switch_mode: switch_mode.to_string(),
        trigger_type: trigger_type.to_string(),
        trigger_source: trigger_source.to_string(),
        reason: reason.to_string(),
    };

    let server = get_server();
    let json = serde_json::to_string(&msg).map_err(|e| format!("序列化无感切号请求失败: {}", e))?;
    if server.tx.send(json).is_err() {
        let mut pending = PLUGIN_SWITCH_PENDING.lock().await;
        pending.remove(&request_id);
        return Err("扩展未连接，无法执行无感切号".to_string());
    }

    let wait = tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), rx).await;
    match wait {
        Ok(Ok(payload)) => Ok(payload),
        Ok(Err(_)) => Err("扩展已断开，未收到无感切号结果".to_string()),
        Err(_) => {
            let mut pending = PLUGIN_SWITCH_PENDING.lock().await;
            pending.remove(&request_id);
            Err(format!("等待扩展无感切号响应超时（{}ms）", timeout_ms))
        }
    }
}

/// 启动 WebSocket 服务（支持动态端口尝试）
pub async fn start_server() {
    // 从用户配置获取首选端口
    let preferred_port = get_preferred_port();

    // 尝试绑定端口，如果失败则尝试下一个
    let last_port = preferred_port.saturating_add(PORT_RANGE.saturating_sub(1));
    let mut port = preferred_port;
    let mut listener = None;
    let mut last_error = None;

    for candidate in preferred_port..=last_port {
        let addr = format!("0.0.0.0:{}", candidate);
        match TcpListener::bind(&addr).await {
            Ok(l) => {
                port = candidate;
                listener = Some(l);
                if candidate != preferred_port {
                    crate::modules::logger::log_info(&format!(
                        "[WS] 配置端口 {} 被占用，使用端口: {}",
                        preferred_port, port
                    ));
                }
                break;
            }
            Err(e) => {
                last_error = Some(e);
            }
        }
    }

    let listener = match listener {
        Some(l) => l,
        None => {
            if let Some(e) = last_error {
                crate::modules::logger::log_error(&format!(
                    "[WS] 无法绑定端口 ({}-{})，最后错误: {}",
                    preferred_port, last_port, e
                ));
            }
            return;
        }
    };

    // 保存服务状态到共享文件（供 VS Code 扩展读取，含本进程会话鉴权 token）
    if let Err(e) = init_server_status(port, ws_auth_token().to_string()) {
        crate::modules::logger::log_error(&format!("[WS] 保存服务状态失败: {}", e));
    }

    crate::modules::logger::log_info(&format!(
        "[WS] WebSocket 服务已启动: ws://127.0.0.1:{}",
        port
    ));

    let server = get_server();

    while let Ok((stream, addr)) = listener.accept().await {
        let server_clone = Arc::clone(server);
        tokio::spawn(async move {
            if !is_allowed_remote_client_async(addr).await {
                crate::modules::logger::log_warn(&format!("[WS] 拒绝非白名单来源: {}", addr));
                return;
            }
            handle_connection(server_clone, stream, addr).await;
        });
    }
}

/// 处理单个客户端连接
async fn handle_connection(server: Arc<WsServer>, stream: TcpStream, addr: SocketAddr) {
    let ws_stream = match tokio_tungstenite::accept_hdr_async(
        stream,
        |req: &tokio_tungstenite::tungstenite::handshake::server::Request,
         res: tokio_tungstenite::tungstenite::handshake::server::Response| {
            for value in req.headers().get_all("origin") {
                let Ok(origin) = value.to_str() else {
                    return Err(reject_forbidden_origin());
                };
                if !is_allowed_ws_origin(origin) {
                    return Err(reject_forbidden_origin());
                }
            }
            Ok(res)
        },
    )
    .await
    {
        Ok(ws) => ws,
        Err(e) => {
            crate::modules::logger::log_error(&format!("[WS] 握手失败 {}: {}", addr, e));
            return;
        }
    };

    crate::modules::logger::log_info(&format!("[WS] 新连接: {}", addr));

    // 添加客户端
    {
        let mut clients = server.clients.write().await;
        clients.insert(addr, Client { _addr: addr });
    }

    let (mut ws_sender, mut ws_receiver) = ws_stream.split();

    // 发送 Ready 消息
    let ready_msg = WsMessage::Ready {
        version: env!("CARGO_PKG_VERSION").to_string(),
    };
    if let Ok(json) = serde_json::to_string(&ready_msg) {
        let _ = ws_sender.send(Message::Text(json.into())).await;
    }

    // 订阅广播
    let mut broadcast_rx = server.tx.subscribe();

    loop {
        tokio::select! {
            // 接收客户端消息
            msg = ws_receiver.next() => {
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        if let Err(e) = handle_client_message(&server, &mut ws_sender, addr, &text).await {
                            crate::modules::logger::log_error(&format!("[WS] 处理消息失败: {}", e));
                        }
                    }
                    Some(Ok(Message::Close(_))) => {
                        crate::modules::logger::log_info(&format!("[WS] 客户端断开: {}", addr));
                        break;
                    }
                    Some(Err(e)) => {
                        crate::modules::logger::log_error(&format!("[WS] 接收错误 {}: {}", addr, e));
                        break;
                    }
                    None => break,
                    _ => {}
                }
            }
            // 发送广播消息
            msg = broadcast_rx.recv() => {
                if let Ok(json) = msg {
                    if ws_sender.send(Message::Text(json.into())).await.is_err() {
                        break;
                    }
                }
            }
        }
    }

    // 移除客户端
    {
        let mut clients = server.clients.write().await;
        clients.remove(&addr);
    }

    crate::modules::logger::log_info(&format!("[WS] 连接关闭: {}", addr));
}

/// 处理客户端消息
async fn handle_client_message(
    server: &WsServer,
    sender: &mut futures_util::stream::SplitSink<
        tokio_tungstenite::WebSocketStream<TcpStream>,
        Message,
    >,
    peer: SocketAddr,
    text: &str,
) -> Result<(), String> {
    let msg: WsMessage = serde_json::from_str(text).map_err(|e| format!("解析消息失败: {}", e))?;

    match msg {
        WsMessage::Automation(request) => {
            let authorized = peer.ip().is_loopback()
                && require_ws_auth(Some(&request.auth_token), "automation").is_ok();
            let reply = super::automation::handle(request, authorized).await;
            let json = serde_json::to_string(&WsMessage::AutomationReply(reply))
                .map_err(|error| error.to_string())?;
            sender.send(Message::Text(json.into())).await
                .map_err(|error| error.to_string())?;
        }

        WsMessage::Ping => {
            let pong = serde_json::to_string(&WsMessage::Pong).unwrap();
            sender
                .send(Message::Text(pong.into()))
                .await
                .map_err(|e| format!("发送 Pong 失败: {}", e))?;
        }

        WsMessage::GetAccounts { request_id } => {
            crate::modules::logger::log_info("[WS] 收到获取账号列表请求");

            let response = match get_accounts_info() {
                Ok((accounts, current_id)) => WsMessage::AccountsResponse {
                    request_id,
                    accounts,
                    current_account_id: current_id,
                },
                Err(e) => WsMessage::ErrorResponse {
                    request_id,
                    error: e,
                },
            };

            if let Ok(json) = serde_json::to_string(&response) {
                sender
                    .send(Message::Text(json.into()))
                    .await
                    .map_err(|e| format!("发送响应失败: {}", e))?;
            }
        }

        WsMessage::GetAccountsWithTokens {
            request_id,
            auth_token,
        } => {
            crate::modules::logger::log_info("[WS] 收到获取账号列表(含Token)请求");

            let response = match require_ws_auth(auth_token.as_deref(), "get_accounts_with_tokens")
                .and_then(|_| get_accounts_with_tokens_info())
            {
                Ok((accounts, current_id)) => WsMessage::AccountsWithTokensResponse {
                    request_id,
                    accounts,
                    current_account_id: current_id,
                },
                Err(e) => WsMessage::ErrorResponse {
                    request_id,
                    error: e,
                },
            };

            if let Ok(json) = serde_json::to_string(&response) {
                sender
                    .send(Message::Text(json.into()))
                    .await
                    .map_err(|e| format!("发送响应失败: {}", e))?;
            }
        }

        WsMessage::GetCurrentAccount { request_id } => {
            crate::modules::logger::log_info("[WS] 收到获取当前账号请求");

            let response = match get_current_account_info() {
                Ok(account) => WsMessage::CurrentAccountResponse {
                    request_id,
                    account,
                },
                Err(e) => WsMessage::ErrorResponse {
                    request_id,
                    error: e,
                },
            };

            if let Ok(json) = serde_json::to_string(&response) {
                sender
                    .send(Message::Text(json.into()))
                    .await
                    .map_err(|e| format!("发送响应失败: {}", e))?;
            }
        }

        WsMessage::SwitchAccount {
            account_id,
            request_id,
            runtime_target,
            launch_on_switch,
        } => {
            crate::modules::logger::log_info("[WS] 收到切换请求");

            if !is_valid_ws_account_id(&account_id) {
                let error_message = "非法的 account_id".to_string();
                crate::modules::logger::log_warn("[WS] 拒绝非法 account_id 的切换请求");
                let switch_err = WsMessage::SwitchError {
                    message: error_message.clone(),
                };
                if let Ok(json) = serde_json::to_string(&switch_err) {
                    let _ = sender.send(Message::Text(json.into())).await;
                }
                if let Some(request_id) = request_id {
                    let response = WsMessage::ErrorResponse {
                        request_id,
                        error: error_message,
                    };
                    if let Ok(json) = serde_json::to_string(&response) {
                        sender
                            .send(Message::Text(json.into()))
                            .await
                            .map_err(|e| format!("发送响应失败: {}", e))?;
                    }
                }
                return Ok(());
            }

            // 异步执行切换
            let server_clone = server.tx.clone();
            tokio::spawn(async move {
                let config = crate::modules::config::get_user_config();
                let dual_no_restart_enabled = config.antigravity_launch_on_switch
                    && config.antigravity_dual_switch_no_restart_enabled;
                let target = resolve_ws_switch_target(runtime_target.as_deref(), launch_on_switch);
                let desktop_switch = matches!(target, Ok(WsSwitchTarget::Desktop { .. }));
                let switch_result = match target {
                    Err(error) => Err(error),
                    Ok(WsSwitchTarget::Desktop { launch_on_switch }) => {
                        crate::commands::account::switch_account_desktop(
                            account_id,
                            launch_on_switch,
                        )
                        .await
                    }
                    Ok(WsSwitchTarget::Ide) if dual_no_restart_enabled => {
                        crate::modules::account::switch_account_dual_no_restart(
                            &account_id,
                            "manual",
                            "tools.ws.request_switch_account",
                            "ws_request_switch_account",
                            None,
                        )
                        .await
                    }
                    Ok(WsSwitchTarget::Ide) => {
                        crate::modules::account::switch_account_internal(&account_id).await
                    }
                };

                match switch_result {
                    Ok(account) => {
                        // 桌面和无感双通道链路内已广播，避免重复 account_switched。
                        if !desktop_switch && !dual_no_restart_enabled {
                            let msg = WsMessage::AccountSwitched {
                                account_id: account.id,
                                email: account.email,
                            };
                            if let Ok(json) = serde_json::to_string(&msg) {
                                let _ = server_clone.send(json);
                            }
                        }
                        // 通知 Tools 前端刷新当前账号与账号列表，避免插件端切换后 UI 仍显示旧标识。
                        broadcast_data_changed("ws_switch_account");
                        if let Some(request_id) = request_id.clone() {
                            let response = WsMessage::SuccessResponse {
                                request_id,
                                message: "切换账号成功".to_string(),
                            };
                            if let Ok(json) = serde_json::to_string(&response) {
                                let _ = server_clone.send(json);
                            }
                        }
                    }
                    Err(e) => {
                        let error_message = e;
                        let msg = WsMessage::SwitchError {
                            message: error_message.clone(),
                        };
                        if let Ok(json) = serde_json::to_string(&msg) {
                            let _ = server_clone.send(json);
                        }
                        if let Some(request_id) = request_id {
                            let response = WsMessage::ErrorResponse {
                                request_id,
                                error: error_message,
                            };
                            if let Ok(json) = serde_json::to_string(&response) {
                                let _ = server_clone.send(json);
                            }
                        }
                    }
                }
            });
        }

        WsMessage::SetLanguage {
            request_id,
            language,
            source,
        } => {
            crate::modules::logger::log_info(&format!("[WS] 收到语言设置请求: {}", language));

            let response = match handle_set_language(&language, source.as_deref()) {
                Ok(msg) => WsMessage::SuccessResponse {
                    request_id,
                    message: msg,
                },
                Err(e) => WsMessage::ErrorResponse {
                    request_id,
                    error: e,
                },
            };

            if let Ok(json) = serde_json::to_string(&response) {
                sender
                    .send(Message::Text(json.into()))
                    .await
                    .map_err(|e| format!("发送响应失败: {}", e))?;
            }
        }

        WsMessage::AddAccount {
            request_id,
            auth_token,
            email,
            refresh_token,
            access_token,
            expires_at,
        } => {
            crate::modules::logger::log_info("[WS] 收到添加账号请求");

            let response =
                match require_ws_auth(auth_token.as_deref(), "add_account").and_then(|_| {
                    handle_add_account(&email, &refresh_token, access_token.as_deref(), expires_at)
                }) {
                    Ok(msg) => {
                        // 广播数据变更（同时发送 Tauri 事件通知前端）
                        broadcast_data_changed("extension_add_account");
                        WsMessage::SuccessResponse {
                            request_id,
                            message: msg,
                        }
                    }
                    Err(e) => WsMessage::ErrorResponse {
                        request_id,
                        error: e,
                    },
                };

            if let Ok(json) = serde_json::to_string(&response) {
                sender
                    .send(Message::Text(json.into()))
                    .await
                    .map_err(|e| format!("发送响应失败: {}", e))?;
            }
        }

        WsMessage::DeleteAccountByEmail {
            request_id,
            auth_token,
            email,
        } => {
            crate::modules::logger::log_info("[WS] 收到删除账号请求");

            let response = match require_ws_auth(auth_token.as_deref(), "delete_account")
                .and_then(|_| handle_delete_account_by_email(&email))
            {
                Ok(msg) => {
                    // 广播数据变更（同时发送 Tauri 事件通知前端）
                    broadcast_data_changed("extension_delete_account");
                    WsMessage::SuccessResponse {
                        request_id,
                        message: msg,
                    }
                }
                Err(e) => WsMessage::ErrorResponse {
                    request_id,
                    error: e,
                },
            };

            if let Ok(json) = serde_json::to_string(&response) {
                sender
                    .send(Message::Text(json.into()))
                    .await
                    .map_err(|e| format!("发送响应失败: {}", e))?;
            }
        }

        WsMessage::NotifyDataChanged { source } => {
            crate::modules::logger::log_info(&format!("[WS] 收到数据变更通知: {}", source));
            // 广播给其他客户端
            server.broadcast(WsMessage::DataChanged { source });
        }

        WsMessage::PluginSwitchAccountResponse {
            execution_id,
            request_id,
            success,
            effective_mode,
            from_email,
            to_email,
            duration_ms,
            error_code,
            error_message,
            finished_at,
        } => {
            let response_payload = PluginSwitchAccountResponsePayload {
                execution_id,
                request_id: request_id.clone(),
                success,
                effective_mode,
                from_email,
                to_email,
                duration_ms,
                error_code,
                error_message,
                finished_at,
            };

            let Some(req_id) = request_id else {
                crate::modules::logger::log_warn("[WS] 收到无感切号响应但缺少 request_id");
                return Ok(());
            };

            let sender = {
                let mut pending = PLUGIN_SWITCH_PENDING.lock().await;
                pending.remove(&req_id)
            };
            if let Some(pending_tx) = sender {
                let _ = pending_tx.send(response_payload);
            } else {
                crate::modules::logger::log_warn(&format!(
                    "[WS] 收到无匹配请求的无感切号响应: request_id={}",
                    req_id
                ));
            }
        }

        _ => {}
    }

    Ok(())
}

/// 获取账号列表信息
fn get_accounts_info() -> Result<(Vec<AccountInfo>, Option<String>), String> {
    use crate::modules::account;

    let accounts = account::list_accounts()?;
    let current_id = account::get_current_account_id()?;

    let account_infos: Vec<AccountInfo> = accounts
        .iter()
        .map(|acc| {
            let subscription_tier = acc
                .quota
                .as_ref()
                .and_then(|quota| quota.subscription_tier.clone());
            AccountInfo {
                id: acc.id.clone(),
                email: acc.email.clone(),
                name: acc.name.clone(),
                is_current: current_id.as_ref() == Some(&acc.id),
                disabled: acc.disabled,
                last_used: acc.last_used,
                subscription_tier,
            }
        })
        .collect();

    Ok((account_infos, current_id))
}

/// 获取账号列表信息（包含 Token）
fn get_accounts_with_tokens_info() -> Result<(Vec<AccountTokenInfo>, Option<String>), String> {
    use crate::modules::account;

    let accounts = account::list_accounts()?;
    let current_id = account::get_current_account_id()?;

    let account_infos: Vec<AccountTokenInfo> = accounts
        .iter()
        .map(|acc| {
            let subscription_tier = acc
                .quota
                .as_ref()
                .and_then(|quota| quota.subscription_tier.clone());
            AccountTokenInfo {
                id: acc.id.clone(),
                email: acc.email.clone(),
                name: acc.name.clone(),
                is_current: current_id.as_ref() == Some(&acc.id),
                disabled: acc.disabled,
                last_used: acc.last_used,
                subscription_tier,
                refresh_token: acc.token.refresh_token.clone(),
                access_token: acc.token.access_token.clone(),
                expires_at: acc.token.expiry_timestamp,
                project_id: acc.token.project_id.clone(),
            }
        })
        .collect();

    Ok((account_infos, current_id))
}

/// 获取当前账号信息
fn get_current_account_info() -> Result<Option<AccountInfo>, String> {
    use crate::modules::account;

    let current = account::get_current_account()?;
    let current_id = account::get_current_account_id()?;

    Ok(current.map(|acc| {
        let subscription_tier = acc
            .quota
            .as_ref()
            .and_then(|quota| quota.subscription_tier.clone());
        AccountInfo {
            id: acc.id.clone(),
            email: acc.email.clone(),
            name: acc.name.clone(),
            is_current: current_id.as_ref() == Some(&acc.id),
            disabled: acc.disabled,
            last_used: acc.last_used,
            subscription_tier,
        }
    }))
}

/// 处理添加账号请求
fn handle_add_account(
    email: &str,
    refresh_token: &str,
    access_token: Option<&str>,
    expires_at: Option<i64>,
) -> Result<String, String> {
    use crate::models::TokenData;
    use crate::modules::account;

    // 计算 expires_in（如果提供了 expires_at，计算距离现在的秒数）
    let expires_in = expires_at
        .map(|ts| ts - chrono::Utc::now().timestamp())
        .filter(|&secs| secs > 0)
        .unwrap_or(3600); // 默认 1 小时

    // 使用 TokenData::new 构建
    let token = TokenData::new(
        access_token.unwrap_or("").to_string(),
        refresh_token.to_string(),
        expires_in,
        Some(email.to_string()),
        None,
        None,
    );

    // 使用 upsert_account 添加或更新账号
    account::upsert_account(email.to_string(), None, token)?;

    crate::modules::logger::log_info("[WS] 账号已同步");
    Ok(format!("账号已同步: {}", email))
}

/// 处理删除账号请求（按邮箱）
fn handle_delete_account_by_email(email: &str) -> Result<String, String> {
    use crate::modules::account;

    // 查找账号 ID
    let accounts = account::list_accounts()?;
    let target = accounts.iter().find(|a| a.email == email);

    match target {
        Some(acc) => {
            account::delete_account(&acc.id)?;
            crate::modules::logger::log_info("[WS] 账号已删除");
            Ok(format!("账号已删除: {}", email))
        }
        None => {
            // 账号不存在不算错误，可能本来就没有
            crate::modules::logger::log_info("[WS] 账号不存在，无需删除");
            Ok(format!("账号不存在: {}", email))
        }
    }
}

/// 处理语言设置请求
fn handle_set_language(language: &str, source: Option<&str>) -> Result<String, String> {
    use crate::modules::config;

    if language.trim().is_empty() {
        return Err("语言不能为空".to_string());
    }

    // 标准化语言代码为小写，确保格式一致
    let normalized = language.to_lowercase();

    let mut changed = false;
    config::patch_user_config(|current| {
        changed = current.language != normalized;
        if changed {
            current.language = normalized.clone();
        }
        Ok(())
    })?;

    if !changed {
        return Ok(format!("语言已是 {}", normalized));
    }

    broadcast_language_changed(&normalized, source.unwrap_or("ws"));

    Ok(format!("语言已更新为 {}", normalized))
}

#[derive(Debug, PartialEq, Eq)]
enum WsSwitchTarget {
    Ide,
    Desktop { launch_on_switch: bool },
}

fn resolve_ws_switch_target(
    runtime_target: Option<&str>,
    launch_on_switch: Option<bool>,
) -> Result<WsSwitchTarget, String> {
    match runtime_target
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "antigravity" => Ok(WsSwitchTarget::Desktop {
            launch_on_switch: launch_on_switch.unwrap_or(false),
        }),
        "" | "antigravity_ide" if launch_on_switch.is_none() => Ok(WsSwitchTarget::Ide),
        "" | "antigravity_ide" => Err("WS_SWITCH_LAUNCH_POLICY_INVALID".to_string()),
        _ => Err("WS_SWITCH_TARGET_INVALID".to_string()),
    }
}

#[cfg(test)]
#[path = "websocket_switch_tests.rs"]
mod switch_tests;
