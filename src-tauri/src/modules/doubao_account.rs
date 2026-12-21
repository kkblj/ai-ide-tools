//! Multi-account storage, cookie parsing, and import/export for Doubao (豆包) accounts.
//!
//! Each Doubao account is backed by:
//! - Encrypted metadata & session cookie snapshot stored under `doubao_accounts/<id>.json`.
//! - An isolated per-account WebView profile managed by `doubao_webview.rs`, allowing unlimited
//!   concurrent Doubao accounts without cookie conflicts.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use uuid::Uuid;

use crate::models::doubao::{
    DoubaoAccount, DoubaoAccountIndex, DoubaoSessionSyncSnapshot, DOUBAO_CHAT_URL,
    DOUBAO_STATUS_EXPIRED, DOUBAO_STATUS_LOGGED_IN, DOUBAO_STATUS_PENDING,
};
use crate::modules::{account, logger, provider_current_state};

const ACCOUNTS_INDEX_FILE: &str = "doubao_accounts.json";
const ACCOUNTS_DIR: &str = "doubao_accounts";

const SESSION_COOKIE_KEYS: [&str; 3] = ["sessionid", "sessionid_ss", "sid_tt"];
const UID_COOKIE_KEYS: [&str; 2] = ["uid_tt", "uid_tt_ss"];

lazy_static::lazy_static! {
    static ref DOUBAO_ACCOUNT_LOCK: Mutex<()> = Mutex::new(());
}

fn now_ts() -> i64 {
    chrono::Utc::now().timestamp()
}

fn get_data_dir() -> Result<PathBuf, String> {
    account::get_data_dir()
}

fn get_accounts_dir() -> Result<PathBuf, String> {
    let dir = get_data_dir()?.join(ACCOUNTS_DIR);
    if !dir.exists() {
        fs::create_dir_all(&dir).map_err(|e| format!("创建豆包账号目录失败: {e}"))?;
    }
    Ok(dir)
}

fn get_accounts_index_path() -> Result<PathBuf, String> {
    Ok(get_data_dir()?.join(ACCOUNTS_INDEX_FILE))
}

pub fn accounts_index_path_string() -> Result<String, String> {
    Ok(
        crate::modules::provider_account_index::storage_path::<DoubaoAccountIndex>(
            &get_accounts_index_path()?,
        )?
        .to_string_lossy()
        .into_owned(),
    )
}

pub fn normalize_account_id(account_id: &str) -> Result<String, String> {
    let trimmed = account_id.trim();
    if trimmed.is_empty() {
        return Err("账号 ID 不能为空".to_string());
    }
    if trimmed == "."
        || trimmed == ".."
        || trimmed.ends_with('.')
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err("账号 ID 非法，包含路径字符".to_string());
    }
    if !trimmed
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || ch == '.')
    {
        return Err("账号 ID 非法，仅允许字母/数字/._-".to_string());
    }
    Ok(trimmed.to_string())
}

const COOKIE_NAME_SEPARATORS: &[u8] = b"()<>@,;:\\\"/[]?={}";

pub(crate) fn is_valid_cookie_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| (0x21..=0x7E).contains(&b) && !COOKIE_NAME_SEPARATORS.contains(&b))
}

pub(crate) fn is_valid_cookie_value(value: &str) -> bool {
    value.bytes().all(|b| b > 0x1F && b != 0x7F && b != b';')
}

fn resolve_account_file_path(account_id: &str) -> Result<PathBuf, String> {
    let normalized = normalize_account_id(account_id)?;
    Ok(get_accounts_dir()?.join(format!("{normalized}.json")))
}

fn stable_hash_prefix(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let mut hex = String::with_capacity(16);
    for byte in &digest[..8] {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

fn new_generated_account_id() -> String {
    let raw = Uuid::new_v4().simple().to_string();
    format!("doubao_{}", &raw[..12])
}

pub fn preview_credential(raw: &str) -> String {
    let trimmed = raw.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 10 {
        return "***".to_string();
    }
    let head: String = chars.iter().take(4).collect();
    let tail: String = chars[chars.len().saturating_sub(4)..].iter().collect();
    format!("{head}...{tail}")
}

/// Parses a raw Cookie header, raw `sessionid` string, or browser-exported Cookie JSON array.
pub fn parse_cookie_input(raw: &str) -> Result<DoubaoSessionSyncSnapshot, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Cookie 或 SessionID 不能为空".to_string());
    }

    let mut pairs: BTreeMap<String, String> = BTreeMap::new();
    let mut session_expires_at: Option<i64> = None;
    let mut parsed_as_json = false;

    if trimmed.starts_with('[') || trimmed.starts_with('{') {
        if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
            if let Some(arr) = value.as_array() {
                parsed_as_json = true;
                for item in arr {
                    let Some(name) = item
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && is_valid_cookie_name(s))
                    else {
                        continue;
                    };
                    let Some(val) = item
                        .get("value")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && is_valid_cookie_value(s))
                    else {
                        continue;
                    };
                    if SESSION_COOKIE_KEYS.contains(&name) {
                        if let Some(exp) = item
                            .get("expirationDate")
                            .or_else(|| item.get("expires"))
                            .and_then(Value::as_f64)
                            .map(|v| v as i64)
                            .filter(|&v| v > 0)
                        {
                            session_expires_at = Some(exp);
                        }
                    }
                    pairs.insert(name.to_string(), val.to_string());
                }
            } else if let Some(obj) = value.as_object() {
                parsed_as_json = true;
                if let Some(cookie_str) = obj
                    .get("cookie_header")
                    .or_else(|| obj.get("cookie"))
                    .or_else(|| obj.get("cookies"))
                    .and_then(Value::as_str)
                {
                    return parse_cookie_input(cookie_str);
                }
                if let Some(sid) = obj
                    .get("session_id")
                    .or_else(|| obj.get("sessionid"))
                    .or_else(|| obj.get("sessionId"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && is_valid_cookie_value(s))
                {
                    pairs.insert("sessionid".to_string(), sid.to_string());
                }
                if let Some(uid) = obj
                    .get("uid")
                    .or_else(|| obj.get("uid_tt"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && is_valid_cookie_value(s))
                {
                    pairs.insert("uid_tt".to_string(), uid.to_string());
                }
            }
        }
    }

    if !parsed_as_json && pairs.is_empty() {
        let stripped = trimmed
            .strip_prefix("Cookie:")
            .or_else(|| trimmed.strip_prefix("cookie:"))
            .unwrap_or(trimmed)
            .trim();

        if stripped.contains('=') {
            for segment in stripped.split(';') {
                let seg = segment.trim();
                if seg.is_empty() {
                    continue;
                }
                if let Some((k, v)) = seg.split_once('=') {
                    let key = k.trim();
                    let val = v.trim();
                    if !key.is_empty()
                        && !val.is_empty()
                        && is_valid_cookie_name(key)
                        && is_valid_cookie_value(val)
                    {
                        pairs.insert(key.to_string(), val.to_string());
                    }
                }
            }
        } else if stripped.len() >= 12
            && !stripped.chars().any(char::is_whitespace)
            && is_valid_cookie_value(stripped)
        {
            pairs.insert("sessionid".to_string(), stripped.to_string());
        }
    }

    let session_id = SESSION_COOKIE_KEYS
        .iter()
        .find_map(|k| pairs.get(*k).cloned())
        .filter(|v| !v.is_empty());

    let Some(session_id) = session_id else {
        return Err(
            "未识别到有效的豆包登录 Cookie（需包含 sessionid / sessionid_ss / sid_tt，或直接粘贴 sessionid 值）"
                .to_string(),
        );
    };

    let uid = UID_COOKIE_KEYS
        .iter()
        .find_map(|k| pairs.get(*k).cloned())
        .filter(|v| !v.is_empty());

    let cookie_header = pairs
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ");

    Ok(DoubaoSessionSyncSnapshot {
        session_id: Some(session_id),
        uid,
        cookie_header: (!cookie_header.is_empty()).then_some(cookie_header),
        cookie_count: pairs.len(),
        session_expires_at,
        is_logged_in: true,
    })
}

pub fn load_account(account_id: &str) -> Option<DoubaoAccount> {
    let path = resolve_account_file_path(account_id).ok()?;
    if !path.exists() {
        return None;
    }
    let content = fs::read_to_string(&path).ok()?;
    match crate::modules::secure_account_storage::deserialize_account_file::<DoubaoAccount>(
        &path, &content,
    ) {
        Ok((account, needs_rotation)) => {
            if needs_rotation {
                let account_for_rewrite = account.clone();
                crate::modules::deferred_account_rewrite::schedule_account_rewrite_if_unchanged(
                    "doubao",
                    account_for_rewrite.id.clone(),
                    path.clone(),
                    content.as_bytes(),
                    move || {
                        crate::modules::secure_account_storage::serialize_account_file(
                            "doubao",
                            &account_for_rewrite,
                        )
                    },
                );
            }
            Some(account)
        }
        Err(_) => None,
    }
}

fn save_account_file(account: &DoubaoAccount) -> Result<(), String> {
    let path = resolve_account_file_path(&account.id)?;
    crate::modules::secure_account_storage::write_account_preserving_switch_time(
        &path, "doubao", account,
    )
    .map_err(|e| format!("保存豆包账号失败: {e}"))
}

fn delete_account_file(account_id: &str) -> Result<(), String> {
    let path = resolve_account_file_path(account_id)?;
    if path.exists() {
        crate::modules::atomic_write::remove_file_locked(&path)
            .map_err(|e| format!("删除豆包账号文件失败: {e}"))?;
    }
    Ok(())
}

fn load_account_index_checked() -> Result<DoubaoAccountIndex, String> {
    crate::modules::provider_account_index::checked(
        &get_accounts_index_path()?,
        crate::modules::provider_index_maintenance::schedule,
        repair_account_index_from_details,
        |index| index.accounts.is_empty(),
    )
}

fn load_account_index() -> DoubaoAccountIndex {
    load_account_index_checked().unwrap_or_else(|error| {
        logger::log_warn(&format!("[Doubao Account] {error}"));
        DoubaoAccountIndex::new()
    })
}

fn save_account_index(index: &DoubaoAccountIndex) -> Result<(), String> {
    crate::modules::provider_account_index::save(&get_accounts_index_path()?, index)
}

fn repair_account_index_from_details(reason: &str) -> Option<DoubaoAccountIndex> {
    let accounts_dir = get_accounts_dir().ok()?;
    let mut accounts = crate::modules::account_index_repair::load_accounts_from_details(
        &accounts_dir,
        |account_id| load_account(account_id),
    )
    .ok()?;
    if accounts.is_empty() {
        return None;
    }
    crate::modules::account_index_repair::sort_accounts_by_recency(
        &mut accounts,
        |a| a.last_used,
        |a| a.created_at,
        |a| a.id.as_str(),
    );
    let mut index = DoubaoAccountIndex::new();
    index.accounts = accounts.iter().map(DoubaoAccount::summary).collect();
    if let Err(err) = save_account_index(&index) {
        logger::log_warn(&format!(
            "[Doubao Account] 保存恢复索引失败: reason={reason}, error={err}"
        ));
        return None;
    }
    Some(index)
}

fn refresh_summary(index: &mut DoubaoAccountIndex, account: &DoubaoAccount) {
    if let Some(item) = index.accounts.iter_mut().find(|a| a.id == account.id) {
        *item = account.summary();
        return;
    }
    index.accounts.push(account.summary());
}

fn next_default_label(existing: &[DoubaoAccount]) -> String {
    let used: HashSet<String> = existing.iter().map(|a| a.label.trim().to_string()).collect();
    for idx in 1..=9999 {
        let candidate = format!("豆包账号 {idx}");
        if !used.contains(&candidate) {
            return candidate;
        }
    }
    format!("豆包账号 {}", existing.len() + 1)
}

pub fn list_accounts() -> Vec<DoubaoAccount> {
    list_accounts_checked().unwrap_or_default()
}

pub fn list_accounts_checked() -> Result<Vec<DoubaoAccount>, String> {
    let index = load_account_index_checked()?;
    let mut accounts = Vec::with_capacity(index.accounts.len());
    let mut seen = HashSet::new();
    for summary in &index.accounts {
        if !seen.insert(summary.id.clone()) {
            continue;
        }
        if let Some(acc) = load_account(&summary.id) {
            accounts.push(acc);
        }
    }
    Ok(accounts)
}

pub fn resolve_current_account_id(accounts: &[DoubaoAccount]) -> Option<String> {
    provider_current_state::resolve_existing_current_account_id(
        "doubao",
        accounts.iter().map(|a| a.id.as_str()),
    )
}

pub fn create_account(
    label: Option<&str>,
    note: Option<&str>,
    chat_url: Option<&str>,
) -> Result<DoubaoAccount, String> {
    let _guard = DOUBAO_ACCOUNT_LOCK
        .lock()
        .map_err(|_| "获取豆包账号锁失败".to_string())?;

    let mut index = load_account_index();
    let existing: Vec<DoubaoAccount> = index
        .accounts
        .iter()
        .filter_map(|s| load_account(&s.id))
        .collect();

    let clean_label = label
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| next_default_label(&existing));
    let clean_note = note
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let clean_url = chat_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let now = now_ts();
    let account = DoubaoAccount {
        id: new_generated_account_id(),
        label: clean_label,
        nickname: None,
        uid: None,
        session_id: None,
        cookie_header: None,
        login_status: DOUBAO_STATUS_PENDING.to_string(),
        session_expires_at: None,
        cookie_count: 0,
        chat_url: clean_url,
        note: clean_note,
        tags: None,
        created_at: now,
        last_used: now,
        last_login_at: None,
        last_checked_at: None,
        last_switched_at: None,
    };

    save_account_file(&account)?;
    refresh_summary(&mut index, &account);
    save_account_index(&index)?;
    Ok(account)
}

pub fn upsert_account_from_cookie(
    cookie_input: &str,
    label: Option<&str>,
    note: Option<&str>,
) -> Result<DoubaoAccount, String> {
    let snapshot = parse_cookie_input(cookie_input)?;
    let _guard = DOUBAO_ACCOUNT_LOCK
        .lock()
        .map_err(|_| "获取豆包账号锁失败".to_string())?;

    let mut index = load_account_index();
    let existing: Vec<DoubaoAccount> = index
        .accounts
        .iter()
        .filter_map(|s| load_account(&s.id))
        .collect();

    let now = now_ts();
    let matched = existing
        .iter()
        .find(|acc| {
            if let (Some(uid), Some(existing_uid)) = (snapshot.uid.as_deref(), acc.uid.as_deref()) {
                if !uid.is_empty() && uid == existing_uid {
                    return true;
                }
            }
            if let (Some(sid), Some(existing_sid)) =
                (snapshot.session_id.as_deref(), acc.session_id.as_deref())
            {
                if !sid.is_empty() && sid == existing_sid {
                    return true;
                }
            }
            false
        })
        .cloned();

    let clean_label = label
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let clean_note = note
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let account = if let Some(mut prev) = matched {
        if let Some(next_label) = clean_label {
            prev.label = next_label;
        }
        if let Some(next_note) = clean_note {
            prev.note = Some(next_note);
        }
        prev.uid = snapshot.uid.or(prev.uid);
        prev.session_id = snapshot.session_id;
        prev.cookie_header = snapshot.cookie_header;
        prev.cookie_count = snapshot.cookie_count;
        prev.session_expires_at = snapshot.session_expires_at.or(prev.session_expires_at);
        prev.login_status = DOUBAO_STATUS_LOGGED_IN.to_string();
        prev.last_login_at = Some(now);
        prev.last_checked_at = Some(now);
        prev.last_used = now;
        prev
    } else {
        let id_seed = snapshot
            .uid
            .as_deref()
            .or(snapshot.session_id.as_deref())
            .unwrap_or("doubao");
        let computed_id = format!("doubao_{}", stable_hash_prefix(id_seed));
        let final_id = if existing.iter().any(|a| a.id == computed_id) {
            new_generated_account_id()
        } else {
            computed_id
        };
        DoubaoAccount {
            id: final_id,
            label: clean_label.unwrap_or_else(|| next_default_label(&existing)),
            nickname: None,
            uid: snapshot.uid,
            session_id: snapshot.session_id,
            cookie_header: snapshot.cookie_header,
            login_status: DOUBAO_STATUS_LOGGED_IN.to_string(),
            session_expires_at: snapshot.session_expires_at,
            cookie_count: snapshot.cookie_count,
            chat_url: None,
            note: clean_note,
            tags: None,
            created_at: now,
            last_used: now,
            last_login_at: Some(now),
            last_checked_at: Some(now),
            last_switched_at: None,
        }
    };

    save_account_file(&account)?;
    refresh_summary(&mut index, &account);
    save_account_index(&index)?;
    Ok(account)
}

pub fn update_account_session(
    account_id: &str,
    snapshot: DoubaoSessionSyncSnapshot,
) -> Result<(DoubaoAccount, bool), String> {
    update_account_session_with_options(account_id, snapshot, true)
}

pub fn update_account_session_with_options(
    account_id: &str,
    snapshot: DoubaoSessionSyncSnapshot,
    touch_when_unchanged: bool,
) -> Result<(DoubaoAccount, bool), String> {
    let _guard = DOUBAO_ACCOUNT_LOCK
        .lock()
        .map_err(|_| "获取豆包账号锁失败".to_string())?;

    let mut account =
        load_account(account_id).ok_or_else(|| format!("豆包账号不存在: {account_id}"))?;
    let now = now_ts();
    let prev_status = account.login_status.clone();
    let prev_sid = account.session_id.clone();
    let prev_uid = account.uid.clone();
    let prev_cookie_count = account.cookie_count;

    if snapshot.is_logged_in {
        account.session_id = snapshot.session_id;
        account.cookie_header = snapshot.cookie_header;
        account.cookie_count = snapshot.cookie_count;
        if snapshot.uid.is_some() {
            account.uid = snapshot.uid;
        }
        if snapshot.session_expires_at.is_some() {
            account.session_expires_at = snapshot.session_expires_at;
        }
        account.login_status = DOUBAO_STATUS_LOGGED_IN.to_string();
        if prev_status != DOUBAO_STATUS_LOGGED_IN || prev_sid != account.session_id {
            account.last_login_at = Some(now);
        }
    } else if prev_status == DOUBAO_STATUS_LOGGED_IN {
        account.session_id = None;
        account.cookie_header = None;
        account.cookie_count = snapshot.cookie_count;
        account.login_status = DOUBAO_STATUS_EXPIRED.to_string();
    } else {
        account.cookie_count = snapshot.cookie_count;
        account.login_status = DOUBAO_STATUS_PENDING.to_string();
    }

    let changed = prev_status != account.login_status
        || prev_sid != account.session_id
        || prev_uid != account.uid
        || prev_cookie_count != account.cookie_count;

    if !changed && !touch_when_unchanged {
        return Ok((account, false));
    }

    account.last_checked_at = Some(now);
    account.last_used = now;

    save_account_file(&account)?;
    let mut index = load_account_index();
    refresh_summary(&mut index, &account);
    save_account_index(&index)?;

    Ok((account, changed))
}

pub fn clear_account_session_data(account_id: &str) -> Result<DoubaoAccount, String> {
    let _guard = DOUBAO_ACCOUNT_LOCK
        .lock()
        .map_err(|_| "获取豆包账号锁失败".to_string())?;

    let mut account =
        load_account(account_id).ok_or_else(|| format!("豆包账号不存在: {account_id}"))?;
    let now = now_ts();
    account.session_id = None;
    account.cookie_header = None;
    account.uid = None;
    account.cookie_count = 0;
    account.session_expires_at = None;
    account.login_status = DOUBAO_STATUS_PENDING.to_string();
    account.last_checked_at = Some(now);
    account.last_used = now;

    save_account_file(&account)?;
    let mut index = load_account_index();
    refresh_summary(&mut index, &account);
    save_account_index(&index)?;
    Ok(account)
}

pub fn update_account_profile(
    account_id: &str,
    label: Option<&str>,
    nickname: Option<&str>,
    note: Option<&str>,
) -> Result<DoubaoAccount, String> {
    let _guard = DOUBAO_ACCOUNT_LOCK
        .lock()
        .map_err(|_| "获取豆包账号锁失败".to_string())?;

    let mut account =
        load_account(account_id).ok_or_else(|| format!("豆包账号不存在: {account_id}"))?;

    if let Some(raw_label) = label {
        let trimmed = raw_label.trim();
        if !trimmed.is_empty() {
            account.label = trimmed.to_string();
        }
    }
    if let Some(raw_nick) = nickname {
        let trimmed = raw_nick.trim();
        account.nickname = (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
    if let Some(raw_note) = note {
        let trimmed = raw_note.trim();
        account.note = (!trimmed.is_empty()).then(|| trimmed.to_string());
    }

    save_account_file(&account)?;
    let mut index = load_account_index();
    refresh_summary(&mut index, &account);
    save_account_index(&index)?;
    Ok(account)
}

pub fn update_account_tags(
    account_id: &str,
    tags: Vec<String>,
) -> Result<DoubaoAccount, String> {
    let _guard = DOUBAO_ACCOUNT_LOCK
        .lock()
        .map_err(|_| "获取豆包账号锁失败".to_string())?;

    let mut account =
        load_account(account_id).ok_or_else(|| format!("豆包账号不存在: {account_id}"))?;
    let mut deduped = Vec::new();
    let mut seen = HashSet::new();
    for tag in tags {
        let trimmed = tag.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_lowercase();
        if seen.insert(lower) {
            deduped.push(trimmed.to_string());
        }
    }
    account.tags = if deduped.is_empty() {
        None
    } else {
        Some(deduped)
    };
    save_account_file(&account)?;
    let mut index = load_account_index();
    refresh_summary(&mut index, &account);
    save_account_index(&index)?;
    Ok(account)
}

pub fn update_account_note(account_id: &str, note: String) -> Result<DoubaoAccount, String> {
    update_account_profile(account_id, None, None, Some(&note))
}

pub fn switch_account(account_id: &str) -> Result<DoubaoAccount, String> {
    let _guard = DOUBAO_ACCOUNT_LOCK
        .lock()
        .map_err(|_| "获取豆包账号锁失败".to_string())?;

    let mut account =
        load_account(account_id).ok_or_else(|| format!("豆包账号不存在: {account_id}"))?;
    let now = now_ts();
    account.last_used = now;
    account.last_switched_at = Some(now);
    save_account_file(&account)?;

    let mut index = load_account_index();
    refresh_summary(&mut index, &account);
    save_account_index(&index)?;

    provider_current_state::set_current_account_id("doubao", Some(&account.id))?;
    Ok(account)
}

pub fn remove_account(account_id: &str) -> Result<(), String> {
    let normalized = normalize_account_id(account_id)?;
    let _guard = DOUBAO_ACCOUNT_LOCK
        .lock()
        .map_err(|_| "获取豆包账号锁失败".to_string())?;

    let mut index = load_account_index();
    index.accounts.retain(|item| item.id != normalized);
    save_account_index(&index)?;
    delete_account_file(&normalized)?;

    if provider_current_state::get_current_account_id("doubao")
        .ok()
        .flatten()
        .as_deref()
        == Some(normalized.as_str())
    {
        let _ = provider_current_state::set_current_account_id("doubao", None);
    }
    Ok(())
}

pub fn remove_accounts(account_ids: &[String]) -> Result<(), String> {
    let _guard = DOUBAO_ACCOUNT_LOCK
        .lock()
        .map_err(|_| "获取豆包账号锁失败".to_string())?;

    let normalized_ids: Vec<String> = account_ids
        .iter()
        .filter_map(|id| normalize_account_id(id).ok())
        .collect();
    let remove_set: HashSet<&str> = normalized_ids.iter().map(String::as_str).collect();
    let mut index = load_account_index();
    index
        .accounts
        .retain(|item| !remove_set.contains(item.id.as_str()));
    save_account_index(&index)?;

    for id in &normalized_ids {
        let _ = delete_account_file(id);
    }
    if let Ok(Some(current)) = provider_current_state::get_current_account_id("doubao") {
        if remove_set.contains(current.as_str()) {
            let _ = provider_current_state::set_current_account_id("doubao", None);
        }
    }
    Ok(())
}

pub fn export_accounts(account_ids: &[String]) -> Result<String, String> {
    let accounts = if account_ids.is_empty() {
        list_accounts()
    } else {
        let mut out = Vec::new();
        for id in account_ids {
            if let Some(acc) = load_account(id) {
                out.push(acc);
            }
        }
        out
    };
    serde_json::to_string_pretty(&accounts).map_err(|e| format!("序列化豆包账号失败: {e}"))
}

pub fn import_from_json(json_content: &str) -> Result<Vec<DoubaoAccount>, String> {
    let trimmed = json_content.trim();
    if trimmed.is_empty() {
        return Err("导入内容不能为空".to_string());
    }

    let parsed: Value =
        serde_json::from_str(trimmed).map_err(|e| format!("JSON 格式无效: {e}"))?;
    let items: Vec<Value> = match parsed {
        Value::Array(arr) => arr,
        Value::Object(mut obj) => {
            if let Some(Value::Array(accounts)) = obj.remove("accounts") {
                accounts
            } else {
                vec![Value::Object(obj)]
            }
        }
        _ => return Err("JSON 必须是账号对象或账号数组".to_string()),
    };

    let _guard = DOUBAO_ACCOUNT_LOCK
        .lock()
        .map_err(|_| "获取豆包账号锁失败".to_string())?;

    let mut index = load_account_index();
    let mut existing: Vec<DoubaoAccount> = index
        .accounts
        .iter()
        .filter_map(|s| load_account(&s.id))
        .collect();
    let mut imported = Vec::new();
    let now = now_ts();

    for item in items {
        let Ok(mut account) = serde_json::from_value::<DoubaoAccount>(item.clone()) else {
            // Fall back to loose cookie/session object
            if let Some(raw_cookie) = item
                .get("cookie_header")
                .or_else(|| item.get("cookie"))
                .or_else(|| item.get("session_id"))
                .or_else(|| item.get("sessionid"))
                .and_then(Value::as_str)
            {
                if let Ok(snapshot) = parse_cookie_input(raw_cookie) {
                    let label = item
                        .get("label")
                        .or_else(|| item.get("name"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| next_default_label(&existing));
                    let acc = DoubaoAccount {
                        id: new_generated_account_id(),
                        label,
                        nickname: item
                            .get("nickname")
                            .and_then(Value::as_str)
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty()),
                        uid: snapshot.uid,
                        session_id: snapshot.session_id,
                        cookie_header: snapshot.cookie_header,
                        login_status: DOUBAO_STATUS_LOGGED_IN.to_string(),
                        session_expires_at: snapshot.session_expires_at,
                        cookie_count: snapshot.cookie_count,
                        chat_url: None,
                        note: item
                            .get("note")
                            .and_then(Value::as_str)
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty()),
                        tags: None,
                        created_at: now,
                        last_used: now,
                        last_login_at: Some(now),
                        last_checked_at: Some(now),
                        last_switched_at: None,
                    };
                    save_account_file(&acc)?;
                    refresh_summary(&mut index, &acc);
                    existing.push(acc.clone());
                    imported.push(acc);
                }
            }
            continue;
        };

        account.id =
            normalize_account_id(&account.id).unwrap_or_else(|_| new_generated_account_id());
        if account.label.trim().is_empty() {
            account.label = next_default_label(&existing);
        }
        if account.created_at <= 0 {
            account.created_at = now;
        }
        if account.last_used <= 0 {
            account.last_used = now;
        }
        if account.login_status.trim().is_empty() {
            account.login_status = if account
                .session_id
                .as_deref()
                .map(str::trim)
                .is_some_and(|s| !s.is_empty())
            {
                DOUBAO_STATUS_LOGGED_IN.to_string()
            } else {
                DOUBAO_STATUS_PENDING.to_string()
            };
        }
        save_account_file(&account)?;
        refresh_summary(&mut index, &account);
        existing.retain(|a| a.id != account.id);
        existing.push(account.clone());
        imported.push(account);
    }

    if imported.is_empty() {
        return Err("未在 JSON 中找到有效的豆包账号记录".to_string());
    }
    save_account_index(&index)?;
    Ok(imported)
}

pub fn resolve_account_chat_url(account: &DoubaoAccount) -> String {
    account
        .chat_url
        .as_deref()
        .map(str::trim)
        .filter(|s| s.starts_with("https://"))
        .unwrap_or(DOUBAO_CHAT_URL)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestEnvGuard {
        dir: PathBuf,
        prev: Option<String>,
    }

    impl TestEnvGuard {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "doubao-account-test-{name}-{}-{}",
                std::process::id(),
                chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("create test data dir");
            let prev = std::env::var("COCKPIT_TOOLS_TEST_DATA_DIR").ok();
            std::env::set_var("COCKPIT_TOOLS_TEST_DATA_DIR", &dir);
            Self { dir, prev }
        }
    }

    impl Drop for TestEnvGuard {
        fn drop(&mut self) {
            match self.prev.as_ref() {
                Some(v) => std::env::set_var("COCKPIT_TOOLS_TEST_DATA_DIR", v),
                None => std::env::remove_var("COCKPIT_TOOLS_TEST_DATA_DIR"),
            }
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn parse_cookie_input_accepts_header_raw_sessionid_and_json_array() {
        let header = parse_cookie_input(
            "Cookie: passport_csrf_token=abc; sessionid=deadbeef1234567890; uid_tt=u_998877",
        )
        .expect("parse cookie header");
        assert_eq!(header.session_id.as_deref(), Some("deadbeef1234567890"));
        assert_eq!(header.uid.as_deref(), Some("u_998877"));
        assert_eq!(header.cookie_count, 3);
        assert!(header.is_logged_in);

        let raw = parse_cookie_input("cafebabe112233445566").expect("parse raw sessionid");
        assert_eq!(raw.session_id.as_deref(), Some("cafebabe112233445566"));
        assert_eq!(
            raw.cookie_header.as_deref(),
            Some("sessionid=cafebabe112233445566")
        );

        let json_cookies = parse_cookie_input(
            r#"[{"name":"sessionid_ss","value":"ss_token_123456","expirationDate":1999999999},{"name":"uid_tt","value":"uid_42"}]"#,
        )
        .expect("parse json cookie array");
        assert_eq!(json_cookies.session_id.as_deref(), Some("ss_token_123456"));
        assert_eq!(json_cookies.uid.as_deref(), Some("uid_42"));
        assert_eq!(json_cookies.session_expires_at, Some(1999999999));

        assert!(parse_cookie_input("foo=bar; hello=world").is_err());
    }

    #[test]
    fn doubao_account_multi_account_crud_session_sync_and_export_roundtrip() {
        let _lock = crate::modules::test_support::env_lock()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _guard = TestEnvGuard::new("crud");

        let acc1 = create_account(Some("主号"), Some("日常对话"), None).expect("create acc1");
        let acc2 = create_account(None, None, None).expect("create acc2");
        assert_eq!(acc1.label, "主号");
        assert_eq!(acc1.login_status, DOUBAO_STATUS_PENDING);
        assert_eq!(acc2.label, "豆包账号 1");

        let (synced, changed) = update_account_session(
            &acc1.id,
            DoubaoSessionSyncSnapshot {
                session_id: Some("sid_abc123456789".to_string()),
                uid: Some("uid_001".to_string()),
                cookie_header: Some("sessionid=sid_abc123456789; uid_tt=uid_001".to_string()),
                cookie_count: 2,
                session_expires_at: Some(2000000000),
                is_logged_in: true,
            },
        )
        .expect("sync acc1 session");
        assert!(changed);
        assert_eq!(synced.login_status, DOUBAO_STATUS_LOGGED_IN);
        assert_eq!(synced.uid.as_deref(), Some("uid_001"));

        let switched = switch_account(&acc1.id).expect("switch acc1");
        assert_eq!(switched.id, acc1.id);
        let listed = list_accounts_checked().expect("list");
        assert_eq!(listed.len(), 2);
        assert_eq!(
            resolve_current_account_id(&listed).as_deref(),
            Some(acc1.id.as_str())
        );

        let exported = export_accounts(&[acc1.id.clone(), acc2.id.clone()]).expect("export");
        remove_accounts(&[acc1.id.clone(), acc2.id.clone()]).expect("remove all");
        assert!(list_accounts_checked().expect("list empty").is_empty());

        let reimported = import_from_json(&exported).expect("reimport");
        assert_eq!(reimported.len(), 2);
        assert_eq!(resolve_account_chat_url(&reimported[0]), DOUBAO_CHAT_URL);
    }

    #[test]
    fn normalize_account_id_and_cookie_validation_reject_unsafe_inputs() {
        assert!(normalize_account_id(".").is_err());
        assert!(normalize_account_id("..").is_err());
        assert!(normalize_account_id("doubao.").is_err());
        assert!(normalize_account_id("a/b").is_err());
        assert!(normalize_account_id("a\\b").is_err());
        assert_eq!(normalize_account_id(" doubao_1 ").as_deref(), Ok("doubao_1"));
        assert_eq!(normalize_account_id("a.b").as_deref(), Ok("a.b"));

        assert!(is_valid_cookie_name("sessionid_ss"));
        assert!(!is_valid_cookie_name(""));
        assert!(!is_valid_cookie_name("bad name"));
        assert!(!is_valid_cookie_name("bad(name)"));
        assert!(!is_valid_cookie_name("bad;name"));

        assert!(is_valid_cookie_value("token_123-abc"));
        assert!(!is_valid_cookie_value("bad;value"));
        assert!(!is_valid_cookie_value("bad\r\nvalue"));
        assert!(!is_valid_cookie_value("bad\x7fvalue"));

        let parsed = parse_cookie_input(
            "bad(name)=skipme; sessionid=valid_sid_123456; ctrl=bad\nval; uid_tt=u_1",
        )
        .expect("skip invalid pairs while keeping valid session");
        assert_eq!(parsed.session_id.as_deref(), Some("valid_sid_123456"));
        assert_eq!(parsed.uid.as_deref(), Some("u_1"));
        assert_eq!(parsed.cookie_count, 2);

        assert!(parse_cookie_input(
            r#"[{"name":"sessionid","value":"bad;value"}]"#,
        )
        .is_err());
        assert!(parse_cookie_input(
            r#"[{"name":"sessionid","value":"bad\r\nvalue"}]"#,
        )
        .is_err());
        assert!(parse_cookie_input(
            r#"[{"name":"bad(name)","value":"valid_token_123456"}]"#,
        )
        .is_err());
    }
}
