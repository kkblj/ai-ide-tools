//! CodeBuddy 本地会话跨账号迁移。
//!
//! 官方客户端将正文按 UID 存在 CodeBuddyExtension 下，同时在每个实例自己的
//! codebuddy-sessions.vscdb 中按 userId 过滤会话。切号时必须同时处理两处。

use rusqlite::{types::ValueRef, Connection, TransactionBehavior};
use serde_json::{Map, Value};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::modules::{atomic_write, logger};

static TRANSFER_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodebuddySessionTransferReport {
    pub added_conversations: usize,
    pub replaced_conversations: usize,
    pub updated_session_rows: usize,
    pub scanned_workspaces: usize,
    pub(crate) skipped_empty_index_workspaces: usize,
}

pub fn extract_codebuddy_uid(session_json: &str) -> Option<String> {
    let value: Value = serde_json::from_str(session_json).ok()?;
    let account_uid = value
        .pointer("/account/uid")
        .or_else(|| value.pointer("/account/id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(uid) = account_uid {
        return Some(uid.to_string());
    }

    value
        .get("accessToken")
        .and_then(Value::as_str)
        .and_then(|value| value.split_once('+').map(|(uid, _)| uid.trim()))
        .filter(|uid| !uid.is_empty())
        .map(ToOwned::to_owned)
}

pub fn transfer_local_sessions(
    user_data_dir: &Path,
    source_uid: &str,
    target_uid: &str,
) -> Result<CodebuddySessionTransferReport, String> {
    validate_uid(source_uid)?;
    validate_uid(target_uid)?;
    if source_uid == target_uid {
        return Ok(CodebuddySessionTransferReport::default());
    }

    let transfer_lock = TRANSFER_LOCK.get_or_init(|| Mutex::new(()));
    let _guard = transfer_lock
        .try_lock()
        .map_err(|_| "CodeBuddy 本地会话合并正在进行，请稍后重试".to_string())?;

    let operation_id = operation_id();
    let extension_data_dir = codebuddy_extension_data_dir()?;
    let backup_root = crate::modules::backup_storage::behavior_backup_dir(
        "codebuddy",
        &crate::modules::backup_storage::scope_for_path(user_data_dir),
        &operation_id,
    )?;

    let report = transfer_codebuddy_history(
        &extension_data_dir,
        user_data_dir,
        source_uid,
        target_uid,
        &backup_root,
    )?;

    let _ = crate::modules::backup_storage::prune_behavior_backups(
        "codebuddy",
        &crate::modules::backup_storage::scope_for_path(user_data_dir),
    );

    logger::log_info(&format!(
        "[CodeBuddy Session Transfer] 合并完成: source_uid={}, target_uid={}, workspaces={}, skipped_empty_index={}, added={}, replaced={}, db_rows={}",
        source_uid,
        target_uid,
        report.scanned_workspaces,
        report.skipped_empty_index_workspaces,
        report.added_conversations,
        report.replaced_conversations,
        report.updated_session_rows
    ));
    Ok(report)
}

fn transfer_codebuddy_history(
    extension_data_dir: &Path,
    user_data_dir: &Path,
    source_uid: &str,
    target_uid: &str,
    backup_root: &Path,
) -> Result<CodebuddySessionTransferReport, String> {
    let mut available = HashSet::new();
    let mut report = sync_history(
        extension_data_dir,
        source_uid,
        target_uid,
        backup_root,
        Some(&mut available),
        false,
    )?;
    // A skipped workspace still belongs to its original account. Move only
    // rows whose source conversation is confirmed available in the target.
    let selected = (report.skipped_empty_index_workspaces > 0).then_some(&available);
    report.updated_session_rows = remap_session_database_rows(
        &user_data_dir.join("codebuddy-sessions.vscdb"),
        source_uid,
        target_uid,
        backup_root,
        selected,
    )?;
    Ok(report)
}

fn validate_uid(uid: &str) -> Result<(), String> {
    let trimmed = uid.trim();
    if trimmed.is_empty() || trimmed != uid {
        return Err("CodeBuddy UID 为空或包含首尾空白".to_string());
    }
    if uid.contains('/') || uid.contains('\\') || uid.contains("..") || uid.contains('\0') {
        return Err("CodeBuddy UID 包含不安全的路径字符".to_string());
    }
    let mut components = Path::new(uid).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err("CodeBuddy UID 不是安全的单级路径".to_string()),
    }
}

fn codebuddy_extension_data_dir() -> Result<PathBuf, String> {
    let home = dirs::home_dir().ok_or("无法获取用户主目录")?;
    #[cfg(target_os = "macos")]
    let root = home
        .join("Library")
        .join("Application Support")
        .join("CodeBuddyExtension");
    #[cfg(target_os = "windows")]
    let root = home
        .join("AppData")
        .join("Local")
        .join("CodeBuddyExtension");
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let root = home.join(".local").join("share").join("CodeBuddyExtension");
    Ok(root.join("Data"))
}

fn operation_id() -> String {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{}-{}", timestamp, std::process::id())
}

#[cfg(test)]
pub(crate) fn sync_history_between_accounts(
    extension_data_dir: &Path,
    source_uid: &str,
    target_uid: &str,
    backup_root: &Path,
) -> Result<CodebuddySessionTransferReport, String> {
    sync_history_between_accounts_with_available(
        extension_data_dir,
        source_uid,
        target_uid,
        backup_root,
        None,
    )
}

pub(crate) fn sync_history_between_accounts_with_available(
    extension_data_dir: &Path,
    source_uid: &str,
    target_uid: &str,
    backup_root: &Path,
    available: Option<&mut HashSet<String>>,
) -> Result<CodebuddySessionTransferReport, String> {
    let transfer_lock = TRANSFER_LOCK.get_or_init(|| Mutex::new(()));
    let _guard = transfer_lock
        .try_lock()
        .map_err(|_| "CodeBuddy 本地会话合并正在进行，请稍后重试".to_string())?;
    sync_history_between_accounts_locked(
        extension_data_dir,
        source_uid,
        target_uid,
        backup_root,
        available,
    )
}

fn sync_history_between_accounts_locked(
    extension_data_dir: &Path,
    source_uid: &str,
    target_uid: &str,
    backup_root: &Path,
    available: Option<&mut HashSet<String>>,
) -> Result<CodebuddySessionTransferReport, String> {
    sync_history(
        extension_data_dir,
        source_uid,
        target_uid,
        backup_root,
        available,
        true,
    )
}

fn sync_history(
    extension_data_dir: &Path,
    source_uid: &str,
    target_uid: &str,
    backup_root: &Path,
    mut available: Option<&mut HashSet<String>>,
    allow_shared_workbuddy_junctions: bool,
) -> Result<CodebuddySessionTransferReport, String> {
    let mut report = CodebuddySessionTransferReport::default();
    let source_outer = extension_data_dir.join(source_uid);
    if !source_outer.is_dir() {
        return Ok(report);
    }
    reject_symlink_if_exists(&source_outer)?;
    let target_outer = extension_data_dir.join(target_uid);
    reject_symlink_if_exists(&target_outer)?;

    let ide_entries = fs::read_dir(&source_outer).map_err(|error| {
        format!(
            "读取 CodeBuddy 会话根目录失败: path={}, error={}",
            source_outer.display(),
            error
        )
    })?;

    for ide_entry in ide_entries {
        let ide_entry =
            ide_entry.map_err(|error| format!("读取 CodeBuddy IDE 目录失败: {}", error))?;
        let metadata = fs::symlink_metadata(ide_entry.path())
            .map_err(|error| format!("读取 CodeBuddy IDE 目录属性失败: {}", error))?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            continue;
        }
        let ide_name = ide_entry.file_name();
        let source_account_root = ide_entry.path().join(source_uid);
        let source_history_root = source_account_root.join("history");
        if !source_history_root.is_dir() {
            continue;
        }
        let target_account_root = extension_data_dir
            .join(target_uid)
            .join(&ide_name)
            .join(target_uid);
        reject_symlink_if_exists(&extension_data_dir.join(target_uid).join(&ide_name))?;
        if allow_shared_workbuddy_junctions
            && workbuddy_junctions_share_directory(&source_account_root, &target_account_root)?
        {
            continue;
        }
        reject_symlink_if_exists(&source_account_root)?;
        reject_symlink_if_exists(&source_history_root)?;
        reject_symlink_if_exists(&target_account_root)?;
        let target_history_root = target_account_root.join("history");
        reject_symlink_if_exists(&target_history_root)?;

        let workspaces = fs::read_dir(&source_history_root).map_err(|error| {
            format!(
                "读取 CodeBuddy 工作区会话目录失败: path={}, error={}",
                source_history_root.display(),
                error
            )
        })?;
        for workspace_entry in workspaces {
            let workspace_entry = workspace_entry
                .map_err(|error| format!("读取 CodeBuddy 工作区目录失败: {}", error))?;
            let metadata = fs::symlink_metadata(workspace_entry.path())
                .map_err(|error| format!("读取 CodeBuddy 工作区目录属性失败: {}", error))?;
            if !metadata.is_dir() || metadata.file_type().is_symlink() {
                continue;
            }
            let workspace_name = workspace_entry.file_name();
            let source_workspace = workspace_entry.path();
            let target_workspace = target_history_root.join(&workspace_name);
            reject_symlink_if_exists(&target_workspace)?;
            let workspace_backup = backup_root
                .join("history")
                .join(&ide_name)
                .join(&workspace_name);
            let delta = merge_workspace_history(
                &source_workspace,
                &target_workspace,
                &source_account_root,
                &target_account_root,
                &workspace_name,
                &workspace_backup,
                available.as_deref_mut(),
            )?;
            report.scanned_workspaces += 1;
            report.added_conversations += delta.added_conversations;
            report.replaced_conversations += delta.replaced_conversations;
            report.skipped_empty_index_workspaces += delta.skipped_empty_index_workspaces;
        }
    }
    Ok(report)
}

fn merge_workspace_history(
    source_workspace: &Path,
    target_workspace: &Path,
    source_account_root: &Path,
    target_account_root: &Path,
    workspace_name: &std::ffi::OsStr,
    backup_root: &Path,
    mut available: Option<&mut HashSet<String>>,
) -> Result<CodebuddySessionTransferReport, String> {
    let source_index_path = source_workspace.join("index.json");
    if !source_index_path.is_file() {
        return Ok(CodebuddySessionTransferReport::default());
    }
    let allow_empty = true;
    let Some(source_index) = read_workspace_index(&source_index_path, allow_empty)? else {
        return Ok(skip_empty_workspace(&source_index_path));
    };

    if !target_workspace.exists() {
        copy_dir_atomic(source_workspace, target_workspace)?;
        copy_auxiliary_workspace_roots(source_account_root, target_account_root, workspace_name)?;
        let entries = conversations(&source_index);
        if let Some(available) = available {
            for id in entries.iter().filter_map(conversation_id) {
                if validate_conversation_id(id).is_ok() && target_workspace.join(id).is_dir() {
                    available.insert(id.to_owned());
                }
            }
        }
        return Ok(CodebuddySessionTransferReport {
            added_conversations: entries.len(),
            ..CodebuddySessionTransferReport::default()
        });
    }

    let target_index_path = target_workspace.join("index.json");
    let mut index_backup_created = false;
    let mut target_index = match read_workspace_index(&target_index_path, allow_empty)? {
        Some(index) => index,
        None => {
            // An index can be initialized only when the workspace has no
            // existing history whose metadata we cannot reconstruct.
            for entry in fs::read_dir(target_workspace).map_err(|error| {
                format!("读取 CodeBuddy 目标工作区失败: path={}, error={error}", target_workspace.display())
            })? {
                if entry.map_err(|error| format!("读取 CodeBuddy 工作区条目失败: {error}"))?
                    .file_name() != "index.json"
                {
                    return Ok(skip_empty_workspace(&target_index_path));
                }
            }
            if let Some(index) = read_workspace_index(&target_index_path, true)? {
                index
            } else {
                let mut index = source_index.as_object().cloned().unwrap_or_default();
                index.remove("current");
                index.insert("conversations".to_string(), Value::Array(Vec::new()));
                let index = Value::Object(index);
                ensure_workspace_index_backup(&target_index_path, backup_root, &mut index_backup_created)?;
                // Initialize first so an interrupted merge can use the normal
                // indexed path and retry without losing existing directories.
                let serialized = serde_json::to_string_pretty(&index)
                    .map_err(|error| format!("序列化 CodeBuddy 工作区索引失败: {error}"))?;
                atomic_write::write_string_atomic(&target_index_path, &serialized)?;
                index
            }
        }
    };
    let source_recent = read_workspace_recent(&source_workspace.join("recent.json"))?;
    let target_recent_path = target_workspace.join("recent.json");
    let mut target_recent = read_workspace_recent(&target_recent_path)?;
    let target_had_recent = target_recent_path.is_file();
    let mut source_conversations = conversations(&source_index);
    let mut target_conversations = conversations(&target_index);
    apply_workspace_recent(&mut source_conversations, source_recent.as_ref());
    apply_workspace_recent(&mut target_conversations, target_recent.as_ref());
    if source_recent.is_some() && target_recent.is_none() {
        target_recent = Some(Map::new());
    }
    let mut recent_changed = false;
    let mut target_positions = HashMap::new();
    let mut merged = Vec::with_capacity(target_conversations.len());
    let mut index_changed = false;
    for conversation in target_conversations {
        if let Some(id) = conversation_id(&conversation) {
            if let Some(existing_index) = target_positions.get(id).copied() {
                if conversation_is_newer(&conversation, &merged[existing_index]) {
                    merged[existing_index] = conversation;
                }
                index_changed = true;
                continue;
            }
            target_positions.insert(id.to_string(), merged.len());
        }
        merged.push(conversation);
    }

    let mut known_conversation_ids: HashSet<String> = target_positions.keys().cloned().collect();
    let mut report = CodebuddySessionTransferReport::default();
    for source_conversation in source_conversations {
        let Some(id) = conversation_id(&source_conversation) else {
            continue;
        };
        validate_conversation_id(id)?;
        known_conversation_ids.insert(id.to_string());
        let source_conversation_dir = source_workspace.join(id);
        if !source_conversation_dir.is_dir() {
            logger::log_warn(&format!(
                "[CodeBuddy Session Transfer] 来源会话目录不存在，已跳过: {}",
                source_conversation_dir.display()
            ));
            continue;
        }
        if let Some(available) = available.as_deref_mut() {
            available.insert(id.to_owned());
        }

        match target_positions.get(id).copied() {
            None => {
                ensure_workspace_index_backup(
                    &target_index_path,
                    backup_root,
                    &mut index_backup_created,
                )?;
                let target_conversation_dir = target_workspace.join(id);
                reject_symlink_if_exists(&target_conversation_dir)?;
                if target_conversation_dir.exists() && !target_conversation_dir.is_dir() {
                    return Err(format!(
                        "CodeBuddy 目标会话路径不是目录: {}",
                        target_conversation_dir.display()
                    ));
                }
                let replace_orphaned = target_conversation_dir.exists();
                if target_conversation_dir.exists() {
                    let backup = backup_root.join("orphaned-conversations").join(id);
                    if !backup.exists() {
                        copy_dir_recursive(&target_conversation_dir, &backup)?;
                    }
                    replace_dir_atomic(&source_conversation_dir, &target_conversation_dir)?;
                } else {
                    copy_dir_atomic(&source_conversation_dir, &target_conversation_dir)?;
                }
                copy_auxiliary_conversation(
                    source_account_root,
                    target_account_root,
                    workspace_name,
                    id,
                    replace_orphaned,
                    backup_root,
                )?;
                target_positions.insert(id.to_string(), merged.len());
                if let Some(recent) = &mut target_recent {
                    recent_changed |= update_workspace_recent(recent, id, &source_conversation);
                }
                merged.push(source_conversation);
                report.added_conversations += 1;
                index_changed = true;
            }
            Some(target_index) => {
                let target_conversation_dir = target_workspace.join(id);
                reject_symlink_if_exists(&target_conversation_dir)?;
                if target_conversation_dir.exists() && !target_conversation_dir.is_dir() {
                    return Err(format!(
                        "CodeBuddy 目标会话路径不是目录: {}",
                        target_conversation_dir.display()
                    ));
                }
                if should_replace_existing_conversation(
                    &source_conversation,
                    &merged[target_index],
                    &source_conversation_dir,
                    &target_conversation_dir,
                ) {
                    ensure_workspace_index_backup(
                        &target_index_path,
                        backup_root,
                        &mut index_backup_created,
                    )?;
                    if target_conversation_dir.exists() {
                        let backup = backup_root.join("conversations").join(id);
                        if !backup.exists() {
                            copy_dir_recursive(&target_conversation_dir, &backup)?;
                        }
                    }
                    replace_dir_atomic(&source_conversation_dir, &target_conversation_dir)?;
                    copy_auxiliary_conversation(
                        source_account_root,
                        target_account_root,
                        workspace_name,
                        id,
                        true,
                        backup_root,
                    )?;
                    if let Some(recent) = &mut target_recent {
                        recent_changed |= update_workspace_recent(recent, id, &source_conversation);
                    }
                    merged[target_index] = source_conversation;
                    report.replaced_conversations += 1;
                    index_changed = true;
                }
            }
        }
    }

    merged.sort_by(|left, right| compare_conversation_recency(right, left));
    if let Some(object) = target_index.as_object_mut() {
        object.insert("conversations".to_string(), Value::Array(merged.clone()));
    }

    let source_current = source_index
        .get("current")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty());
    if let Some(source_current) = source_current {
        let current_exists = merged
            .iter()
            .any(|conversation| conversation_id(conversation) == Some(source_current));
        if current_exists
            && target_index.get("current").and_then(Value::as_str) != Some(source_current)
        {
            if let Some(object) = target_index.as_object_mut() {
                object.insert(
                    "current".to_string(),
                    Value::String(source_current.to_string()),
                );
            }
            index_changed = true;
        }
    }

    if index_changed {
        ensure_workspace_index_backup(&target_index_path, backup_root, &mut index_backup_created)?;
        let serialized = serde_json::to_string_pretty(&target_index)
            .map_err(|error| format!("序列化 CodeBuddy 工作区索引失败: {}", error))?;
        atomic_write::write_string_atomic(&target_index_path, &serialized)?;
    }
    if let Some(recent) = target_recent.filter(|_| recent_changed) {
        if target_had_recent {
            fs::create_dir_all(backup_root).map_err(|error| {
                format!(
                    "创建 CodeBuddy 会话备份目录失败: path={}, error={}",
                    backup_root.display(),
                    error
                )
            })?;
            fs::copy(&target_recent_path, backup_root.join("recent.json"))
                .map_err(|error| format!("备份 CodeBuddy 最近会话索引失败: {error}"))?;
        }
        let serialized = serde_json::to_string_pretty(&recent)
            .map_err(|error| format!("序列化 CodeBuddy 最近会话索引失败: {error}"))?;
        atomic_write::write_string_atomic(&target_recent_path, &serialized)?;
    }

    sync_auxiliary_workspace_entries(
        source_account_root,
        target_account_root,
        workspace_name,
        &known_conversation_ids,
        backup_root,
    )?;

    Ok(report)
}

fn ensure_workspace_index_backup(
    target_index_path: &Path,
    backup_root: &Path,
    backup_created: &mut bool,
) -> Result<(), String> {
    if *backup_created {
        return Ok(());
    }
    reject_symlink_if_exists(target_index_path)?;
    if !target_index_path.exists() {
        *backup_created = true;
        return Ok(());
    }
    fs::create_dir_all(backup_root).map_err(|error| {
        format!(
            "创建 CodeBuddy 会话备份目录失败: path={}, error={}",
            backup_root.display(),
            error
        )
    })?;
    fs::copy(target_index_path, backup_root.join("index.json")).map_err(|error| {
        format!(
            "备份 CodeBuddy 工作区索引失败: path={}, error={}",
            target_index_path.display(),
            error
        )
    })?;
    *backup_created = true;
    Ok(())
}

fn skip_empty_workspace(path: &Path) -> CodebuddySessionTransferReport {
    logger::log_warn(&format!(
        "[CodeBuddy Session Transfer] 工作区索引为零字节，保留原会话及账号归属: {}",
        path.display()
    ));
    CodebuddySessionTransferReport {
        skipped_empty_index_workspaces: 1,
        ..CodebuddySessionTransferReport::default()
    }
}

fn read_workspace_index(path: &Path, allow_empty: bool) -> Result<Option<Value>, String> {
    reject_symlink_if_exists(path)?;
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(error) if allow_empty && error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(None);
        }
        Err(error) => {
            return Err(format!(
                "读取 CodeBuddy 工作区索引失败: path={}, error={}",
                path.display(),
                error
            ));
        }
    };
    if allow_empty && content.is_empty() {
        return Ok(None);
    }
    let value: Value = serde_json::from_str(&content).map_err(|error| {
        format!(
            "解析 CodeBuddy 工作区索引失败: path={}, error={}",
            path.display(),
            error
        )
    })?;
    if !value.is_object()
        || value
            .get("conversations")
            .map(|value| !value.is_array())
            .unwrap_or(false)
    {
        return Err(format!("CodeBuddy 工作区索引结构无效: {}", path.display()));
    }
    Ok(Some(value))
}

fn conversations(index: &Value) -> Vec<Value> {
    index
        .get("conversations")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn read_workspace_recent(path: &Path) -> Result<Option<Map<String, Value>>, String> {
    reject_symlink_if_exists(path)?;
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("读取 CodeBuddy 最近会话索引失败: {error}")),
    };
    match serde_json::from_str(&content) {
        Ok(recent) => Ok(Some(recent)),
        Err(error) => {
            // CodeBuddy rebuilds this cache from index.json if it cannot decode it.
            logger::log_warn(&format!(
                "CodeBuddy 最近会话索引损坏，按工作区索引合并: path={}, error={error}",
                path.display()
            ));
            Ok(None)
        }
    }
}

fn parse_timestamp_value(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    if let Some(timestamp) = value.as_i64() {
        return Some(timestamp);
    }
    value
        .as_str()
        .and_then(|timestamp| chrono::DateTime::parse_from_rfc3339(timestamp).ok())
        .map(|timestamp| timestamp.timestamp_millis())
}

// Newer clients persist message times separately and overlay them on index.json.
fn apply_workspace_recent(items: &mut [Value], recent: Option<&Map<String, Value>>) {
    let Some(recent) = recent else { return };
    for item in items {
        let Some(recent_value) = conversation_id(item).and_then(|id| recent.get(id)) else {
            continue;
        };
        let Some(recent_ms) = parse_timestamp_value(Some(recent_value)) else {
            continue;
        };
        if recent_ms > conversation_timestamp(item) {
            item["lastMessageAt"] = recent_value.clone();
        }
    }
}

fn update_workspace_recent(recent: &mut Map<String, Value>, id: &str, conversation: &Value) -> bool {
    let time = &conversation["lastMessageAt"];
    let timestamp = time
        .as_str()
        .filter(|value| chrono::DateTime::parse_from_rfc3339(value).is_ok())
        .map(str::to_owned)
        .or_else(|| {
            chrono::DateTime::from_timestamp_millis(time.as_i64()?)
                .map(|time| time.to_rfc3339())
        });
    if let Some(timestamp) = timestamp {
        let value = Value::String(timestamp);
        if recent.get(id) == Some(&value) {
            return false;
        }
        recent.insert(id.to_owned(), value);
        true
    } else {
        recent.remove(id).is_some()
    }
}

fn conversation_id(conversation: &Value) -> Option<&str> {
    conversation.get("id").and_then(Value::as_str)
}

fn validate_conversation_id(id: &str) -> Result<(), String> {
    let trimmed = id.trim();
    if trimmed.is_empty() || trimmed != id {
        return Err("CodeBuddy conversationId 为空或包含首尾空白".to_string());
    }
    if id.contains('/') || id.contains('\\') || id.contains("..") || id.contains('\0') {
        return Err("CodeBuddy conversationId 包含不安全的路径字符".to_string());
    }
    let mut components = Path::new(id).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err("CodeBuddy conversationId 不是安全的单级路径".to_string()),
    }
}

fn reject_symlink_if_exists(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(format!(
            "拒绝通过符号链接读写 CodeBuddy 会话: {}",
            path.display()
        )),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "读取 CodeBuddy 会话路径属性失败: path={}, error={}",
            path.display(),
            error
        )),
    }
}

#[cfg(target_os = "windows")]
fn workbuddy_junctions_share_directory(source: &Path, target: &Path) -> Result<bool, String> {
    let is_junction = |path: &Path| -> std::io::Result<bool> {
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.file_type().is_symlink() => junction::exists(path),
            Ok(_) => Ok(false),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    };
    let already_shared = || -> std::io::Result<bool> {
        if !is_junction(target)? || !is_junction(source)? {
            return Ok(false);
        }
        // Aliases of the same history need no file writes. WorkBuddy still remaps its database.
        Ok(source.canonicalize()? == target.canonicalize()?)
    };
    already_shared().map_err(|error| format!("读取 WorkBuddy 会话目录联接失败: {}", error))
}

#[cfg(not(target_os = "windows"))]
fn workbuddy_junctions_share_directory(_source: &Path, _target: &Path) -> Result<bool, String> {
    Ok(false)
}

fn conversation_is_newer(source: &Value, target: &Value) -> bool {
    compare_conversation_recency(source, target) == Ordering::Greater
}

fn should_replace_existing_conversation(
    source: &Value,
    target: &Value,
    source_dir: &Path,
    target_dir: &Path,
) -> bool {
    if !target_dir.is_dir() {
        return true;
    }
    match compare_conversation_recency(source, target) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => match (latest_path_mtime(source_dir), latest_path_mtime(target_dir)) {
            (Some(source_mtime), Some(target_mtime)) => source_mtime > target_mtime,
            _ => false,
        },
    }
}

fn latest_path_mtime(path: &Path) -> Option<SystemTime> {
    fn walk(path: &Path, depth: usize, latest: &mut Option<SystemTime>) {
        if depth > 8 {
            return;
        }
        let Ok(metadata) = fs::symlink_metadata(path) else {
            return;
        };
        if metadata.file_type().is_symlink() {
            return;
        }
        if metadata.is_file() {
            if let Ok(modified) = metadata.modified() {
                if latest.is_none_or(|current| modified > current) {
                    *latest = Some(modified);
                }
            }
            return;
        }
        if !metadata.is_dir() {
            return;
        }
        let Ok(entries) = fs::read_dir(path) else {
            return;
        };
        for entry in entries.flatten() {
            walk(&entry.path(), depth + 1, latest);
        }
    }
    let mut latest = None;
    walk(path, 0, &mut latest);
    latest
}

fn compare_conversation_recency(left: &Value, right: &Value) -> Ordering {
    conversation_timestamp(left).cmp(&conversation_timestamp(right))
}

fn conversation_timestamp(conversation: &Value) -> i64 {
    let mut best: Option<i64> = None;
    for key in ["lastMessageAt", "updatedAt", "lastUpdatedAt", "modifiedAt"] {
        if let Some(ts) = parse_timestamp_value(conversation.get(key)) {
            best = Some(best.map_or(ts, |current| current.max(ts)));
        }
    }
    best.or_else(|| parse_timestamp_value(conversation.get("createdAt")))
        .unwrap_or_default()
}

const AUXILIARY_WORKSPACE_KINDS: [&str; 5] = [
    "check-point",
    "file-tree",
    "plan-task",
    "genie-cache",
    "connectors",
];

fn copy_auxiliary_workspace_roots(
    source_account_root: &Path,
    target_account_root: &Path,
    workspace_name: &std::ffi::OsStr,
) -> Result<(), String> {
    for kind in AUXILIARY_WORKSPACE_KINDS {
        let source_kind = source_account_root.join(kind);
        reject_symlink_if_exists(&source_kind)?;
        let source = source_kind.join(workspace_name);
        if source.is_dir() {
            reject_symlink_if_exists(&source)?;
            let target_kind = target_account_root.join(kind);
            reject_symlink_if_exists(&target_kind)?;
            let target = target_kind.join(workspace_name);
            reject_symlink_if_exists(&target)?;
            copy_dir_atomic(&source, &target)?;
        }
    }
    Ok(())
}

/// When reusing an existing target account (`B -> A`), sync workspace-level
/// auxiliary entries (not keyed by individual conversation IDs) so workspace
/// state matches the fresh-target (`B -> C`) path without clobbering newer
/// target conversation subdirectories.
fn sync_auxiliary_workspace_entries(
    source_account_root: &Path,
    target_account_root: &Path,
    workspace_name: &std::ffi::OsStr,
    known_conversation_ids: &HashSet<String>,
    backup_root: &Path,
) -> Result<(), String> {
    for kind in AUXILIARY_WORKSPACE_KINDS {
        let source_kind = source_account_root.join(kind);
        reject_symlink_if_exists(&source_kind)?;
        let source_root = source_kind.join(workspace_name);
        if !source_root.is_dir() {
            continue;
        }
        reject_symlink_if_exists(&source_root)?;
        let target_kind = target_account_root.join(kind);
        reject_symlink_if_exists(&target_kind)?;
        let target_root = target_kind.join(workspace_name);
        reject_symlink_if_exists(&target_root)?;
        if !target_root.exists() {
            copy_dir_atomic(&source_root, &target_root)?;
            continue;
        }
        if !target_root.is_dir() {
            continue;
        }
        let entries = fs::read_dir(&source_root).map_err(|error| {
            format!(
                "读取 CodeBuddy 辅助工作区目录失败: path={}, error={}",
                source_root.display(),
                error
            )
        })?;
        for entry in entries {
            let entry =
                entry.map_err(|error| format!("读取 CodeBuddy 辅助工作区条目失败: {}", error))?;
            let name = entry.file_name();
            if name
                .to_str()
                .is_some_and(|key| known_conversation_ids.contains(key))
            {
                continue;
            }
            let source_entry = entry.path();
            let source_meta = fs::symlink_metadata(&source_entry).map_err(|error| {
                format!("读取 CodeBuddy 辅助工作区属性失败: {}", error)
            })?;
            if source_meta.file_type().is_symlink() {
                continue;
            }
            let target_entry = target_root.join(&name);
            reject_symlink_if_exists(&target_entry)?;
            if source_meta.is_dir() {
                if !target_entry.exists() {
                    copy_dir_atomic(&source_entry, &target_entry)?;
                } else if target_entry.is_dir()
                    && matches!(
                        (
                            latest_path_mtime(&source_entry),
                            latest_path_mtime(&target_entry)
                        ),
                        (Some(src), Some(dst)) if src > dst
                    )
                {
                    let backup = backup_root
                        .join("auxiliary-workspace")
                        .join(kind)
                        .join(&name);
                    if !backup.exists() {
                        copy_dir_recursive(&target_entry, &backup)?;
                    }
                    replace_dir_atomic(&source_entry, &target_entry)?;
                }
            } else if source_meta.is_file() {
                let should_copy = if !target_entry.exists() {
                    true
                } else if target_entry.is_file() {
                    matches!(
                        (
                            latest_path_mtime(&source_entry),
                            latest_path_mtime(&target_entry)
                        ),
                        (Some(src), Some(dst)) if src > dst
                    )
                } else {
                    false
                };
                if should_copy {
                    if target_entry.is_file() {
                        let backup = backup_root
                            .join("auxiliary-workspace")
                            .join(kind)
                            .join(&name);
                        if let Some(parent) = backup.parent() {
                            fs::create_dir_all(parent).map_err(|error| {
                                format!("创建 CodeBuddy 辅助工作区备份目录失败: {}", error)
                            })?;
                        }
                        if !backup.exists() {
                            fs::copy(&target_entry, &backup).map_err(|error| {
                                format!("备份 CodeBuddy 辅助工作区文件失败: {}", error)
                            })?;
                        }
                    }
                    let bytes = fs::read(&source_entry).map_err(|error| {
                        format!("读取 CodeBuddy 辅助工作区文件失败: {}", error)
                    })?;
                    atomic_write::write_bytes_atomic(&target_entry, &bytes)?;
                }
            }
        }
    }
    Ok(())
}

fn copy_auxiliary_conversation(
    source_account_root: &Path,
    target_account_root: &Path,
    workspace_name: &std::ffi::OsStr,
    conversation_id: &str,
    replace: bool,
    backup_root: &Path,
) -> Result<(), String> {
    for kind in AUXILIARY_WORKSPACE_KINDS {
        let source_kind = source_account_root.join(kind);
        reject_symlink_if_exists(&source_kind)?;
        let source_workspace = source_kind.join(workspace_name);
        reject_symlink_if_exists(&source_workspace)?;
        let source = source_workspace.join(conversation_id);
        if !source.is_dir() {
            continue;
        }
        reject_symlink_if_exists(&source)?;
        let target_kind = target_account_root.join(kind);
        reject_symlink_if_exists(&target_kind)?;
        let target_workspace = target_kind.join(workspace_name);
        reject_symlink_if_exists(&target_workspace)?;
        let target = target_workspace.join(conversation_id);
        reject_symlink_if_exists(&target)?;
        if replace && target.exists() {
            let backup = backup_root
                .join("auxiliary")
                .join(kind)
                .join(conversation_id);
            if !backup.exists() {
                copy_dir_recursive(&target, &backup)?;
            }
            replace_dir_atomic(&source, &target)?;
        } else if !target.exists() {
            copy_dir_atomic(&source, &target)?;
        }
    }
    Ok(())
}

fn copy_dir_atomic(source: &Path, target: &Path) -> Result<(), String> {
    match fs::symlink_metadata(target) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(format!(
                "拒绝通过符号链接读写 CodeBuddy 会话: {}",
                target.display()
            ));
        }
        Ok(_) => return Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "读取 CodeBuddy 会话路径属性失败: path={}, error={}",
                target.display(),
                error
            ));
        }
    }
    let parent = target
        .parent()
        .ok_or_else(|| format!("无法定位目标目录: {}", target.display()))?;
    fs::create_dir_all(parent).map_err(|error| {
        format!(
            "创建 CodeBuddy 会话目标目录失败: path={}, error={}",
            parent.display(),
            error
        )
    })?;
    let temp = parent.join(format!(
        ".cockpit-session-tmp-{}-{}",
        std::process::id(),
        operation_id()
    ));
    let result = copy_dir_recursive(source, &temp).and_then(|_| {
        fs::rename(&temp, target).map_err(|error| {
            format!(
                "提交 CodeBuddy 会话目录失败: from={}, to={}, error={}",
                temp.display(),
                target.display(),
                error
            )
        })
    });
    if result.is_err() {
        let _ = fs::remove_dir_all(&temp);
    }
    result
}

fn replace_dir_atomic(source: &Path, target: &Path) -> Result<(), String> {
    let parent = target
        .parent()
        .ok_or_else(|| format!("无法定位目标目录: {}", target.display()))?;
    fs::create_dir_all(parent).map_err(|error| format!("创建目标目录失败: {}", error))?;
    let temp = parent.join(format!(
        ".cockpit-session-replace-{}-{}",
        std::process::id(),
        operation_id()
    ));
    if let Err(error) = copy_dir_recursive(source, &temp) {
        let _ = fs::remove_dir_all(&temp);
        return Err(error);
    }
    let old = parent.join(format!(
        ".cockpit-session-old-{}-{}",
        std::process::id(),
        operation_id()
    ));
    if target.exists() {
        if let Err(error) = fs::rename(target, &old) {
            let _ = fs::remove_dir_all(&temp);
            return Err(format!(
                "暂存旧 CodeBuddy 会话目录失败: from={}, to={}, error={}",
                target.display(),
                old.display(),
                error
            ));
        }
    }
    if let Err(error) = fs::rename(&temp, target) {
        let _ = fs::remove_dir_all(&temp);
        if old.exists() {
            let _ = fs::rename(&old, target);
        }
        return Err(format!(
            "替换 CodeBuddy 会话目录失败: path={}, error={}",
            target.display(),
            error
        ));
    }
    if old.exists() {
        if let Err(error) = fs::remove_dir_all(&old) {
            logger::log_warn(&format!(
                "[CodeBuddy Session Transfer] 清理旧会话临时目录失败: path={}, error={}",
                old.display(),
                error
            ));
        }
    }
    Ok(())
}

fn copy_dir_recursive(source: &Path, target: &Path) -> Result<(), String> {
    let source_metadata = fs::symlink_metadata(source).map_err(|error| {
        format!(
            "读取 CodeBuddy 会话文件属性失败: path={}, error={}",
            source.display(),
            error
        )
    })?;
    if source_metadata.file_type().is_symlink() {
        return Err(format!("拒绝复制符号链接: {}", source.display()));
    }
    if source_metadata.is_file() {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("创建会话文件目录失败: {}", error))?;
        }
        fs::copy(source, target).map_err(|error| {
            format!(
                "复制 CodeBuddy 会话文件失败: from={}, to={}, error={}",
                source.display(),
                target.display(),
                error
            )
        })?;
        return Ok(());
    }
    if !source_metadata.is_dir() {
        return Err(format!(
            "不支持的 CodeBuddy 会话文件类型: {}",
            source.display()
        ));
    }
    fs::create_dir_all(target)
        .map_err(|error| format!("创建 CodeBuddy 会话目录失败: {}", error))?;
    for entry in
        fs::read_dir(source).map_err(|error| format!("读取 CodeBuddy 会话目录失败: {}", error))?
    {
        let entry = entry.map_err(|error| format!("读取 CodeBuddy 会话条目失败: {}", error))?;
        copy_dir_recursive(&entry.path(), &target.join(entry.file_name()))?;
    }
    Ok(())
}

fn sqlite_sidecar_path(db_path: &Path, suffix: &str) -> PathBuf {
    if suffix.is_empty() {
        db_path.to_path_buf()
    } else {
        let mut path = db_path.as_os_str().to_os_string();
        path.push(suffix);
        PathBuf::from(path)
    }
}

fn backup_sqlite_database(db_path: &Path, backup_root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut copied = Vec::new();
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let source = sqlite_sidecar_path(db_path, suffix);
        reject_symlink_if_exists(&source)?;
        if !source.is_file() {
            continue;
        }
        let file_name = source
            .file_name()
            .ok_or_else(|| format!("无法解析 CodeBuddy 数据库文件名: {}", source.display()))?;
        let destination = backup_root.join(file_name);
        fs::copy(&source, &destination).map_err(|error| {
            format!(
                "备份 CodeBuddy 会话数据库失败: path={}, error={}",
                source.display(),
                error
            )
        })?;
        copied.push(destination);
    }
    Ok(copied)
}

fn cleanup_sqlite_backup(copied: &[PathBuf], backup_root: &Path, backup_existed: bool) {
    for path in copied {
        let _ = fs::remove_file(path);
    }
    if !backup_existed {
        let _ = fs::remove_dir(backup_root);
    }
}

#[cfg(test)]
fn remap_session_database_user_id(
    db_path: &Path,
    source_uid: &str,
    target_uid: &str,
    backup_root: &Path,
) -> Result<usize, String> {
    remap_session_database_rows(db_path, source_uid, target_uid, backup_root, None)
}

pub(crate) fn remap_session_database_rows(
    db_path: &Path,
    source_uid: &str,
    target_uid: &str,
    backup_root: &Path,
    selected: Option<&HashSet<String>>,
) -> Result<usize, String> {
    if selected.is_some_and(HashSet::is_empty) || !db_path.is_file() {
        return Ok(0);
    }
    reject_symlink_if_exists(db_path)?;
    let backup_existed = backup_root.exists();
    fs::create_dir_all(backup_root).map_err(|error| {
        format!(
            "创建 CodeBuddy 会话数据库备份目录失败: path={}, error={}",
            backup_root.display(),
            error
        )
    })?;
    let copied_backup = match backup_sqlite_database(db_path, backup_root) {
        Ok(copied) => copied,
        Err(error) => {
            if !backup_existed {
                let _ = fs::remove_dir(backup_root);
            }
            return Err(error);
        }
    };

    let mut connection = Connection::open(db_path).map_err(|error| {
        format!(
            "打开 CodeBuddy 会话数据库失败: path={}, error={}",
            db_path.display(),
            error
        )
    })?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|error| format!("设置 CodeBuddy 会话数据库超时失败: {}", error))?;

    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| format!("开启 CodeBuddy 会话数据库事务失败: {}", error))?;
    let mut updates = Vec::new();
    {
        let mut statement = transaction
            .prepare("SELECT key, value FROM ItemTable WHERE key LIKE 'session:%'")
            .map_err(|error| format!("读取 CodeBuddy 会话数据库失败: {}", error))?;
        let rows = statement
            .query_map([], |row| {
                let raw_value = match row.get_ref(1)? {
                    ValueRef::Text(bytes) | ValueRef::Blob(bytes) => {
                        std::str::from_utf8(bytes).ok().map(str::to_owned)
                    }
                    _ => None,
                };
                Ok((row.get::<_, String>(0)?, raw_value))
            })
            .map_err(|error| format!("查询 CodeBuddy 会话数据库失败: {}", error))?;
        for row in rows {
            let (key, Some(raw_value)) =
                row.map_err(|error| format!("读取 CodeBuddy 会话记录失败: {}", error))?
            else {
                continue;
            };
            let Ok(mut value) = serde_json::from_str::<Value>(&raw_value) else {
                continue;
            };
            let Some(object) = value.as_object_mut() else {
                continue;
            };
            if object.get("userId").and_then(Value::as_str) != Some(source_uid) {
                continue;
            }
            if selected.is_some_and(|ids| {
                !object
                    .get("conversationId")
                    .and_then(Value::as_str)
                    .is_some_and(|id| ids.contains(id))
            }) {
                continue;
            }
            object.insert("userId".to_string(), Value::String(target_uid.to_string()));
            let serialized = serde_json::to_string(&value)
                .map_err(|error| format!("序列化 CodeBuddy 会话记录失败: {}", error))?;
            updates.push((key, serialized));
        }
    }
    if updates.is_empty() {
        drop(transaction);
        drop(connection);
        cleanup_sqlite_backup(&copied_backup, backup_root, backup_existed);
        return Ok(0);
    }

    for (key, value) in &updates {
        transaction
            .execute(
                "UPDATE ItemTable SET value = ?1 WHERE key = ?2",
                rusqlite::params![value, key],
            )
            .map_err(|error| format!("更新 CodeBuddy 会话 userId 失败: {}", error))?;
    }
    transaction
        .commit()
        .map_err(|error| format!("提交 CodeBuddy 会话数据库事务失败: {}", error))?;
    Ok(updates.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            let id = TEST_COUNTER.fetch_add(1, AtomicOrdering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "cockpit-codebuddy-session-transfer-{}-{}-{}",
                std::process::id(),
                operation_id(),
                id
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn conversation(id: &str, timestamp: &str) -> Value {
        serde_json::json!({
            "id": id,
            "type": "chat",
            "name": id,
            "createdAt": timestamp,
            "lastMessageAt": timestamp,
            "unknownField": "preserved"
        })
    }

    fn write_workspace(root: &Path, items: Vec<Value>, current: &str) {
        fs::create_dir_all(root).unwrap();
        fs::write(
            root.join("index.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "conversations": items,
                "current": current,
                "futureField": true
            }))
            .unwrap(),
        )
        .unwrap();
    }

    fn write_conversation(root: &Path, id: &str, marker: &str) {
        let directory = root.join(id).join("messages");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("message.json"), marker).unwrap();
        fs::write(
            root.join(id).join("index.json"),
            br#"{"messages":[],"requests":[]}"#,
        )
        .unwrap();
    }

    #[test]
    fn extracts_uid_from_account_or_legacy_access_token() {
        assert_eq!(
            extract_codebuddy_uid(r#"{"account":{"uid":"uid-a"}}"#).as_deref(),
            Some("uid-a")
        );
        assert_eq!(
            extract_codebuddy_uid(r#"{"accessToken":"uid-b+token"}"#).as_deref(),
            Some("uid-b")
        );
    }

    #[test]
    fn rejects_unsafe_uids() {
        for uid in ["", "../a", "a/b", "a\\b", "a..b", " a"] {
            assert!(validate_uid(uid).is_err(), "uid should be rejected: {uid}");
        }
        assert!(validate_uid("384c6dd0-c1bc-4ae2-a0d0-f70350c62f7b").is_ok());
    }

    #[test]
    fn merges_unique_conversations_and_uses_source_current_idempotently() {
        let temp = TestDir::new();
        let source = temp.0.join("source");
        let target = temp.0.join("target");
        let backup = temp.0.join("backup");
        write_workspace(
            &source,
            vec![conversation("source-only", "2026-01-02T00:00:00Z")],
            "source-only",
        );
        write_conversation(&source, "source-only", "source");
        write_workspace(
            &target,
            vec![conversation("target-only", "2026-01-01T00:00:00Z")],
            "target-only",
        );
        write_conversation(&target, "target-only", "target");

        let first = merge_workspace_history(
            &source,
            &target,
            &temp.0.join("source-account"),
            &temp.0.join("target-account"),
            std::ffi::OsStr::new("workspace"),
            &backup,
            None,
        )
        .unwrap();
        assert_eq!(first.added_conversations, 1);
        let merged = read_workspace_index(&target.join("index.json"), false).unwrap().unwrap();
        assert_eq!(conversations(&merged).len(), 2);
        assert_eq!(
            merged.get("current").and_then(Value::as_str),
            Some("source-only")
        );
        assert_eq!(merged.get("futureField"), Some(&Value::Bool(true)));

        let second = merge_workspace_history(
            &source,
            &target,
            &temp.0.join("source-account"),
            &temp.0.join("target-account"),
            std::ffi::OsStr::new("workspace"),
            &backup,
            None,
        )
        .unwrap();
        assert_eq!(second, CodebuddySessionTransferReport::default());
        assert_eq!(
            conversations(&read_workspace_index(&target.join("index.json"), false).unwrap().unwrap()).len(),
            2
        );
    }

    #[test]
    fn newer_conversation_replaces_older_and_older_source_does_not_replace() {
        let temp = TestDir::new();
        let source = temp.0.join("source");
        let target = temp.0.join("target");
        let backup = temp.0.join("backup");
        write_workspace(
            &source,
            vec![conversation("same", "2026-01-03T00:00:00Z")],
            "same",
        );
        write_conversation(&source, "same", "newer");
        write_workspace(
            &target,
            vec![conversation("same", "2026-01-01T00:00:00Z")],
            "same",
        );
        write_conversation(&target, "same", "older");

        let replaced = merge_workspace_history(
            &source,
            &target,
            &temp.0.join("source-account"),
            &temp.0.join("target-account"),
            std::ffi::OsStr::new("workspace"),
            &backup,
            None,
        )
        .unwrap();
        assert_eq!(replaced.replaced_conversations, 1);
        assert_eq!(
            fs::read_to_string(target.join("same/messages/message.json")).unwrap(),
            "newer"
        );
        assert_eq!(
            fs::read_to_string(backup.join("conversations/same/messages/message.json")).unwrap(),
            "older"
        );

        let older_source = temp.0.join("older-source");
        write_workspace(
            &older_source,
            vec![conversation("same", "2025-12-31T00:00:00Z")],
            "same",
        );
        write_conversation(&older_source, "same", "oldest");
        let unchanged = merge_workspace_history(
            &older_source,
            &target,
            &temp.0.join("source-account"),
            &temp.0.join("target-account"),
            std::ffi::OsStr::new("workspace"),
            &temp.0.join("backup-2"),
            None,
        )
        .unwrap();
        assert_eq!(unchanged.replaced_conversations, 0);
        assert_eq!(
            fs::read_to_string(target.join("same/messages/message.json")).unwrap(),
            "newer"
        );
    }

    #[test]
    fn recent_index_drives_codebuddy_session_progress_and_preserves_newer_target() {
        let temp = TestDir::new();
        let source = temp.0.join("source");
        let target = temp.0.join("target");
        let backup = temp.0.join("backup");
        let before = "2026-01-01T00:00:00Z";
        let old = "2026-01-02T00:00:00Z";
        let new = "2026-01-03T00:00:00Z";
        let latest = "2026-01-04T00:00:00Z";
        write_workspace(
            &source,
            vec![conversation("source-newer", before), conversation("target-newer", before)],
            "source-newer",
        );
        write_workspace(
            &target,
            vec![conversation("source-newer", old), conversation("target-newer", before)],
            "source-newer",
        );
        write_conversation(&source, "source-newer", "progress-40");
        write_conversation(&target, "source-newer", "progress-30");
        write_conversation(&source, "target-newer", "older-source");
        write_conversation(&target, "target-newer", "newer-target");
        let source_recent = serde_json::json!({"source-newer":new, "target-newer":new});
        let target_recent = serde_json::json!({"source-newer":old, "target-newer":latest});
        fs::write(source.join("recent.json"), source_recent.to_string()).unwrap();
        fs::write(target.join("recent.json"), target_recent.to_string()).unwrap();

        let merge = || merge_workspace_history(
            &source,
            &target,
            &temp.0.join("source-account"),
            &temp.0.join("target-account"),
            std::ffi::OsStr::new("workspace"),
            &backup,
            None,
        ).unwrap();
        assert_eq!(merge().replaced_conversations, 1);
        assert_eq!(fs::read_to_string(target.join("source-newer/messages/message.json")).unwrap(), "progress-40");
        assert_eq!(fs::read_to_string(target.join("target-newer/messages/message.json")).unwrap(), "newer-target");
        let saved = read_workspace_recent(&target.join("recent.json")).unwrap().unwrap();
        assert_eq!(saved["source-newer"], new);
        assert_eq!(saved["target-newer"], latest);
        assert_eq!(
            Value::Object(read_workspace_recent(&backup.join("recent.json")).unwrap().unwrap()),
            target_recent
        );
        assert_eq!(merge(), CodebuddySessionTransferReport::default());
        assert_eq!(fs::read_to_string(source.join("recent.json")).unwrap(), source_recent.to_string());
    }

    #[test]
    fn malformed_recent_cache_can_be_rebuilt_with_original_bytes_preserved() {
        let temp = TestDir::new();
        let source = temp.0.join("source");
        let target = temp.0.join("target");
        let backup = temp.0.join("backup");
        let old = "2026-01-01T00:00:00Z";
        let new = "2026-01-02T00:00:00Z";
        write_workspace(&source, vec![conversation("same", old)], "same");
        write_workspace(&target, vec![conversation("same", old)], "same");
        write_conversation(&source, "same", "newer");
        write_conversation(&target, "same", "older");
        fs::write(source.join("recent.json"), serde_json::json!({"same":new}).to_string()).unwrap();
        let truncated = br#"{"same":"unfinished"#;
        fs::write(target.join("recent.json"), truncated).unwrap();

        let report = merge_workspace_history(
            &source, &target, &temp.0, &temp.0, std::ffi::OsStr::new("workspace"), &backup, None,
        ).unwrap();
        assert_eq!(report.replaced_conversations, 1);
        assert_eq!(fs::read(backup.join("recent.json")).unwrap(), truncated);
        assert_eq!(read_workspace_recent(&target.join("recent.json")).unwrap().unwrap()["same"], new);
        assert_eq!(fs::read_to_string(target.join("same/messages/message.json")).unwrap(), "newer");
    }

    #[test]
    fn zero_byte_workspace_indexes_preserve_unshared_sessions_and_transfer_healthy_ones() {
        let temp = TestDir::new();
        let extension = temp.0.join("CodeBuddyExtension/Data");
        let source = extension.join("source/CodeBuddyIDE/source/history");
        let target = extension.join("target/CodeBuddyIDE/target/history");
        let backup = temp.0.join("backup");
        let stamp = "2026-09-28T00:00:00Z";
        write_conversation(&source.join("source-blank"), "original", "original-body");
        fs::write(source.join("source-blank/index.json"), []).unwrap();
        for (workspace, id) in [
            ("target-with-history", "blocked"),
            ("target-empty", "recovered"),
            ("healthy", "healthy"),
        ] {
            let workspace = source.join(workspace);
            write_workspace(&workspace, vec![conversation(id, stamp)], id);
            write_conversation(&workspace, id, id);
        }
        write_conversation(&target.join("target-with-history"), "existing", "target-body");
        fs::write(target.join("target-with-history/index.json"), []).unwrap();
        fs::create_dir_all(target.join("target-empty")).unwrap();
        fs::write(target.join("target-empty/index.json"), []).unwrap();

        let db = temp.0.join("codebuddy-sessions.vscdb");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch("CREATE TABLE ItemTable (key TEXT PRIMARY KEY, value BLOB);").unwrap();
        for id in ["original", "blocked", "recovered", "healthy", "existing"] {
            let uid = if id == "existing" { "target" } else { "source" };
            let value = serde_json::json!({"conversationId": id, "userId": uid});
            conn.execute(
                "INSERT INTO ItemTable (key, value) VALUES (?1, ?2)",
                rusqlite::params![format!("session:{id}"), value.to_string()],
            ).unwrap();
        }
        drop(conn);

        let report = transfer_codebuddy_history(&extension, &temp.0, "source", "target", &backup).unwrap();
        assert_eq!(report.scanned_workspaces, 4);
        assert_eq!(report.skipped_empty_index_workspaces, 2);
        assert_eq!(report.added_conversations, 2);
        assert_eq!(report.updated_session_rows, 2);
        assert_eq!(fs::read(source.join("source-blank/index.json")).unwrap(), b"");
        assert_eq!(fs::read(target.join("target-with-history/index.json")).unwrap(), b"");
        assert_eq!(fs::read(source.join("source-blank/original/messages/message.json")).unwrap(), b"original-body");
        assert_eq!(fs::read(target.join("target-with-history/existing/messages/message.json")).unwrap(), b"target-body");
        assert!(!target.join("target-with-history/blocked").exists());
        assert_eq!(fs::read(backup.join("history/CodeBuddyIDE/target-empty/index.json")).unwrap(), b"");
        let repaired = read_workspace_index(&target.join("target-empty/index.json"), false).unwrap().unwrap();
        assert_eq!(repaired["current"], "recovered");
        assert_eq!(fs::read(target.join("target-empty/recovered/messages/message.json")).unwrap(), b"recovered");
        assert_eq!(fs::read(target.join("healthy/healthy/messages/message.json")).unwrap(), b"healthy");
        let conn = Connection::open(&db).unwrap();
        for (id, owner) in [
            ("original", "source"), ("blocked", "source"), ("recovered", "target"),
            ("healthy", "target"), ("existing", "target"),
        ] {
            let value: String = conn.query_row("SELECT value FROM ItemTable WHERE key=?1", [format!("session:{id}")], |row| row.get(0)).unwrap();
            assert_eq!(serde_json::from_str::<Value>(&value).unwrap()["userId"], owner);
        }
        drop(conn);
        let retry = transfer_codebuddy_history(&extension, &temp.0, "source", "target", &temp.0.join("retry-backup")).unwrap();
        assert_eq!(retry.skipped_empty_index_workspaces, 2);
        assert_eq!(retry.added_conversations, 0);
        assert_eq!(retry.updated_session_rows, 0);
    }

    #[test]
    fn nonempty_invalid_workspace_index_still_returns_the_parse_error() {
        let temp = TestDir::new();
        let extension = temp.0.join("CodeBuddyExtension/Data");
        let workspace = extension.join("source/CodeBuddyIDE/source/history/workspace");
        fs::create_dir_all(&workspace).unwrap();
        fs::write(workspace.join("index.json"), b"{").unwrap();
        let error = transfer_codebuddy_history(
            &extension, &temp.0, "source", "target", &temp.0.join("backup"),
        ).unwrap_err();
        assert!(error.contains("解析 CodeBuddy 工作区索引失败"));
        assert!(!extension.join("target").exists());
    }

    #[test]
    fn remaps_only_matching_session_user_ids() {
        let temp = TestDir::new();
        let db_path = temp.0.join("codebuddy-sessions.vscdb");
        let connection = Connection::open(&db_path).unwrap();
        connection
            .execute(
                "CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB)",
                [],
            )
            .unwrap();
        for (key, value) in [
            (
                "session:a",
                r#"{"conversationId":"a","userId":"source","revision":7}"#,
            ),
            ("session:b", r#"{"conversationId":"b","userId":"target"}"#),
            ("session:c", r#"{"conversationId":"c","userId":""}"#),
            ("session:bad", "not-json"),
        ] {
            connection
                .execute(
                    "INSERT INTO ItemTable (key, value) VALUES (?1, ?2)",
                    rusqlite::params![key, value],
                )
                .unwrap();
        }
        drop(connection);

        let updated =
            remap_session_database_user_id(&db_path, "source", "target", &temp.0.join("backup"))
                .unwrap();
        assert_eq!(updated, 1);
        let connection = Connection::open(&db_path).unwrap();
        let value: String = connection
            .query_row(
                "SELECT value FROM ItemTable WHERE key = 'session:a'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let parsed: Value = serde_json::from_str(&value).unwrap();
        assert_eq!(parsed.get("userId").and_then(Value::as_str), Some("target"));
        assert_eq!(parsed.get("revision").and_then(Value::as_i64), Some(7));
        let empty_user_id: String = connection
            .query_row(
                "SELECT value FROM ItemTable WHERE key = 'session:c'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&empty_user_id)
                .unwrap()
                .get("userId")
                .and_then(Value::as_str),
            Some("")
        );
        assert!(temp.0.join("backup/codebuddy-sessions.vscdb").is_file());
    }

    #[test]
    fn reusing_account_a_after_b_updates_equal_timestamp_numeric_recent_and_aux_workspace_files() {
        let temp = TestDir::new();
        let account_a = temp.0.join("account-a");
        let account_b = temp.0.join("account-b");
        let ws_a = account_a.join("history/workspace");
        let ws_b = account_b.join("history/workspace");
        let day28 = "2026-09-28T00:00:00Z";

        // Day 28 on account A: existing conversation + workspace-level auxiliary state.
        write_workspace(
            &ws_a,
            vec![
                conversation("shared-same-ts", day28),
                conversation("numeric-recent", day28),
            ],
            "shared-same-ts",
        );
        write_conversation(&ws_a, "shared-same-ts", "day-28-body");
        write_conversation(&ws_a, "numeric-recent", "day-28-numeric");
        fs::write(
            ws_a.join("recent.json"),
            serde_json::json!({ "numeric-recent": 1790553600000i64 }).to_string(),
        )
        .unwrap();
        fs::create_dir_all(account_a.join("file-tree/workspace")).unwrap();
        fs::write(
            account_a.join("file-tree/workspace/tree-state.json"),
            r#"{"workspace":"day-28"}"#,
        )
        .unwrap();

        // Ensure Day-29 files written by B have strictly newer filesystem mtime.
        std::thread::sleep(Duration::from_millis(30));

        // Day 29 on account B:
        // - `shared-same-ts` has unchanged index.json lastMessageAt, but newer body on disk.
        // - `numeric-recent` has numeric ms timestamp in recent.json (newer than Day 28).
        // - workspace-level auxiliary file updated on Day 29.
        write_workspace(
            &ws_b,
            vec![
                conversation("shared-same-ts", day28),
                conversation("numeric-recent", day28),
            ],
            "numeric-recent",
        );
        write_conversation(&ws_b, "shared-same-ts", "day-29-body");
        write_conversation(&ws_b, "numeric-recent", "day-29-numeric");
        fs::write(
            ws_b.join("recent.json"),
            serde_json::json!({ "numeric-recent": 1790640000000i64 }).to_string(),
        )
        .unwrap();
        fs::create_dir_all(account_b.join("file-tree/workspace")).unwrap();
        fs::write(
            account_b.join("file-tree/workspace/tree-state.json"),
            r#"{"workspace":"day-29"}"#,
        )
        .unwrap();

        // Day 30 switch B -> A (reusing account A).
        let backup = temp.0.join("backup");
        let report = merge_workspace_history(
            &ws_b,
            &ws_a,
            &account_b,
            &account_a,
            std::ffi::OsStr::new("workspace"),
            &backup,
            None,
        )
        .unwrap();
        assert_eq!(report.replaced_conversations, 2);
        assert_eq!(
            fs::read_to_string(ws_a.join("shared-same-ts/messages/message.json")).unwrap(),
            "day-29-body"
        );
        assert_eq!(
            fs::read_to_string(ws_a.join("numeric-recent/messages/message.json")).unwrap(),
            "day-29-numeric"
        );
        assert_eq!(
            fs::read_to_string(account_a.join("file-tree/workspace/tree-state.json")).unwrap(),
            r#"{"workspace":"day-29"}"#
        );
        assert_eq!(
            fs::read_to_string(backup.join("auxiliary-workspace/file-tree/tree-state.json"))
                .unwrap(),
            r#"{"workspace":"day-28"}"#
        );
        let merged = read_workspace_index(&ws_a.join("index.json"), true)
            .unwrap()
            .unwrap();
        assert_eq!(merged["current"], "numeric-recent");

        // Immediate repeat merge must remain idempotent.
        let retry = merge_workspace_history(
            &ws_b,
            &ws_a,
            &account_b,
            &account_a,
            std::ffi::OsStr::new("workspace"),
            &temp.0.join("backup-retry"),
            None,
        )
        .unwrap();
        assert_eq!(retry, CodebuddySessionTransferReport::default());
    }

    #[test]
    fn validate_conversation_id_rejects_unsafe_segments() {
        for bad in ["", " ", " a", ".", "..", "a/b", "a\\b", "a..b", "a\0b"] {
            assert!(
                validate_conversation_id(bad).is_err(),
                "conversation id should be rejected: {bad:?}"
            );
        }
        #[cfg(target_os = "windows")]
        assert!(validate_conversation_id("C:foo").is_err());
        assert!(validate_conversation_id("conv-123_abc").is_ok());
    }

    #[test]
    fn remaps_utf8_blob_session_rows_and_handles_missing_target_index() {
        let temp = TestDir::new();
        let db_path = temp.0.join("codebuddy-sessions.vscdb");
        let connection = Connection::open(&db_path).unwrap();
        connection
            .execute(
                "CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB)",
                [],
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO ItemTable (key, value) VALUES (?1, ?2)",
                rusqlite::params![
                    "session:blob",
                    br#"{"conversationId":"blob-1","userId":"source"}"#.as_slice()
                ],
            )
            .unwrap();
        drop(connection);

        let updated =
            remap_session_database_user_id(&db_path, "source", "target", &temp.0.join("backup"))
                .unwrap();
        assert_eq!(updated, 1);

        let ws_src = temp.0.join("src-ws");
        let ws_dst = temp.0.join("dst-ws");
        fs::create_dir_all(&ws_dst).unwrap();
        write_workspace(&ws_src, vec![conversation("c1", "2026-09-28T00:00:00Z")], "c1");
        write_conversation(&ws_src, "c1", "hello");
        let report = merge_workspace_history(
            &ws_src,
            &ws_dst,
            &temp.0.join("acc-src"),
            &temp.0.join("acc-dst"),
            std::ffi::OsStr::new("ws"),
            &temp.0.join("ws-backup"),
            None,
        )
        .unwrap();
        assert_eq!(report.added_conversations, 1);
        assert!(ws_dst.join("index.json").is_file());
    }
}
