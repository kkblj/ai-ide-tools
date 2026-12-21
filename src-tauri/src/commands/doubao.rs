use tauri::Emitter;

use crate::models::doubao::{
    DoubaoAccount, DoubaoBatchImportFailure, DoubaoBatchImportResult, DoubaoCookieImportEntry,
    DoubaoSessionInfo,
};
use crate::modules::{doubao_account, doubao_webview, logger};

#[tauri::command]
pub fn list_doubao_accounts() -> Result<Vec<DoubaoAccount>, String> {
    doubao_account::list_accounts_checked()
}

#[tauri::command]
pub fn create_doubao_account(
    app: tauri::AppHandle,
    label: Option<String>,
    note: Option<String>,
    chat_url: Option<String>,
) -> Result<DoubaoAccount, String> {
    let account = doubao_account::create_account(
        label.as_deref(),
        note.as_deref(),
        chat_url.as_deref(),
    )?;
    let _ = crate::modules::tray::update_tray_menu(&app);
    Ok(account)
}

#[tauri::command]
pub async fn delete_doubao_account(
    app: tauri::AppHandle,
    account_id: String,
) -> Result<(), String> {
    let _ = doubao_webview::close_webview(app.clone(), account_id.clone()).await;
    doubao_account::remove_account(&account_id)?;
    if let Err(err) = doubao_webview::remove_webview_data_dir(&app, &account_id).await {
        logger::log_warn(&format!("[Doubao WebView] {err}"));
    }
    let _ = crate::modules::tray::update_tray_menu(&app);
    Ok(())
}

#[tauri::command]
pub async fn delete_doubao_accounts(
    app: tauri::AppHandle,
    account_ids: Vec<String>,
) -> Result<(), String> {
    for id in &account_ids {
        let _ = doubao_webview::close_webview(app.clone(), id.clone()).await;
    }
    doubao_account::remove_accounts(&account_ids)?;
    for id in &account_ids {
        if let Err(err) = doubao_webview::remove_webview_data_dir(&app, id).await {
            logger::log_warn(&format!("[Doubao WebView] {err}"));
        }
    }
    let _ = crate::modules::tray::update_tray_menu(&app);
    Ok(())
}

#[tauri::command]
pub fn import_doubao_from_json(
    app: tauri::AppHandle,
    json_content: String,
) -> Result<Vec<DoubaoAccount>, String> {
    let imported = doubao_account::import_from_json(&json_content)?;
    let _ = crate::modules::tray::update_tray_menu(&app);
    Ok(imported)
}

#[tauri::command]
pub fn export_doubao_accounts(account_ids: Vec<String>) -> Result<String, String> {
    doubao_account::export_accounts(&account_ids)
}

#[tauri::command]
pub fn add_doubao_account_with_cookie(
    app: tauri::AppHandle,
    cookie: String,
    label: Option<String>,
    note: Option<String>,
) -> Result<DoubaoAccount, String> {
    let account = doubao_account::upsert_account_from_cookie(
        &cookie,
        label.as_deref(),
        note.as_deref(),
    )?;
    let _ = crate::modules::tray::update_tray_menu(&app);
    Ok(account)
}

#[tauri::command]
pub fn batch_add_doubao_accounts_with_cookies(
    app: tauri::AppHandle,
    entries: Vec<DoubaoCookieImportEntry>,
) -> Result<DoubaoBatchImportResult, String> {
    let total = entries.len();
    let mut imported = Vec::new();
    let mut failed = Vec::new();

    for (index, entry) in entries.into_iter().enumerate() {
        let preview = doubao_account::preview_credential(&entry.cookie);
        let _ = app.emit(
            "doubao:cookie-import-progress",
            serde_json::json!({
                "current": index + 1,
                "total": total,
                "preview": preview,
            }),
        );
        match doubao_account::upsert_account_from_cookie(
            &entry.cookie,
            entry.label.as_deref(),
            entry.note.as_deref(),
        ) {
            Ok(account) => imported.push(account),
            Err(error) => failed.push(DoubaoBatchImportFailure { preview, error }),
        }
    }

    if !imported.is_empty() {
        let _ = crate::modules::tray::update_tray_menu(&app);
    }

    Ok(DoubaoBatchImportResult { imported, failed })
}

#[tauri::command]
pub fn update_doubao_account_profile(
    account_id: String,
    label: Option<String>,
    nickname: Option<String>,
    note: Option<String>,
) -> Result<DoubaoAccount, String> {
    doubao_account::update_account_profile(
        &account_id,
        label.as_deref(),
        nickname.as_deref(),
        note.as_deref(),
    )
}

#[tauri::command]
pub fn update_doubao_account_tags(
    account_id: String,
    tags: Vec<String>,
) -> Result<DoubaoAccount, String> {
    doubao_account::update_account_tags(&account_id, tags)
}

#[tauri::command]
pub fn update_doubao_account_note(
    account_id: String,
    note: String,
) -> Result<DoubaoAccount, String> {
    doubao_account::update_account_note(&account_id, note)
}

#[tauri::command]
pub fn get_doubao_accounts_index_path() -> Result<String, String> {
    doubao_account::accounts_index_path_string()
}

#[tauri::command]
pub async fn switch_doubao_account(
    app: tauri::AppHandle,
    account_id: String,
) -> Result<String, String> {
    let account = doubao_account::switch_account(&account_id)?;
    let _ = crate::modules::tray::update_tray_menu(&app);
    Ok(format!("已切换至豆包账号: {}", account.label))
}

#[tauri::command]
pub async fn open_doubao_webview(
    app: tauri::AppHandle,
    account_id: String,
    chat_url: Option<String>,
) -> Result<DoubaoSessionInfo, String> {
    doubao_webview::open_webview(app, account_id, chat_url).await
}

#[tauri::command]
pub async fn close_doubao_webview(
    app: tauri::AppHandle,
    account_id: String,
) -> Result<(), String> {
    doubao_webview::close_webview(app, account_id).await
}

#[tauri::command]
pub async fn close_all_doubao_webviews(app: tauri::AppHandle) -> Result<usize, String> {
    doubao_webview::close_all_webviews(app).await
}

#[tauri::command]
pub fn list_doubao_webview_sessions(
    app: tauri::AppHandle,
) -> Result<Vec<DoubaoSessionInfo>, String> {
    Ok(doubao_webview::list_webview_sessions(&app))
}

#[tauri::command]
pub async fn sync_doubao_webview_session(
    app: tauri::AppHandle,
    account_id: String,
) -> Result<DoubaoAccount, String> {
    doubao_webview::sync_webview_session(app, account_id).await
}

#[tauri::command]
pub async fn reset_doubao_account_session(
    app: tauri::AppHandle,
    account_id: String,
) -> Result<DoubaoAccount, String> {
    doubao_webview::reset_account_session(app, account_id).await
}
