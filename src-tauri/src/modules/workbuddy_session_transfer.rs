//! WorkBuddy 本地会话跨账号合并。
//!
//! WorkBuddy 5.x 将会话正文按 UID 存在 `WorkBuddyExtension/Data`，并在每个
//! 实例的 `workbuddy.db` 中按 `user_id` 过滤会话。旧版使用
//! `CodeBuddyExtension/Data` 与 `codebuddy-sessions.vscdb`，因此切号时需要按
//! 当前真实落盘结构同步正文并重映射索引。

use rusqlite::{Connection, TransactionBehavior};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::models::workbuddy::WorkbuddyAccount;
use crate::modules::{codebuddy_session_transfer, logger, workbuddy_account, workbuddy_instance};

static TRANSFER_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkbuddySessionTransferReport {
    pub added_conversations: usize,
    pub replaced_conversations: usize,
    pub updated_session_rows: usize,
    pub scanned_workspaces: usize,
    pub added_pins: usize,
    pub synced_storage_files: usize,
}

#[derive(Clone, Copy)]
pub(crate) struct WorkbuddyAccountScope<'a> {
    pub(crate) uid: &'a str,
    pub(crate) enterprise_id: Option<&'a str>,
}

const SQLITE_BACKUP_SUFFIXES: [&str; 4] = ["", "-wal", "-shm", "-journal"];

pub(crate) struct WorkbuddyDatabaseBackup {
    db_path: PathBuf,
    backup_root: PathBuf,
    files: Vec<OsString>,
}

impl WorkbuddyDatabaseBackup {
    pub(crate) fn restore(&self) -> Result<(), String> {
        let transfer_lock = TRANSFER_LOCK.get_or_init(|| Mutex::new(()));
        let _guard = transfer_lock
            .lock()
            .map_err(|_| "WorkBuddy 会话锁已损坏，无法回滚数据库".to_string())?;
        for suffix in SQLITE_BACKUP_SUFFIXES {
            let target = sqlite_sidecar_path(&self.db_path, suffix);
            reject_symlink_if_exists(&target)?;
            let Some(file_name) = target.file_name() else {
                continue;
            };
            if self.files.iter().any(|saved| saved.as_os_str() == file_name) {
                let source = self.backup_root.join(file_name);
                let bytes = fs::read(&source).map_err(|error| {
                    format!(
                        "读取 WorkBuddy 数据库备份失败: path={}, error={error}",
                        source.display()
                    )
                })?;
                crate::modules::atomic_write::write_bytes_atomic(&target, &bytes)?;
            } else if target.exists() {
                fs::remove_file(&target).map_err(|error| {
                    format!(
                        "清理 WorkBuddy 数据库附属文件失败: path={}, error={error}",
                        target.display()
                    )
                })?;
            }
        }
        Ok(())
    }
}

fn normalized_enterprise_id(enterprise_id: Option<&str>) -> Option<&str> {
    enterprise_id.map(str::trim).filter(|id| !id.is_empty())
}

fn same_account_scope(left: WorkbuddyAccountScope<'_>, right: WorkbuddyAccountScope<'_>) -> bool {
    left.uid == right.uid
        && normalized_enterprise_id(left.enterprise_id)
            == normalized_enterprise_id(right.enterprise_id)
}

const LOCAL_CONVERSATION_POINTER_KEYS: &[&str] = &[
    "currentConversationId",
    "activeConversationId",
    "selectedConversationId",
    "lastConversationId",
    "currentId",
];

const LOCAL_WORKSPACE_STORAGE_FILES: &[&str] = &[
    "workspaces.json",
    "workspace.json",
    "workspace-state.json",
    "workspaceState.json",
    "recent-workspaces.json",
    "recentWorkspaces.json",
    "folders.json",
    "projects.json",
    "sidebar.json",
    "layout.json",
];

const FORBIDDEN_SECRET_KEY_TOKENS: &[&str] = &[
    "accesstoken",
    "refreshtoken",
    "idtoken",
    "apikey",
    "authorization",
    "cookie",
    "password",
    "secret",
];

/// 在写入目标账号认证前合并来源账号的本地会话。
///
/// `runtime_dir` 可以是 WorkBuddy config root，也可以是其 Electron `app` 目录。
pub fn prepare_account_switch(
    runtime_dir: &Path,
    target: &WorkbuddyAccount,
) -> Result<WorkbuddySessionTransferReport, String> {
    let mut report = WorkbuddySessionTransferReport::default();
    if crate::modules::config::get_user_config().workbuddy_share_sessions_on_switch {
        let target_uid = target
            .uid
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or("目标 WorkBuddy 账号缺少 UID，无法共享本地会话")?;
        let target_scope = WorkbuddyAccountScope {
            uid: target_uid,
            enterprise_id: target.enterprise_id.as_deref(),
        };

        let explicit_source = match workbuddy_account::import_payload_from_local_prepared()? {
            Some(current) => {
                let source_uid = current
                    .uid
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or("当前 WorkBuddy 账号缺少 UID，无法共享本地会话")?;
                let source_scope = WorkbuddyAccountScope {
                    uid: source_uid,
                    enterprise_id: current.enterprise_id.as_deref(),
                };
                if !same_account_scope(source_scope, target_scope) {
                    Some((source_uid.to_owned(), current.enterprise_id))
                } else {
                    None
                }
            }
            None => None,
        };

        if let Some((source_uid, source_enterprise_id)) = explicit_source {
            report = transfer_local_sessions(
                runtime_dir,
                WorkbuddyAccountScope {
                    uid: &source_uid,
                    enterprise_id: source_enterprise_id.as_deref(),
                },
                target_scope,
                false,
            )?;
        } else {
            // Even when the shared auth file is absent, logged out, or already matches
            // target_uid (e.g. retry after APP_PATH_NOT_FOUND fallback or multi-instance),
            // check if this runtime_dir's workbuddy.db still has active local sessions
            // owned by another account and transfer/remap them to target_uid.
            let runtime_dir_string = runtime_dir.to_string_lossy().to_string();
            let (config_dir, _) =
                workbuddy_instance::resolve_workbuddy_runtime_dirs(&runtime_dir_string)?;
            if let Some(inferred_uid) =
                infer_recent_local_source_uid(&config_dir.join("workbuddy.db"), target_uid)?
            {
                if validate_uid(&inferred_uid).is_ok() {
                    report = transfer_local_sessions(
                        runtime_dir,
                        WorkbuddyAccountScope {
                            uid: &inferred_uid,
                            enterprise_id: None,
                        },
                        target_scope,
                        true,
                    )?;
                } else {
                    report = remap_database_only(runtime_dir, &config_dir, target_uid)?;
                }
            } else {
                report = remap_database_only(runtime_dir, &config_dir, target_uid)?;
            }
        }
    }

    workbuddy_account::write_account_to_default_client(target)?;
    Ok(report)
}

/// Transfer local sessions and workspace storage directly for a WorkBuddy config root
/// (used by WorkBuddy AI international edition as well as tests).
pub(crate) fn transfer_sessions_for_config_dir(
    config_dir: &Path,
    source: Option<WorkbuddyAccountScope<'_>>,
    target: WorkbuddyAccountScope<'_>,
) -> Result<(WorkbuddySessionTransferReport, Option<WorkbuddyDatabaseBackup>), String> {
    if !config_dir.is_dir() {
        return Ok((WorkbuddySessionTransferReport::default(), None));
    }
    validate_uid(target.uid)?;
    if let Some(scope) = source {
        validate_uid(scope.uid)?;
    }

    let transfer_lock = TRANSFER_LOCK.get_or_init(|| Mutex::new(()));
    let _guard = transfer_lock
        .try_lock()
        .map_err(|_| "WorkBuddy 本地会话合并正在进行，请稍后重试".to_string())?;

    let resolved_source = match source {
        Some(scope) if !same_account_scope(scope, target) => Some((
            scope.uid.to_owned(),
            normalized_enterprise_id(scope.enterprise_id).map(str::to_owned),
            false,
        )),
        _ => infer_recent_local_source_uid(&config_dir.join("workbuddy.db"), target.uid)?
            .filter(|uid| validate_uid(uid).is_ok())
            .map(|uid| (uid, None, true)),
    };

    let backup_root = crate::modules::backup_storage::behavior_backup_dir(
        "workbuddy",
        &crate::modules::backup_storage::scope_for_path(config_dir),
        &operation_id(),
    )?;

    let mut report = WorkbuddySessionTransferReport::default();
    let should_remap_db = resolved_source
        .as_ref()
        .map_or(true, |(source_uid, _, _)| source_uid != target.uid);
    let mut db_backup = None;
    if should_remap_db {
        let (updated, backup) = remap_workbuddy_database_user_id_with_backup(
            &config_dir.join("workbuddy.db"),
            target.uid,
            &backup_root.join("database"),
        )?;
        report.updated_session_rows += updated;
        db_backup = backup;
    }

    if let Some((source_uid, source_enterprise_id, allow_infer_source_enterprise)) = resolved_source
    {
        let source_scope = WorkbuddyAccountScope {
            uid: &source_uid,
            enterprise_id: source_enterprise_id.as_deref(),
        };
        match transfer_local_pins(
            config_dir,
            source_scope,
            target,
            &backup_root.join("pins"),
            allow_infer_source_enterprise,
        ) {
            Ok(added) => report.added_pins = added,
            Err(error) => logger::log_warn(&format!(
                "[WorkBuddy Session Transfer] 置顶任务同步失败: {error}"
            )),
        }
        match transfer_local_workspace_storage(
            config_dir,
            source_scope,
            target,
            &backup_root.join("storage"),
            allow_infer_source_enterprise,
        ) {
            Ok(synced) => report.synced_storage_files = synced,
            Err(error) => logger::log_warn(&format!(
                "[WorkBuddy Session Transfer] 工作空间状态同步失败: {error}"
            )),
        }
    }

    let _ = crate::modules::backup_storage::prune_behavior_backups(
        "workbuddy",
        &crate::modules::backup_storage::scope_for_path(config_dir),
    );
    Ok((report, db_backup))
}

fn remap_database_only(
    runtime_dir: &Path,
    config_dir: &Path,
    target_uid: &str,
) -> Result<WorkbuddySessionTransferReport, String> {
    validate_uid(target_uid)?;
    let db_path = config_dir.join("workbuddy.db");
    if !db_path.is_file() {
        return Ok(WorkbuddySessionTransferReport::default());
    }
    let transfer_lock = TRANSFER_LOCK.get_or_init(|| Mutex::new(()));
    let _guard = transfer_lock
        .try_lock()
        .map_err(|_| "WorkBuddy 本地会话合并正在进行，请稍后重试".to_string())?;
    let backup_root = crate::modules::backup_storage::behavior_backup_dir(
        "workbuddy",
        &crate::modules::backup_storage::scope_for_path(runtime_dir),
        &operation_id(),
    )?;
    let updated_session_rows =
        remap_workbuddy_database_user_id(&db_path, target_uid, &backup_root.join("database"))?;
    let _ = crate::modules::backup_storage::prune_behavior_backups(
        "workbuddy",
        &crate::modules::backup_storage::scope_for_path(runtime_dir),
    );
    Ok(WorkbuddySessionTransferReport {
        updated_session_rows,
        ..WorkbuddySessionTransferReport::default()
    })
}

fn transfer_local_sessions(
    runtime_dir: &Path,
    source: WorkbuddyAccountScope<'_>,
    target: WorkbuddyAccountScope<'_>,
    allow_infer_source_enterprise: bool,
) -> Result<WorkbuddySessionTransferReport, String> {
    let (source_uid, target_uid) = (source.uid, target.uid);
    validate_uid(source_uid)?;
    validate_uid(target_uid)?;
    if same_account_scope(source, target) {
        return Ok(WorkbuddySessionTransferReport::default());
    }

    let transfer_lock = TRANSFER_LOCK.get_or_init(|| Mutex::new(()));
    let _guard = transfer_lock
        .try_lock()
        .map_err(|_| "WorkBuddy 本地会话合并正在进行，请稍后重试".to_string())?;

    let runtime_dir_string = runtime_dir.to_string_lossy().to_string();
    let (config_dir, electron_data_dir) =
        workbuddy_instance::resolve_workbuddy_runtime_dirs(&runtime_dir_string)?;
    let backup_root = crate::modules::backup_storage::behavior_backup_dir(
        "workbuddy",
        &crate::modules::backup_storage::scope_for_path(runtime_dir),
        &operation_id(),
    )?;

    let mut report = WorkbuddySessionTransferReport::default();
    if source_uid != target_uid {
        let mut available = HashSet::new();
        let mut skipped_empty_index_workspaces = 0usize;
        let extension_roots = select_extension_data_roots(source_uid)?;
        if extension_roots.is_empty() {
            // WorkBuddy 5.x 会话统一存放在 workbuddy.db（按 user_id 区分），不存在
            // 旧版的 per-uid 本地会话目录，因此这里只跳过目录级合并，仍需执行下方
            // 的数据库层 user_id 重映射（这才是 WorkBuddy 真正生效的会话合并）。
            logger::log_warn(&format!(
                "[WorkBuddy Session Transfer] 未找到来源账号本地会话目录（uid={}），跳过目录级合并，将继续执行数据库层合并",
                source_uid
            ));
        } else {
            for (label, extension_data_dir) in extension_roots {
                let file_report =
                    codebuddy_session_transfer::sync_history_between_accounts_with_available(
                        &extension_data_dir,
                        source_uid,
                        target_uid,
                        &backup_root.join(label),
                        Some(&mut available),
                    )
                    .map_err(workbuddy_error)?;
                report.added_conversations += file_report.added_conversations;
                report.replaced_conversations += file_report.replaced_conversations;
                report.scanned_workspaces += file_report.scanned_workspaces;
                skipped_empty_index_workspaces += file_report.skipped_empty_index_workspaces;
            }
        }

        report.updated_session_rows += remap_workbuddy_database_user_id(
            &config_dir.join("workbuddy.db"),
            target_uid,
            &backup_root.join("database"),
        )?;
        let selected = (skipped_empty_index_workspaces > 0).then_some(&available);
        for legacy_db in [
            electron_data_dir.join("codebuddy-sessions.vscdb"),
            config_dir.join("codebuddy-sessions.vscdb"),
        ] {
            if !legacy_db.is_file() {
                continue;
            }
            report.updated_session_rows += codebuddy_session_transfer::remap_session_database_rows(
                &legacy_db,
                source_uid,
                target_uid,
                &backup_root.join("legacy-database"),
                selected,
            )
            .map_err(workbuddy_error)?;
            break;
        }
    }

    match transfer_local_pins(
        &config_dir,
        source,
        target,
        &backup_root.join("pins"),
        allow_infer_source_enterprise,
    ) {
        Ok(added) => report.added_pins = added,
        Err(error) => logger::log_warn(&format!(
            "[WorkBuddy Session Transfer] 置顶任务同步失败: {error}"
        )),
    }

    match transfer_local_workspace_storage(
        &config_dir,
        source,
        target,
        &backup_root.join("storage"),
        allow_infer_source_enterprise,
    ) {
        Ok(synced) => report.synced_storage_files = synced,
        Err(error) => logger::log_warn(&format!(
            "[WorkBuddy Session Transfer] 工作空间状态同步失败: {error}"
        )),
    }

    logger::log_info(&format!(
        "[WorkBuddy Session Transfer] 合并完成: source_uid={}, target_uid={}, workspaces={}, added={}, replaced={}, db_rows={}, pins={}, storage_files={}",
        source_uid,
        target_uid,
        report.scanned_workspaces,
        report.added_conversations,
        report.replaced_conversations,
        report.updated_session_rows,
        report.added_pins,
        report.synced_storage_files
    ));
    let _ = crate::modules::backup_storage::prune_behavior_backups(
        "workbuddy",
        &crate::modules::backup_storage::scope_for_path(runtime_dir),
    );
    Ok(report)
}

fn account_storage_dirs(
    config_dir: &Path,
    scope: WorkbuddyAccountScope<'_>,
    allow_infer_enterprise: bool,
) -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let storage = config_dir.join("storage");
    validate_uid(scope.uid)?;
    let explicit_enterprise = normalized_enterprise_id(scope.enterprise_id);
    let account = if let Some(enterprise_id) = explicit_enterprise {
        validate_uid(enterprise_id)?;
        storage.join(format!("user-{}-{enterprise_id}", scope.uid))
    } else {
        let personal = storage.join(format!("user-{}-personal", scope.uid));
        if !allow_infer_enterprise || personal.is_dir() {
            personal
        } else {
            find_unique_user_storage_dir(&storage, scope.uid)?.unwrap_or(personal)
        }
    };
    let legacy_account = storage.join(format!("user-{}", scope.uid));
    let global = account.join("global");
    for directory in [&storage, &account, &global, &legacy_account] {
        reject_symlink_if_exists(directory)?;
    }
    Ok((global, account, legacy_account))
}

fn find_unique_user_storage_dir(storage: &Path, uid: &str) -> Result<Option<PathBuf>, String> {
    if !storage.is_dir() {
        return Ok(None);
    }
    reject_symlink_if_exists(storage)?;
    let prefix = format!("user-{uid}-");
    let personal_name = format!("user-{uid}-personal");
    let mut matches = Vec::new();
    for entry in fs::read_dir(storage)
        .map_err(|error| format!("读取 WorkBuddy storage 目录失败: {error}"))?
    {
        let entry = entry.map_err(|error| format!("读取 WorkBuddy storage 条目失败: {error}"))?;
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if !name_str.starts_with(&prefix) {
            continue;
        }
        if name_str.ends_with("-personal") && name_str != personal_name {
            continue;
        }
        let meta = fs::symlink_metadata(entry.path())
            .map_err(|error| format!("读取 WorkBuddy storage 属性失败: {error}"))?;
        if meta.is_dir() && !meta.file_type().is_symlink() {
            matches.push(entry.path());
        }
    }
    if matches.len() == 1 {
        Ok(matches.pop())
    } else {
        Ok(None)
    }
}

fn pinned_conversation_paths(
    config_dir: &Path,
    scope: WorkbuddyAccountScope<'_>,
    allow_infer_enterprise: bool,
) -> Result<[PathBuf; 3], String> {
    let (global, account, legacy_account) =
        account_storage_dirs(config_dir, scope, allow_infer_enterprise)?;
    Ok([
        global.join("conversations.json"),
        account.join("conversations.json"),
        legacy_account.join("conversations.json"),
    ])
}

fn read_conversation_namespace(path: &Path) -> Result<Map<String, Value>, String> {
    reject_symlink_if_exists(path)?;
    match fs::read_to_string(path) {
        Ok(raw) => {
            let namespace: Map<String, Value> = serde_json::from_str(&raw)
                .map_err(|error| format!("解析 WorkBuddy 置顶任务失败: {error}"))?;
            if namespace.get("pinned").is_some_and(|items| !items.is_array()) {
                return Err(format!("WorkBuddy 置顶任务字段不是列表: {}", path.display()));
            }
            Ok(namespace)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(error) => Err(format!("读取 WorkBuddy 置顶任务失败: {error}")),
    }
}

fn pinned_items(namespace: &Map<String, Value>) -> impl Iterator<Item = &Value> {
    namespace
        .get("pinned")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn pinned_id(item: &Value) -> Option<&str> {
    item.get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
}

fn transfer_local_pins(
    config_dir: &Path,
    source: WorkbuddyAccountScope<'_>,
    target: WorkbuddyAccountScope<'_>,
    backup_dir: &Path,
    allow_infer_source_enterprise: bool,
) -> Result<usize, String> {
    let db_path = config_dir.join("workbuddy.db");
    let [source_path, source_legacy, source_uid_legacy] =
        pinned_conversation_paths(config_dir, source, allow_infer_source_enterprise)?;
    let mut source_pins = Vec::new();
    let mut source_pointers: Vec<(&'static str, String)> = Vec::new();
    let mut seen_pointer_keys: HashSet<&'static str> = HashSet::new();
    for path in [&source_path, &source_legacy, &source_uid_legacy] {
        let ns = read_conversation_namespace(path)?;
        source_pins.extend(pinned_items(&ns).cloned());
        for &key in LOCAL_CONVERSATION_POINTER_KEYS {
            if seen_pointer_keys.contains(key) {
                continue;
            }
            if let Some(id) = ns
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
            {
                seen_pointer_keys.insert(key);
                source_pointers.push((key, id.to_owned()));
            }
        }
    }
    if (source_pins.is_empty() && source_pointers.is_empty()) || !db_path.is_file() {
        return Ok(0);
    }

    // The session transfer has already assigned the local index to the target.
    // Cloud conversations may also have cached rows, with a different transport.
    reject_symlink_if_exists(&db_path)?;
    let connection =
        Connection::open_with_flags(&db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|error| format!("打开 WorkBuddy 置顶任务索引失败: {error}"))?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|error| format!("设置 WorkBuddy 置顶任务索引超时失败: {error}"))?;
    let columns = connection
        .prepare("SELECT name FROM pragma_table_info('sessions')")
        .and_then(|mut query| {
            query
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<HashSet<_>, _>>()
        })
        .map_err(|error| format!("读取 WorkBuddy 置顶任务索引结构失败: {error}"))?;
    if !columns.contains("id") || !columns.contains("user_id") || !columns.contains("deleted_at") {
        return Ok(0);
    }
    let sql = if columns.contains("transport") {
        "SELECT id FROM sessions WHERE user_id = ?1 AND deleted_at IS NULL AND (transport IS NULL OR transport = 'local')"
    } else {
        "SELECT id FROM sessions WHERE user_id = ?1 AND deleted_at IS NULL"
    };
    let local_ids = connection
        .prepare(sql)
        .and_then(|mut query| {
            query
                .query_map([target.uid], |row| row.get::<_, String>(0))?
                .collect::<Result<HashSet<_>, _>>()
        })
        .map_err(|error| format!("读取 WorkBuddy 本地任务失败: {error}"))?;
    source_pins.retain(|item| pinned_id(item).is_some_and(|id| local_ids.contains(id)));
    source_pointers.retain(|(_, id)| local_ids.contains(id));
    if source_pins.is_empty() && source_pointers.is_empty() {
        return Ok(0);
    }

    let [target_path, target_legacy, target_uid_legacy] =
        pinned_conversation_paths(config_dir, target, false)?;
    let mut namespace = read_conversation_namespace(&target_path)?;
    let mut pins: Vec<Value> = pinned_items(&namespace).cloned().collect();
    let mut seen: HashSet<String> = pins
        .iter()
        .filter_map(pinned_id)
        .map(str::to_owned)
        .collect();
    for path in [&target_legacy, &target_uid_legacy] {
        pins.extend(
            pinned_items(&read_conversation_namespace(path)?)
                .filter(|item| pinned_id(item).is_some_and(|id| seen.insert(id.to_owned())))
                .cloned(),
        );
    }
    let target_count = pins.len();
    pins.extend(
        source_pins
            .into_iter()
            .filter(|item| pinned_id(item).is_some_and(|id| seen.insert(id.to_owned()))),
    );
    let added = pins.len() - target_count;

    let mut pointers_changed = false;
    for (key, id) in source_pointers {
        let next_value = Value::String(id);
        if namespace.get(key) != Some(&next_value) {
            namespace.insert(key.into(), next_value);
            pointers_changed = true;
        }
    }

    if added == 0 && !pointers_changed {
        return Ok(0);
    }

    if added > 0 {
        namespace.insert("pinned".into(), Value::Array(pins));
    }
    if target_path.is_file() {
        fs::create_dir_all(backup_dir)
            .and_then(|()| fs::copy(&target_path, backup_dir.join("conversations.json")))
            .map_err(|error| format!("备份 WorkBuddy 置顶任务失败: {error}"))?;
    }
    let content = serde_json::to_string_pretty(&namespace).map_err(|error| error.to_string())?;
    crate::modules::atomic_write::write_secret_string_atomic(&target_path, &content)?;
    Ok(added)
}

fn json_contains_sensitive_key(value: &Value) -> bool {
    match value {
        Value::Object(map) => map.iter().any(|(key, val)| {
            let lowered = key.to_ascii_lowercase();
            FORBIDDEN_SECRET_KEY_TOKENS
                .iter()
                .any(|token| lowered.contains(token))
                || json_contains_sensitive_key(val)
        }),
        Value::Array(items) => items.iter().any(json_contains_sensitive_key),
        _ => false,
    }
}

/// Synchronize allowlisted local workspace/UI state JSON files from the outgoing
/// account's `storage/user-{uid}-{enterprise}` directory to the target account.
/// This ensures switching back to a previously used account (`B -> A`) carries
/// over workspace state instead of reverting to `A`'s stale snapshot.
fn transfer_local_workspace_storage(
    config_dir: &Path,
    source: WorkbuddyAccountScope<'_>,
    target: WorkbuddyAccountScope<'_>,
    backup_dir: &Path,
    allow_infer_source_enterprise: bool,
) -> Result<usize, String> {
    let (source_global, source_account, source_legacy) =
        account_storage_dirs(config_dir, source, allow_infer_source_enterprise)?;
    let (target_global, target_account, _) = account_storage_dirs(config_dir, target, false)?;

    let mut synced = 0usize;
    let pairs: [(&str, &Path, &Path); 3] = [
        ("global", &source_global, &target_global),
        ("account", &source_account, &target_account),
        ("legacy", &source_legacy, &target_account),
    ];
    let mut handled_targets: HashSet<PathBuf> = HashSet::new();

    for (scope_label, src_dir, dst_dir) in pairs {
        if !src_dir.is_dir() {
            continue;
        }
        for &file_name in LOCAL_WORKSPACE_STORAGE_FILES {
            let source_file = src_dir.join(file_name);
            if !source_file.is_file() {
                continue;
            }
            reject_symlink_if_exists(&source_file)?;
            let target_file = dst_dir.join(file_name);
            if !handled_targets.insert(target_file.clone()) {
                continue;
            }
            reject_symlink_if_exists(&target_file)?;

            let source_raw = fs::read_to_string(&source_file).map_err(|error| {
                format!(
                    "读取 WorkBuddy 工作空间状态失败: path={}, error={error}",
                    source_file.display()
                )
            })?;
            let parsed: Value = match serde_json::from_str(&source_raw) {
                Ok(value) => value,
                Err(_) => continue,
            };
            if json_contains_sensitive_key(&parsed) {
                continue;
            }

            if target_file.is_file() {
                let target_raw = fs::read_to_string(&target_file).map_err(|error| {
                    format!(
                        "读取目标 WorkBuddy 工作空间状态失败: path={}, error={error}",
                        target_file.display()
                    )
                })?;
                if target_raw == source_raw {
                    continue;
                }
                let source_mtime = fs::metadata(&source_file)
                    .and_then(|meta| meta.modified())
                    .ok();
                let target_mtime = fs::metadata(&target_file)
                    .and_then(|meta| meta.modified())
                    .ok();
                if let (Some(src_t), Some(dst_t)) = (source_mtime, target_mtime) {
                    if dst_t > src_t {
                        continue;
                    }
                }
                let backup_file = backup_dir.join(scope_label).join(file_name);
                if let Some(parent) = backup_file.parent() {
                    fs::create_dir_all(parent).map_err(|error| {
                        format!("创建 WorkBuddy 工作空间备份目录失败: {error}")
                    })?;
                }
                fs::copy(&target_file, &backup_file).map_err(|error| {
                    format!("备份 WorkBuddy 工作空间状态失败: {error}")
                })?;
            }

            crate::modules::atomic_write::write_secret_string_atomic(&target_file, &source_raw)?;
            synced += 1;
        }
    }

    Ok(synced)
}

fn validate_uid(uid: &str) -> Result<(), String> {
    let trimmed = uid.trim();
    if trimmed.is_empty() || trimmed != uid {
        return Err("WorkBuddy UID 为空或包含首尾空白".to_string());
    }
    if uid.contains('/') || uid.contains('\\') || uid.contains("..") || uid.contains('\0') {
        return Err("WorkBuddy UID 包含不安全的路径字符".to_string());
    }
    let mut components = Path::new(uid).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err("WorkBuddy UID 不是安全的单级路径".to_string()),
    }
}

fn select_extension_data_roots(source_uid: &str) -> Result<Vec<(&'static str, PathBuf)>, String> {
    let home = dirs::home_dir().ok_or("无法获取用户主目录")?;
    #[cfg(target_os = "macos")]
    let base = home.join("Library").join("Application Support");
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join("AppData").join("Local"));
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let base = home.join(".local").join("share");

    let current = base.join("WorkBuddyExtension").join("Data");
    if account_has_history(&current, source_uid)? {
        return Ok(vec![("workbuddy-extension", current)]);
    }

    let legacy = base.join("CodeBuddyExtension").join("Data");
    if account_has_history(&legacy, source_uid)? {
        return Ok(vec![("legacy-codebuddy-extension", legacy)]);
    }
    Ok(Vec::new())
}

fn account_has_history(extension_data_dir: &Path, uid: &str) -> Result<bool, String> {
    let account_root = extension_data_dir.join(uid);
    if !account_root.is_dir() {
        return Ok(false);
    }
    reject_symlink_if_exists(&account_root)?;
    for entry in fs::read_dir(&account_root).map_err(|error| {
        format!(
            "读取 WorkBuddy 会话根目录失败: path={}, error={}",
            account_root.display(),
            error
        )
    })? {
        let entry = entry.map_err(|error| format!("读取 WorkBuddy 会话目录失败: {}", error))?;
        let metadata = fs::symlink_metadata(entry.path())
            .map_err(|error| format!("读取 WorkBuddy 会话目录属性失败: {}", error))?;
        if metadata.is_dir()
            && !metadata.file_type().is_symlink()
            && entry.path().join(uid).join("history").is_dir()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn infer_recent_local_source_uid(
    db_path: &Path,
    target_uid: &str,
) -> Result<Option<String>, String> {
    if !db_path.is_file() {
        return Ok(None);
    }
    reject_symlink_if_exists(db_path)?;
    let connection =
        Connection::open_with_flags(db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(
            |error| {
                format!(
                    "打开 WorkBuddy 会话数据库失败: path={}, error={}",
                    db_path.display(),
                    error
                )
            },
        )?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|error| format!("设置 WorkBuddy 会话数据库超时失败: {}", error))?;
    let columns = connection
        .prepare("SELECT name FROM pragma_table_info('sessions')")
        .and_then(|mut query| {
            query
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<HashSet<_>, _>>()
        })
        .map_err(|error| format!("检查 WorkBuddy 会话数据库结构失败: {}", error))?;
    if !columns.contains("user_id") || !columns.contains("deleted_at") {
        return Ok(None);
    }
    let transport_filter = if columns.contains("transport") {
        " AND (transport IS NULL OR transport = 'local')"
    } else {
        ""
    };
    let order_clause = if columns.contains("updated_at") {
        " ORDER BY updated_at DESC"
    } else {
        ""
    };
    let sql = format!(
        "SELECT user_id FROM sessions WHERE user_id IS NOT NULL AND user_id != '' AND user_id != ?1 AND deleted_at IS NULL{transport_filter}{order_clause} LIMIT 1"
    );
    let mut statement = connection
        .prepare(&sql)
        .map_err(|error| format!("查询 WorkBuddy 最近活跃账号失败: {}", error))?;
    let mut rows = statement
        .query([target_uid])
        .map_err(|error| format!("读取 WorkBuddy 最近活跃账号失败: {}", error))?;
    if let Some(row) = rows
        .next()
        .map_err(|error| format!("读取 WorkBuddy 最近活跃账号失败: {}", error))?
    {
        let uid: String = row
            .get(0)
            .map_err(|error| format!("解析 WorkBuddy 最近活跃账号失败: {}", error))?;
        let trimmed = uid.trim();
        if !trimmed.is_empty() && trimmed != target_uid {
            return Ok(Some(trimmed.to_owned()));
        }
    }
    Ok(None)
}

fn remap_workbuddy_database_user_id(
    db_path: &Path,
    target_uid: &str,
    backup_root: &Path,
) -> Result<usize, String> {
    let (changed, _) = remap_workbuddy_database_user_id_with_backup(db_path, target_uid, backup_root)?;
    Ok(changed)
}

fn remap_workbuddy_database_user_id_with_backup(
    db_path: &Path,
    target_uid: &str,
    backup_root: &Path,
) -> Result<(usize, Option<WorkbuddyDatabaseBackup>), String> {
    if !db_path.is_file() {
        return Ok((0, None));
    }
    reject_symlink_if_exists(db_path)?;
    let backup_existed = backup_root.exists();
    fs::create_dir_all(backup_root).map_err(|error| {
        format!(
            "创建 WorkBuddy 会话数据库备份目录失败: path={}, error={}",
            backup_root.display(),
            error
        )
    })?;
    let copied_files = match backup_sqlite_database(db_path, backup_root) {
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
            "打开 WorkBuddy 会话数据库失败: path={}, error={}",
            db_path.display(),
            error
        )
    })?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|error| format!("设置 WorkBuddy 会话数据库超时失败: {}", error))?;

    let columns = connection
        .prepare("SELECT name FROM pragma_table_info('sessions')")
        .and_then(|mut query| {
            query
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<HashSet<_>, _>>()
        })
        .map_err(|error| format!("检查 WorkBuddy 会话数据库结构失败: {}", error))?;
    if !columns.contains("user_id") || !columns.contains("deleted_at") {
        drop(connection);
        cleanup_sqlite_backup(&copied_files, backup_root, backup_existed);
        return Ok((0, None));
    }
    let transport_filter = if columns.contains("transport") {
        " AND (transport IS NULL OR transport = 'local')"
    } else {
        ""
    };
    let count_sql = format!(
        "SELECT COUNT(*) FROM sessions WHERE user_id != ?1 AND deleted_at IS NULL{transport_filter}"
    );
    let update_sql = format!(
        "UPDATE sessions SET user_id = ?1 WHERE user_id != ?1 AND deleted_at IS NULL{transport_filter}"
    );
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| format!("开启 WorkBuddy 会话数据库事务失败: {}", error))?;
    let update_count: usize = transaction
        .query_row(&count_sql, [target_uid], |row| row.get(0))
        .map_err(|error| format!("读取 WorkBuddy 会话索引失败: {}", error))?;
    if update_count == 0 {
        drop(transaction);
        drop(connection);
        cleanup_sqlite_backup(&copied_files, backup_root, backup_existed);
        return Ok((0, None));
    }

    let changed = transaction
        .execute(&update_sql, [target_uid])
        .map_err(|error| format!("更新 WorkBuddy 会话 user_id 失败: {}", error))?;
    transaction
        .commit()
        .map_err(|error| format!("提交 WorkBuddy 会话数据库事务失败: {}", error))?;
    let backup = WorkbuddyDatabaseBackup {
        db_path: db_path.to_path_buf(),
        backup_root: backup_root.to_path_buf(),
        files: copied_files,
    };
    Ok((changed, Some(backup)))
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

fn backup_sqlite_database(db_path: &Path, backup_root: &Path) -> Result<Vec<OsString>, String> {
    let mut copied = Vec::new();
    for suffix in SQLITE_BACKUP_SUFFIXES {
        let source = sqlite_sidecar_path(db_path, suffix);
        reject_symlink_if_exists(&source)?;
        if !source.is_file() {
            continue;
        }
        let file_name = source
            .file_name()
            .ok_or_else(|| format!("无法解析 WorkBuddy 数据库文件名: {}", source.display()))?;
        fs::copy(&source, backup_root.join(file_name)).map_err(|error| {
            format!(
                "备份 WorkBuddy 会话数据库失败: path={}, error={}",
                source.display(),
                error
            )
        })?;
        copied.push(file_name.to_os_string());
    }
    Ok(copied)
}

fn cleanup_sqlite_backup(copied_files: &[OsString], backup_root: &Path, backup_existed: bool) {
    for file_name in copied_files {
        let _ = fs::remove_file(backup_root.join(file_name));
    }
    if !backup_existed {
        let _ = fs::remove_dir(backup_root);
    }
}

fn reject_symlink_if_exists(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(format!(
            "拒绝通过符号链接读写 WorkBuddy 会话: {}",
            path.display()
        )),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "读取 WorkBuddy 会话路径属性失败: path={}, error={}",
            path.display(),
            error
        )),
    }
}

fn operation_id() -> String {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{}-{}", timestamp, std::process::id())
}

fn workbuddy_error(error: String) -> String {
    error
        .replace("CodeBuddy 本地会话", "WorkBuddy 本地会话")
        .replace("CodeBuddy 会话", "WorkBuddy 会话")
        .replace("CodeBuddy IDE", "WorkBuddy IDE")
        .replace("CodeBuddy 工作区", "WorkBuddy 工作区")
        .replace("CodeBuddy 目标", "WorkBuddy 目标")
        .replace("CodeBuddy conversationId", "WorkBuddy conversationId")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "cockpit-workbuddy-session-transfer-{}-{}-{}",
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

    #[test]
    fn rejects_unsafe_uids() {
        for uid in ["", "../a", "a/b", "a\\b", "a..b", " a"] {
            assert!(validate_uid(uid).is_err(), "uid should be rejected: {uid}");
        }
        assert!(validate_uid("384c6dd0-c1bc-4ae2-a0d0-f70350c62f7b").is_ok());
    }

    #[test]
    fn remaps_all_active_sessions_and_preserves_deleted_sessions() {
        let temp = TestDir::new();
        let db_path = temp.0.join("workbuddy.db");
        let connection = Connection::open(&db_path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE sessions (
                    id TEXT PRIMARY KEY,
                    cwd TEXT NOT NULL,
                    user_id TEXT NOT NULL,
                    status TEXT NOT NULL,
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL,
                    deleted_at INTEGER
                );
                INSERT INTO sessions VALUES ('a', '/', 'source', 'Done', 1, 2, NULL);
                INSERT INTO sessions VALUES ('b', '/', 'other', 'Done', 1, 2, NULL);
                INSERT INTO sessions VALUES ('c', '/', 'source', 'Done', 1, 2, 3);
                INSERT INTO sessions VALUES ('d', '/', 'target', 'Done', 1, 2, NULL);",
            )
            .unwrap();
        drop(connection);

        let changed =
            remap_workbuddy_database_user_id(&db_path, "target", &temp.0.join("backup")).unwrap();
        assert_eq!(changed, 2);

        let connection = Connection::open(&db_path).unwrap();
        let active_non_target: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM sessions WHERE deleted_at IS NULL AND user_id != 'target'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let deleted_user: String = connection
            .query_row("SELECT user_id FROM sessions WHERE id = 'c'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(active_non_target, 0);
        assert_eq!(deleted_user, "source");
        assert!(temp.0.join("backup/workbuddy.db").is_file());
    }

    #[test]
    fn transfers_local_pins_after_session_remap_without_changing_target_order() {
        let temp = TestDir::new();
        let source = WorkbuddyAccountScope {
            uid: "source",
            enterprise_id: Some("org"),
        };
        let target = WorkbuddyAccountScope {
            uid: "target",
            enterprise_id: None,
        };
        let source_path = temp
            .0
            .join("storage/user-source-org/global/conversations.json");
        let legacy_path = temp.0.join("storage/user-source/conversations.json");
        let target_path = temp
            .0
            .join("storage/user-target-personal/global/conversations.json");
        for (path, body) in [
            (
                &source_path,
                json!({"pinned":[
                    {"id":"local","groupKey":"workspace-1"},
                    {"id":"duplicate","groupKey":"source"},
                    {"id":"cloud","groupKey":"cloud"},
                    {"id":"deleted","groupKey":"workspace-1"},
                    {"id":"missing","groupKey":"workspace-1"}
                ]}),
            ),
            (
                &legacy_path,
                json!({"pinned":[{"id":"legacy","groupKey":"workspace-2"}]}),
            ),
            (
                &target_path,
                json!({"pinned":[{"id":"duplicate","groupKey":"target"}],"keep":true}),
            ),
        ] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, body.to_string()).unwrap();
        }
        let original_source = fs::read(&source_path).unwrap();
        let original_target = fs::read(&target_path).unwrap();
        let db_path = temp.0.join("workbuddy.db");
        Connection::open(&db_path).unwrap().execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE sessions (id TEXT PRIMARY KEY, user_id TEXT, deleted_at INTEGER, transport TEXT);
             INSERT INTO sessions VALUES ('local', 'source', NULL, 'local'),
                 ('legacy', 'source', NULL, 'local'), ('duplicate', 'target', NULL, 'local'),
                 ('cloud', 'source', -1, 'cloud'), ('deleted', 'source', 8, 'local');",
        ).unwrap();

        let backup = temp.0.join("backup");
        assert_eq!(
            remap_workbuddy_database_user_id(&db_path, target.uid, &backup.join("database"))
                .unwrap(),
            2
        );
        for unreadable_target in [
            "invalid JSON",
            r#"{"pinned":{"id":"preserve-me","groupKey":"target"},"keep":true}"#,
        ] {
            fs::write(&target_path, unreadable_target).unwrap();
            assert!(
                transfer_local_pins(&temp.0, source, target, &backup.join("pins"), false).is_err()
            );
            assert_eq!(fs::read_to_string(&target_path).unwrap(), unreadable_target);
        }
        fs::write(&target_path, &original_target).unwrap();
        assert_eq!(
            transfer_local_pins(&temp.0, source, target, &backup.join("pins"), false).unwrap(),
            2
        );
        let expected = json!({"pinned":[
            {"id":"duplicate","groupKey":"target"},
            {"id":"local","groupKey":"workspace-1"},
            {"id":"legacy","groupKey":"workspace-2"},
        ],"keep":true});
        assert_eq!(
            Value::Object(read_conversation_namespace(&target_path).unwrap()),
            expected
        );
        assert_eq!(fs::read(&source_path).unwrap(), original_source);
        assert_eq!(
            fs::read(backup.join("pins/conversations.json")).unwrap(),
            original_target
        );
        assert_eq!(
            transfer_local_pins(&temp.0, source, target, &backup.join("pins"), false).unwrap(),
            0
        );
    }

    #[test]
    fn missing_database_is_a_noop() {
        let temp = TestDir::new();
        assert_eq!(
            remap_workbuddy_database_user_id(
                &temp.0.join("missing.db"),
                "target",
                &temp.0.join("backup")
            )
            .unwrap(),
            0
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn cold_switch_merges_before_replacing_local_login() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;

        const FIXTURE_HOME: &str = "COCKPIT_WORKBUDDY_SWITCH_FIXTURE_HOME";
        let Some(root) = std::env::var_os(FIXTURE_HOME).map(PathBuf::from) else {
            let temp = TestDir::new();
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "modules::workbuddy_session_transfer::tests::cold_switch_merges_before_replacing_local_login",
                    "--nocapture",
                ])
                .env(FIXTURE_HOME, &temp.0)
                .env("HOME", &temp.0)
                .env("COCKPIT_TOOLS_DATA_DIR", temp.0.join("cockpit"))
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        };

        assert_eq!(dirs::home_dir().as_deref(), Some(root.as_path()));
        let auth_file = workbuddy_account::get_default_workbuddy_auth_file_path().unwrap();
        assert!(auth_file.starts_with(&root));
        let executable = root.join("WorkBuddy.app/Contents/MacOS/WorkBuddy");
        fs::create_dir_all(executable.parent().unwrap()).unwrap();
        fs::write(
            &executable,
            "#!/bin/sh\nprintf '%s' 'BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc='\n",
        )
        .unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        crate::modules::config::patch_user_config(|config| {
            config.workbuddy_app_path = executable.to_string_lossy().into_owned();
            config.workbuddy_share_sessions_on_switch = true;
            Ok(())
        })
        .unwrap();
        assert_eq!(
            crate::modules::process::resolve_workbuddy_launch_path().unwrap(),
            executable
        );

        fs::create_dir_all(auth_file.parent().unwrap()).unwrap();
        crate::modules::workbuddy_auth_crypto::with_test_key(|| {
            let login = serde_json::json!({
                "account": {"uid": "source"}, "auth": {"accessToken": "source+fixture-token"}
            });
            let encrypted = crate::modules::workbuddy_auth_crypto::encode_session(&login).unwrap();
            fs::write(&auth_file, encrypted.to_string()).unwrap();
        });

        let runtime = root.join(".workbuddy");
        fs::create_dir_all(&runtime).unwrap();
        let database = runtime.join("workbuddy.db");
        let conn = Connection::open(&database).unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (id TEXT PRIMARY KEY, user_id TEXT, deleted_at INTEGER);
             INSERT INTO sessions VALUES ('session', 'source', NULL);",
        )
        .unwrap();
        drop(conn);
        let target: WorkbuddyAccount = serde_json::from_value(serde_json::json!({
            "id": "target", "uid": "target", "email": "fixture@example.invalid",
            "access_token": "fixture-target-token", "created_at": 0, "last_used": 0
        }))
        .unwrap();

        let report = prepare_account_switch(&runtime, &target).unwrap();
        assert_eq!(
            report.updated_session_rows, 1,
            "cold switch skipped source sessions"
        );
        let actual_uid: String = Connection::open(database)
            .unwrap()
            .query_row(
                "SELECT user_id FROM sessions WHERE id = 'session'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(actual_uid, "target");

        let invalid_login = br#"{"auth":{}}"#;
        fs::write(&auth_file, invalid_login).unwrap();
        assert!(prepare_account_switch(&runtime, &target).is_err());
        assert_eq!(fs::read(&auth_file).unwrap(), invalid_login);

        fs::remove_file(&auth_file).unwrap();
        assert_eq!(
            prepare_account_switch(&runtime, &target)
                .unwrap()
                .updated_session_rows,
            0
        );
        assert!(auth_file.is_file());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn treats_workbuddy_junctions_to_the_same_history_as_already_shared() {
        let temp = TestDir::new();
        let shared = temp.0.join("shared");
        let history = shared.join("history/workspace");
        fs::create_dir_all(&history).unwrap();
        let index = br#"{"conversations":[{"id":"existing"}]}"#;
        fs::write(history.join("index.json"), index).unwrap();
        let data_root = temp.0.join("CodeBuddyExtension/Data");
        let source = data_root.join("source/CodeBuddyIDE/source");
        let target = data_root.join("target/CodeBuddyIDE/target");
        for path in [&source, &target] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            junction::create(&shared, path).unwrap();
        }
        assert!(account_has_history(&data_root, "source").unwrap());
        let backup = temp.0.join("backup");
        let report = codebuddy_session_transfer::sync_history_between_accounts(
            &data_root, "source", "target", &backup,
        )
        .unwrap();
        assert_eq!(report.added_conversations, 0);
        assert_eq!(fs::read(history.join("index.json")).unwrap(), index);
        assert!(!backup.exists());

        junction::delete(&target).unwrap();
        fs::remove_dir(&target).unwrap();
        let different = temp.0.join("different");
        fs::create_dir_all(&different).unwrap();
        junction::create(&different, &target).unwrap();
        assert!(codebuddy_session_transfer::sync_history_between_accounts(
            &data_root, "source", "target", &backup,
        )
        .is_err());
        assert!(!different.join("history").exists());
    }

    #[test]
    fn merges_current_workbuddy_uid_layout_without_dropping_target_sessions() {
        let temp = TestDir::new();
        let data_root = temp.0.join("WorkBuddyExtension/Data");
        let source_account = data_root.join("source/VSCode/source");
        let target_account = data_root.join("target/VSCode/target");
        let source_history = source_account.join("history/workspace");
        let target_history = target_account.join("history/workspace");

        for (history, id, timestamp) in [
            (&source_history, "source-only", "2026-07-02T00:00:00Z"),
            (&target_history, "target-only", "2026-07-01T00:00:00Z"),
        ] {
            fs::create_dir_all(history.join(id).join("messages")).unwrap();
            fs::write(history.join(id).join("index.json"), br#"{"messages":[]}"#).unwrap();
            fs::write(
                history.join("index.json"),
                serde_json::to_vec_pretty(&serde_json::json!({
                    "conversations": [{
                        "id": id,
                        "createdAt": timestamp,
                        "lastMessageAt": timestamp
                    }],
                    "current": id
                }))
                .unwrap(),
            )
            .unwrap();
        }
        fs::create_dir_all(source_account.join("check-point/workspace/source-only")).unwrap();
        fs::write(
            source_account.join("check-point/workspace/source-only/meta.json"),
            "{}",
        )
        .unwrap();

        assert!(account_has_history(&data_root, "source").unwrap());
        let report = codebuddy_session_transfer::sync_history_between_accounts(
            &data_root,
            "source",
            "target",
            &temp.0.join("backup"),
        )
        .unwrap();
        assert_eq!(report.added_conversations, 1);

        let merged: serde_json::Value =
            serde_json::from_slice(&fs::read(target_history.join("index.json")).unwrap()).unwrap();
        assert_eq!(
            merged
                .get("conversations")
                .and_then(serde_json::Value::as_array)
                .map(Vec::len),
            Some(2)
        );
        assert!(target_history.join("target-only").is_dir());
        assert!(target_history.join("source-only").is_dir());
        assert!(target_account
            .join("check-point/workspace/source-only/meta.json")
            .is_file());
    }

    #[test]
    fn reusing_account_a_after_b_updates_local_sessions_active_pointer_and_workspace_storage() {
        let temp = TestDir::new();
        let config_dir = temp.0.join("workbuddy-config");
        fs::create_dir_all(&config_dir).unwrap();
        let db_path = config_dir.join("workbuddy.db");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE sessions (
                 id TEXT PRIMARY KEY,
                 user_id TEXT NOT NULL,
                 updated_at INTEGER NOT NULL,
                 deleted_at INTEGER,
                 transport TEXT
             );
             INSERT INTO sessions VALUES ('s-day28', 'acc-b', 100, NULL, 'local');
             INSERT INTO sessions VALUES ('s-day29', 'acc-b', 200, NULL, 'local');
             INSERT INTO sessions VALUES ('s-cloud-b', 'acc-b', 250, NULL, 'cloud');
             INSERT INTO sessions VALUES ('s-cloud-a', 'acc-a', 50, -1, 'cloud');",
        )
        .unwrap();
        drop(conn);

        let a_global = config_dir.join("storage/user-acc-a-personal/global");
        let b_global = config_dir.join("storage/user-acc-b-personal/global");
        fs::create_dir_all(&a_global).unwrap();
        fs::create_dir_all(&b_global).unwrap();

        // Day 28 snapshot left in account A's storage directory.
        fs::write(
            a_global.join("conversations.json"),
            json!({
                "pinned": [{"id": "s-day28", "groupKey": "ws-1"}],
                "activeConversationId": "s-day28",
                "keep": true
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            a_global.join("workspaces.json"),
            json!({"activeWorkspace": "/day28", "workspaces": ["/day28"]}).to_string(),
        )
        .unwrap();

        std::thread::sleep(Duration::from_millis(30));

        // Day 29 state written by account B (plus a secret-bearing file that must never be copied).
        fs::write(
            b_global.join("conversations.json"),
            json!({
                "pinned": [
                    {"id": "s-day29", "groupKey": "ws-2"},
                    {"id": "s-cloud-b", "groupKey": "cloud"}
                ],
                "activeConversationId": "s-day29",
                "currentConversationId": "s-cloud-b"
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            b_global.join("workspaces.json"),
            json!({"activeWorkspace": "/day29", "workspaces": ["/day28", "/day29"]}).to_string(),
        )
        .unwrap();
        fs::write(
            b_global.join("projects.json"),
            json!({"accessToken": "must-not-copy"}).to_string(),
        )
        .unwrap();

        // Even when source is inferred from workbuddy.db (None), switching B -> A updates everything safely.
        assert_eq!(
            infer_recent_local_source_uid(&db_path, "acc-a")
                .unwrap()
                .as_deref(),
            Some("acc-b")
        );

        let backup = temp.0.join("backup");
        let remapped =
            remap_workbuddy_database_user_id(&db_path, "acc-a", &backup.join("database")).unwrap();
        assert_eq!(remapped, 2);

        let conn = Connection::open(&db_path).unwrap();
        let owner = |id: &str| -> String {
            conn.query_row("SELECT user_id FROM sessions WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .unwrap()
        };
        assert_eq!(owner("s-day28"), "acc-a");
        assert_eq!(owner("s-day29"), "acc-a");
        assert_eq!(owner("s-cloud-b"), "acc-b");
        assert_eq!(owner("s-cloud-a"), "acc-a");
        drop(conn);

        let source = WorkbuddyAccountScope {
            uid: "acc-b",
            enterprise_id: None,
        };
        let target = WorkbuddyAccountScope {
            uid: "acc-a",
            enterprise_id: None,
        };
        let added_pins =
            transfer_local_pins(&config_dir, source, target, &backup.join("pins"), false).unwrap();
        assert_eq!(added_pins, 1);

        let a_conv = read_conversation_namespace(&a_global.join("conversations.json")).unwrap();
        assert_eq!(a_conv["activeConversationId"], "s-day29");
        // Cloud pointer from B must not leak into A.
        assert!(a_conv.get("currentConversationId").is_none());
        assert_eq!(a_conv["keep"], true);
        let pin_ids: Vec<&str> = a_conv["pinned"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(pinned_id)
            .collect();
        assert_eq!(pin_ids, vec!["s-day28", "s-day29"]);

        let synced_files = transfer_local_workspace_storage(
            &config_dir,
            source,
            target,
            &backup.join("storage"),
            false,
        )
        .unwrap();
        assert_eq!(synced_files, 1);
        let a_ws: Value =
            serde_json::from_str(&fs::read_to_string(a_global.join("workspaces.json")).unwrap())
                .unwrap();
        assert_eq!(a_ws["activeWorkspace"], "/day29");
        assert!(backup.join("storage/global/workspaces.json").is_file());
        assert!(!a_global.join("projects.json").exists());
    }

    #[test]
    fn storage_inference_avoids_prefix_personal_collision_and_explicit_target_override() {
        let temp = TestDir::new();
        let storage = temp.0.join("storage");
        fs::create_dir_all(storage.join("user-alice-dev-personal")).unwrap();
        assert_eq!(
            find_unique_user_storage_dir(&storage, "alice").unwrap(),
            None
        );

        fs::create_dir_all(storage.join("user-alice-org1")).unwrap();
        assert_eq!(
            find_unique_user_storage_dir(&storage, "alice").unwrap(),
            Some(storage.join("user-alice-org1"))
        );

        let personal_scope = WorkbuddyAccountScope {
            uid: "alice",
            enterprise_id: None,
        };
        let (_, explicit_account, _) =
            account_storage_dirs(&temp.0, personal_scope, false).unwrap();
        assert_eq!(explicit_account, storage.join("user-alice-personal"));
        let (_, inferred_account, _) = account_storage_dirs(&temp.0, personal_scope, true).unwrap();
        assert_eq!(inferred_account, storage.join("user-alice-org1"));
    }

    #[test]
    fn database_backup_restore_reverts_remapped_rows() {
        let temp = TestDir::new();
        let db_path = temp.0.join("workbuddy.db");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (id TEXT PRIMARY KEY, user_id TEXT NOT NULL, deleted_at INTEGER);
             INSERT INTO sessions VALUES ('s1', 'alice', NULL);",
        )
        .unwrap();
        drop(conn);

        let (changed, backup) =
            remap_workbuddy_database_user_id_with_backup(&db_path, "bob", &temp.0.join("backup"))
                .unwrap();
        assert_eq!(changed, 1);
        let backup = backup.expect("backup should be returned when rows change");
        backup.restore().unwrap();

        let owner: String = Connection::open(&db_path)
            .unwrap()
            .query_row("SELECT user_id FROM sessions WHERE id = 's1'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(owner, "alice");
    }
}
