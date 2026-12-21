//! Isolated per-account WebView manager for Doubao (豆包).
//!
//! Each Doubao account gets its own persistent browser storage (isolated `data_directory` on
//! Windows/Linux and deterministic `data_store_identifier` on macOS) so unlimited accounts can
//! sign in and stay active simultaneously without cookie conflicts.

#[cfg(target_os = "macos")]
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
#[cfg(not(target_os = "macos"))]
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use url::Url;

#[cfg(not(target_os = "macos"))]
use crate::models::doubao::DOUBAO_ORIGIN;
use crate::models::doubao::{
    DoubaoAccount, DoubaoSessionInfo, DoubaoSessionSyncSnapshot, DOUBAO_STATUS_EXPIRED,
};
use crate::modules::{doubao_account, logger};

const SESSION_COOKIE_KEYS: [&str; 3] = ["sessionid", "sessionid_ss", "sid_tt"];
const UID_COOKIE_KEYS: [&str; 2] = ["uid_tt", "uid_tt_ss"];
const COOKIE_POLL_INTERVAL: Duration = Duration::from_secs(3);

struct DoubaoWebviewSession {
    instance_id: u64,
    id: String,
    account_id: String,
    label: String,
    webview_label: String,
    chat_url: String,
    started_at: i64,
    watcher: Option<tauri::async_runtime::JoinHandle<()>>,
}

static NEXT_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);
static SESSIONS: Mutex<Option<HashMap<String, DoubaoWebviewSession>>> = Mutex::new(None);
static ACCOUNT_LOCKS: Mutex<Option<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> =
    Mutex::new(None);

fn sessions() -> std::sync::MutexGuard<'static, Option<HashMap<String, DoubaoWebviewSession>>> {
    let mut guard = SESSIONS.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        *guard = Some(HashMap::new());
    }
    guard
}

fn account_lifecycle_lock(account_id: &str) -> Arc<tokio::sync::Mutex<()>> {
    let mut guard = ACCOUNT_LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    Arc::clone(
        map.entry(account_id.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
    )
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn webview_label_for(account_id: &str) -> String {
    format!("doubao-webview-{account_id}")
}

#[cfg(not(target_os = "macos"))]
fn webview_data_dir(app: &AppHandle, account_id: &str) -> Result<PathBuf, String> {
    let normalized = doubao_account::normalize_account_id(account_id)?;
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("获取应用数据目录失败: {e}"))?;
    Ok(base.join("webviews").join("doubao").join(normalized))
}

#[cfg(target_os = "macos")]
fn macos_data_store_identifier(account_id: &str) -> [u8; 16] {
    let digest = Sha256::digest(format!("ai-ide-tools:doubao:{account_id}").as_bytes());
    let mut id = [0u8; 16];
    id.copy_from_slice(&digest[..16]);
    id
}

fn session_to_info(s: &DoubaoWebviewSession) -> DoubaoSessionInfo {
    DoubaoSessionInfo {
        id: s.id.clone(),
        account_id: s.account_id.clone(),
        label: s.label.clone(),
        webview_label: s.webview_label.clone(),
        chat_url: s.chat_url.clone(),
        started_at: s.started_at,
    }
}

fn validate_doubao_url(raw: &str) -> Result<Url, String> {
    let parsed = Url::parse(raw.trim()).map_err(|e| format!("豆包访问地址无效: {e}"))?;
    if parsed.scheme() != "https" {
        return Err("豆包访问地址必须使用 HTTPS".to_string());
    }
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    if host != "doubao.com" && !host.ends_with(".doubao.com") {
        return Err("豆包访问地址必须属于 doubao.com 域名".to_string());
    }
    Ok(parsed)
}

fn build_snapshot_from_cookies(
    cookies: &[tauri::webview::Cookie<'static>],
) -> DoubaoSessionSyncSnapshot {
    let mut pairs: BTreeMap<String, String> = BTreeMap::new();
    let mut session_expires_at: Option<i64> = None;
    let now = chrono::Utc::now().timestamp();

    for cookie in cookies {
        let name = cookie.name().trim();
        let value = cookie.value().trim();
        if name.is_empty() || value.is_empty() {
            continue;
        }
        if let Some(dt) = cookie.expires_datetime() {
            let ts = dt.unix_timestamp();
            if ts <= now {
                continue;
            }
            if SESSION_COOKIE_KEYS.contains(&name) && ts > 0 {
                session_expires_at = Some(ts);
            }
        }
        pairs.insert(name.to_string(), value.to_string());
    }

    let session_id = SESSION_COOKIE_KEYS
        .iter()
        .find_map(|k| pairs.get(*k).cloned())
        .filter(|v| !v.is_empty());

    let uid = UID_COOKIE_KEYS
        .iter()
        .find_map(|k| pairs.get(*k).cloned())
        .filter(|v| !v.is_empty());

    let cookie_header = pairs
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ");

    let is_logged_in = session_id.is_some();
    DoubaoSessionSyncSnapshot {
        session_id,
        uid,
        cookie_header: (!cookie_header.is_empty()).then_some(cookie_header),
        cookie_count: pairs.len(),
        session_expires_at,
        is_logged_in,
    }
}

#[cfg(any(target_os = "macos", test))]
fn cookie_matches_doubao_host(domain: &str) -> bool {
    let host = domain.trim().trim_start_matches('.').to_ascii_lowercase();
    !host.is_empty()
        && (host == "doubao.com"
            || host == "www.doubao.com"
            || "www.doubao.com".ends_with(&format!(".{host}")))
}

fn read_window_doubao_cookies(
    window: &tauri::WebviewWindow,
) -> Result<Vec<tauri::webview::Cookie<'static>>, String> {
    #[cfg(target_os = "macos")]
    {
        window
            .cookies()
            .map(|cookies| {
                cookies
                    .into_iter()
                    .filter(|cookie| cookie.domain().is_some_and(cookie_matches_doubao_host))
                    .collect()
            })
            .map_err(|e| format!("读取豆包窗口 Cookie 失败: {e}"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let origin_url = Url::parse(DOUBAO_ORIGIN).map_err(|e| e.to_string())?;
        window
            .cookies_for_url(origin_url)
            .map_err(|e| format!("读取豆包窗口 Cookie 失败: {e}"))
    }
}

async fn read_cookies_from_window(
    app: &AppHandle,
    webview_label: &str,
) -> Result<Vec<tauri::webview::Cookie<'static>>, String> {
    let label = webview_label.to_string();
    let app_for_thread = app.clone();
    let (tx, rx) = tokio::sync::oneshot::channel::<Result<Vec<tauri::webview::Cookie<'static>>, String>>();

    app.run_on_main_thread(move || {
        let result = match app_for_thread.get_webview_window(&label) {
            Some(window) => read_window_doubao_cookies(&window),
            None => Err("豆包窗口未打开".to_string()),
        };
        let _ = tx.send(result);
    })
    .map_err(|e| format!("调度主线程读取 Cookie 失败: {e}"))?;

    rx.await.map_err(|_| "读取豆包 Cookie 任务已取消".to_string())?
}

fn seed_cookies_into_window(window: &tauri::WebviewWindow, cookie_header: &str) {
    for segment in cookie_header.split(';') {
        let seg = segment.trim();
        let Some((k, v)) = seg.split_once('=') else {
            continue;
        };
        let name = k.trim();
        let value = v.trim();
        if name.is_empty() || value.is_empty() {
            continue;
        }
        if !doubao_account::is_valid_cookie_name(name)
            || !doubao_account::is_valid_cookie_value(value)
        {
            logger::log_warn(&format!(
                "[Doubao WebView] 跳过非法预设 Cookie (name_len={}, value_len={})",
                name.len(),
                value.len()
            ));
            continue;
        }
        let cookie = tauri::webview::Cookie::build((name.to_string(), value.to_string()))
            .domain(".doubao.com")
            .path("/")
            .secure(true)
            .build();
        if let Err(err) = window.set_cookie(cookie) {
            logger::log_warn(&format!(
                "[Doubao WebView] 写入预设 Cookie 失败 ({name}): {err}"
            ));
        }
    }
}

/// Opens (or focuses) an isolated WebView window for a specific Doubao account.
pub async fn open_webview(
    app: AppHandle,
    account_id: String,
    custom_url: Option<String>,
) -> Result<DoubaoSessionInfo, String> {
    let normalized_id = doubao_account::normalize_account_id(&account_id)?;
    let account_lock = account_lifecycle_lock(&normalized_id);
    let _lifecycle_guard = account_lock.lock().await;

    let account = doubao_account::load_account(&normalized_id)
        .ok_or_else(|| format!("豆包账号不存在: {normalized_id}"))?;

    let webview_label = webview_label_for(&account.id);

    // If this account's window is already open, focus it and return existing session info.
    {
        let existing_info = {
            let guard = sessions();
            guard
                .as_ref()
                .and_then(|m| m.get(&account.id))
                .map(session_to_info)
        };
        if let Some(info) = existing_info {
            if app.get_webview_window(&info.webview_label).is_some() {
                let focus_label = info.webview_label.clone();
                let app_for_focus = app.clone();
                let (tx, rx) = tokio::sync::oneshot::channel::<bool>();
                let _ = app.run_on_main_thread(move || {
                    let focused = if let Some(win) = app_for_focus.get_webview_window(&focus_label) {
                        let _ = win.unminimize();
                        let _ = win.show();
                        let _ = win.set_focus();
                        true
                    } else {
                        false
                    };
                    let _ = tx.send(focused);
                });
                if rx.await.unwrap_or(false) {
                    let _ = doubao_account::switch_account(&account.id);
                    return Ok(info);
                }
            }
        }
    }

    let raw_url = custom_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| doubao_account::resolve_account_chat_url(&account));
    let target_url = validate_doubao_url(&raw_url)?;
    let chat_url = target_url.to_string();

    #[cfg(not(target_os = "macos"))]
    let data_dir = {
        let dir = webview_data_dir(&app, &account.id)?;
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("创建豆包独立 WebView 目录失败: {e}"))?;
        dir
    };

    let instance_id = NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed);
    let seed_cookie_header = account.cookie_header.clone();
    let stored_session_id = account
        .session_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let should_allow_seed = !account.login_status.eq_ignore_ascii_case(DOUBAO_STATUS_EXPIRED);
    let window_title = format!("豆包 - {}", account.label);
    let label_for_window = webview_label.clone();
    let account_id_for_event = account.id.clone();
    let app_for_thread = app.clone();
    let app_for_event = app.clone();
    let url_for_window = target_url.clone();

    let (tx, rx) = tokio::sync::oneshot::channel::<Result<tauri::WebviewWindow, tauri::Error>>();
    app.run_on_main_thread(move || {
        let mut builder = WebviewWindowBuilder::new(
            &app_for_thread,
            &label_for_window,
            WebviewUrl::External(url_for_window),
        )
        .title(window_title)
        .inner_size(1280.0, 820.0)
        .min_inner_size(860.0, 620.0)
        .center()
        .focused(true);

        #[cfg(target_os = "macos")]
        {
            builder = builder.data_store_identifier(macos_data_store_identifier(&account_id_for_event));
        }

        #[cfg(not(target_os = "macos"))]
        {
            builder = builder.data_directory(data_dir);
        }

        let built = builder.build();
        if let Ok(ref win) = built {
            if should_allow_seed {
                if let Some(ref cookie_header) = seed_cookie_header {
                    if !cookie_header.trim().is_empty() {
                        let existing_snapshot = read_window_doubao_cookies(win)
                            .ok()
                            .map(|cookies| build_snapshot_from_cookies(&cookies));
                        let existing_session_id = existing_snapshot
                            .as_ref()
                            .and_then(|snap| snap.session_id.as_deref())
                            .map(str::trim)
                            .filter(|s| !s.is_empty());
                        let should_seed = match stored_session_id.as_deref() {
                            Some(stored_sid) => existing_session_id != Some(stored_sid),
                            None => existing_session_id.is_none(),
                        };
                        if should_seed {
                            seed_cookies_into_window(win, cookie_header);
                            let _ = win.navigate(target_url);
                        }
                    }
                }
            }

            let cleanup_account_id = account_id_for_event.clone();
            let cleanup_app = app_for_event.clone();
            win.on_window_event(move |event| {
                if matches!(event, WindowEvent::Destroyed) {
                    let removed_watcher = {
                        let mut guard = sessions();
                        guard.as_mut().and_then(|map| {
                            if map
                                .get(&cleanup_account_id)
                                .is_some_and(|sess| sess.instance_id == instance_id)
                            {
                                map.remove(&cleanup_account_id).and_then(|sess| sess.watcher)
                            } else {
                                None
                            }
                        })
                    };
                    if let Some(handle) = removed_watcher {
                        handle.abort();
                    }
                    let _ = cleanup_app.emit("doubao:sessions-changed", ());
                    logger::log_info(&format!(
                        "[Doubao WebView] 账号 {} 的独立窗口已关闭",
                        cleanup_account_id
                    ));
                }
            });
        }

        let _ = tx.send(built);
    })
    .map_err(|e| format!("调度主线程创建豆包窗口失败: {e}"))?;

    let window = rx
        .await
        .map_err(|_| "创建豆包窗口任务已取消".to_string())?
        .map_err(|e| format!("创建豆包网页窗口失败: {e}"))?;
    drop(window);

    // Background watcher: automatically syncs login state from the isolated WebView cookie jar.
    let watcher_app = app.clone();
    let watcher_account_id = account.id.clone();
    let watcher_label = webview_label.clone();
    let watcher_handle = tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(COOKIE_POLL_INTERVAL);
        interval.tick().await; // skip immediate tick; let initial page load start
        loop {
            interval.tick().await;
            if watcher_app.get_webview_window(&watcher_label).is_none() {
                break;
            }
            if let Ok(cookies) = read_cookies_from_window(&watcher_app, &watcher_label).await {
                let snapshot = build_snapshot_from_cookies(&cookies);
                if snapshot.is_logged_in || snapshot.cookie_count > 0 {
                    if let Ok((updated, changed)) =
                        doubao_account::update_account_session_with_options(
                            &watcher_account_id,
                            snapshot,
                            false,
                        )
                    {
                        if changed {
                            let _ = watcher_app.emit(
                                "doubao:account-updated",
                                serde_json::json!({ "accountId": updated.id }),
                            );
                        }
                    }
                }
            }
        }
    });

    let session = DoubaoWebviewSession {
        instance_id,
        id: account.id.clone(),
        account_id: account.id.clone(),
        label: account.label.clone(),
        webview_label: webview_label.clone(),
        chat_url,
        started_at: now_ms(),
        watcher: Some(watcher_handle),
    };
    let info = session_to_info(&session);

    let inserted = {
        let mut guard = sessions();
        if app.get_webview_window(&webview_label).is_some() {
            if let Some(map) = guard.as_mut() {
                if let Some(prev) = map.insert(account.id.clone(), session) {
                    if let Some(handle) = prev.watcher {
                        handle.abort();
                    }
                }
            }
            true
        } else {
            if let Some(handle) = session.watcher {
                handle.abort();
            }
            false
        }
    };

    if !inserted {
        let _ = app.emit("doubao:sessions-changed", ());
        return Err("豆包窗口在初始化完成前已关闭".to_string());
    }

    let _ = doubao_account::switch_account(&account.id);
    let _ = app.emit("doubao:sessions-changed", ());
    logger::log_info(&format!(
        "[Doubao WebView] 已打开账号 {} ({}) 的独立隔离登录窗口",
        account.id, account.label
    ));
    Ok(info)
}

/// Immediately reads cookies from an open Doubao WebView window and updates the stored account.
pub async fn sync_webview_session(
    app: AppHandle,
    account_id: String,
) -> Result<DoubaoAccount, String> {
    let normalized_id = doubao_account::normalize_account_id(&account_id)?;
    let label = {
        let guard = sessions();
        guard
            .as_ref()
            .and_then(|m| m.get(&normalized_id))
            .map(|s| s.webview_label.clone())
            .unwrap_or_else(|| webview_label_for(&normalized_id))
    };

    if app.get_webview_window(&label).is_none() {
        return Err("请先打开该账号的豆包独立窗口后再检测登录态".to_string());
    }

    let cookies = read_cookies_from_window(&app, &label).await?;
    let snapshot = build_snapshot_from_cookies(&cookies);
    let (updated, _) = doubao_account::update_account_session(&normalized_id, snapshot)?;
    let _ = app.emit(
        "doubao:account-updated",
        serde_json::json!({ "accountId": updated.id }),
    );
    Ok(updated)
}

async fn close_webview_locked(app: &AppHandle, account_id: &str) -> Result<(), String> {
    let removed = {
        let mut guard = sessions();
        guard.as_mut().and_then(|m| m.remove(account_id))
    };

    let label = removed
        .as_ref()
        .map(|s| s.webview_label.clone())
        .unwrap_or_else(|| webview_label_for(account_id));

    if let Some(handle) = removed.and_then(|s| s.watcher) {
        handle.abort();
    }

    if app.get_webview_window(&label).is_some() {
        let app_for_window = app.clone();
        let label_for_window = label.clone();
        let (tx, rx) = tokio::sync::oneshot::channel::<Result<(), tauri::Error>>();
        app.run_on_main_thread(move || {
            let result = if let Some(window) = app_for_window.get_webview_window(&label_for_window) {
                window.close()
            } else {
                Ok(())
            };
            let _ = tx.send(result);
        })
        .map_err(|e| format!("调度主线程关闭豆包窗口失败: {e}"))?;
        rx.await
            .map_err(|_| "关闭豆包窗口任务已取消".to_string())?
            .map_err(|e| format!("关闭豆包窗口失败: {e}"))?;

        for _ in 0..40 {
            if app.get_webview_window(&label).is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    let _ = app.emit("doubao:sessions-changed", ());
    Ok(())
}

/// Closes a single account's Doubao WebView window.
pub async fn close_webview(app: AppHandle, account_id: String) -> Result<(), String> {
    let normalized_id = doubao_account::normalize_account_id(&account_id)?;
    let account_lock = account_lifecycle_lock(&normalized_id);
    let _lifecycle_guard = account_lock.lock().await;
    close_webview_locked(&app, &normalized_id).await
}

/// Closes all currently open Doubao WebView windows.
pub async fn close_all_webviews(app: AppHandle) -> Result<usize, String> {
    let account_ids: Vec<String> = {
        let guard = sessions();
        guard
            .as_ref()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default()
    };

    let mut closed = 0usize;
    for id in account_ids {
        if close_webview(app.clone(), id).await.is_ok() {
            closed += 1;
        }
    }
    Ok(closed)
}

/// Lists all currently open Doubao WebView sessions (pruning any closed windows).
pub fn list_webview_sessions(app: &AppHandle) -> Vec<DoubaoSessionInfo> {
    let mut guard = sessions();
    let Some(map) = guard.as_mut() else {
        return Vec::new();
    };

    let stale_ids: Vec<String> = map
        .iter()
        .filter(|(_, sess)| app.get_webview_window(&sess.webview_label).is_none())
        .map(|(id, _)| id.clone())
        .collect();

    for id in stale_ids {
        if let Some(removed) = map.remove(&id) {
            if let Some(handle) = removed.watcher {
                handle.abort();
            }
        }
    }

    map.values().map(session_to_info).collect()
}

async fn remove_webview_data_dir_locked(app: &AppHandle, normalized: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        app.remove_data_store(macos_data_store_identifier(normalized))
            .await
            .map_err(|e| format!("清理账号 {normalized} 的 WebView 数据存储失败: {e}"))
    }

    #[cfg(not(target_os = "macos"))]
    {
        let dir = webview_data_dir(app, normalized)?;
        for attempt in 0..5 {
            match std::fs::symlink_metadata(&dir) {
                Ok(meta) => {
                    let remove_result = if meta.file_type().is_symlink() {
                        std::fs::remove_file(&dir).or_else(|_| std::fs::remove_dir(&dir))
                    } else if meta.is_file() {
                        std::fs::remove_file(&dir)
                    } else {
                        std::fs::remove_dir_all(&dir)
                    };
                    match remove_result {
                        Ok(()) => {
                            if matches!(
                                std::fs::symlink_metadata(&dir),
                                Err(e) if e.kind() == std::io::ErrorKind::NotFound
                            ) {
                                return Ok(());
                            }
                            if attempt < 4 {
                                tokio::time::sleep(Duration::from_millis(200)).await;
                            } else {
                                return Err(format!(
                                    "清理账号 {normalized} 的缓存目录失败（目录仍存在）"
                                ));
                            }
                        }
                        Err(_) if attempt < 4 => {
                            tokio::time::sleep(Duration::from_millis(200)).await;
                        }
                        Err(err) => {
                            return Err(format!(
                                "清理账号 {normalized} 的缓存目录失败（可能仍被占用）: {err}"
                            ));
                        }
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(_) if attempt < 4 => {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
                Err(err) => {
                    return Err(format!("检查账号 {normalized} 的缓存目录失败: {err}"));
                }
            }
        }
        Ok(())
    }
}

/// Removes the isolated WebView profile storage for an account.
pub async fn remove_webview_data_dir(app: &AppHandle, account_id: &str) -> Result<(), String> {
    let normalized = doubao_account::normalize_account_id(account_id)?;
    let account_lock = account_lifecycle_lock(&normalized);
    let _lifecycle_guard = account_lock.lock().await;
    remove_webview_data_dir_locked(app, &normalized).await
}

/// Clears both the isolated WebView profile and stored session cookies so the account can sign in fresh.
pub async fn reset_account_session(
    app: AppHandle,
    account_id: String,
) -> Result<DoubaoAccount, String> {
    let normalized = doubao_account::normalize_account_id(&account_id)?;
    let account_lock = account_lifecycle_lock(&normalized);
    let _lifecycle_guard = account_lock.lock().await;

    close_webview_locked(&app, &normalized).await?;
    tokio::time::sleep(Duration::from_millis(250)).await;
    remove_webview_data_dir_locked(&app, &normalized).await?;
    let updated = doubao_account::clear_account_session_data(&normalized)?;
    let _ = app.emit(
        "doubao:account-updated",
        serde_json::json!({ "accountId": updated.id }),
    );
    let _ = app.emit("doubao:sessions-changed", ());
    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_doubao_url_only_allows_https_doubao_hosts() {
        assert!(validate_doubao_url(
            "https://www.doubao.com/chat/?channel=pc_lx_db_03&source=pc_lx_db_03"
        )
        .is_ok());
        assert!(validate_doubao_url("https://doubao.com/chat").is_ok());
        assert!(validate_doubao_url("http://www.doubao.com/chat").is_err());
        assert!(validate_doubao_url("https://evil-doubao.com/chat").is_err());
    }

    #[test]
    fn build_snapshot_from_cookies_detects_session_and_uid() {
        let cookies = vec![
            tauri::webview::Cookie::new("passport_csrf_token", "csrf_1"),
            tauri::webview::Cookie::new("sessionid", "sid_xyz_999999"),
            tauri::webview::Cookie::new("uid_tt", "uid_777"),
        ];
        let snap = build_snapshot_from_cookies(&cookies);
        assert!(snap.is_logged_in);
        assert_eq!(snap.session_id.as_deref(), Some("sid_xyz_999999"));
        assert_eq!(snap.uid.as_deref(), Some("uid_777"));
        assert_eq!(snap.cookie_count, 3);

        let anon = vec![tauri::webview::Cookie::new("ttwid", "anon_123")];
        let anon_snap = build_snapshot_from_cookies(&anon);
        assert!(!anon_snap.is_logged_in);
        assert_eq!(anon_snap.session_id, None);
        assert_eq!(anon_snap.cookie_count, 1);
    }

    #[test]
    fn cookie_matches_doubao_host_and_ignores_expired_cookies() {
        assert!(cookie_matches_doubao_host("doubao.com"));
        assert!(cookie_matches_doubao_host(".doubao.com"));
        assert!(cookie_matches_doubao_host("www.doubao.com"));
        assert!(cookie_matches_doubao_host(".WWW.DOUBAO.COM"));
        assert!(!cookie_matches_doubao_host(""));
        assert!(!cookie_matches_doubao_host("."));
        assert!(!cookie_matches_doubao_host("evil-doubao.com"));
        assert!(!cookie_matches_doubao_host("other.doubao.com"));

        let expired = tauri::webview::Cookie::parse(
            "sessionid=expired_sid; Expires=Thu, 01 Jan 1970 00:00:00 GMT",
        )
        .expect("parse expired cookie")
        .into_owned();
        let active = tauri::webview::Cookie::new("ttwid", "live_1");
        let snap = build_snapshot_from_cookies(&[expired, active]);
        assert!(!snap.is_logged_in);
        assert_eq!(snap.session_id, None);
        assert_eq!(snap.cookie_count, 1);
    }
}
