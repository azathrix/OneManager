use std::{collections::HashSet, path::Path};

use rusqlite::{
    params, types::Type, Connection, OptionalExtension, Params, Row, TransactionBehavior,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use super::{error_message, Group, Profile, Result, Run};

const PROFILE_DATA_VERSION: u32 = 3;
const MULTI_PROFILE_DATA_VERSION: u32 = 4;
const LAUNCH_DATA_VERSION: u32 = 5;
const LUA_PLUGIN_DATA_VERSION: u32 = 6;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallImpact {
    pub incompatible_profiles: Vec<String>,
    pub affected_groups: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivedPluginData {
    pub id: String,
    pub game_id: String,
    pub archived_at: i64,
    pub reason: String,
    pub old_task_id: Option<String>,
    pub profiles_json: String,
    pub group_refs_json: String,
    pub workspace_json: Option<String>,
}

pub(super) fn open(path: &Path) -> Result<Connection> {
    let mut db = Connection::open(path).map_err(error_message)?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error_message)?;
    let version = data_version(&tx)?;

    match version {
        0 => {
            tx.execute_batch(
                "CREATE TABLE groups (
                    id TEXT NOT NULL UNIQUE,
                    enabled INTEGER NOT NULL,
                    start_time TEXT NOT NULL,
                    data TEXT NOT NULL
                );
                CREATE TABLE runs (
                    id TEXT NOT NULL UNIQUE,
                    group_id TEXT NOT NULL,
                    status TEXT NOT NULL,
                    data TEXT NOT NULL
                );
                CREATE UNIQUE INDEX one_active_run_per_group
                    ON runs(group_id) WHERE status IN ('queued', 'running');
                CREATE UNIQUE INDEX one_running_run
                    ON runs(status) WHERE status = 'running';
                CREATE TABLE scheduled_days (
                    group_id TEXT NOT NULL,
                    local_day TEXT NOT NULL,
                    PRIMARY KEY (group_id, local_day)
                );",
            )
            .map_err(error_message)?;
            tx.pragma_update(None, "user_version", 1)
                .map_err(error_message)?;
        }
        1 | 2 | PROFILE_DATA_VERSION | MULTI_PROFILE_DATA_VERSION | LAUNCH_DATA_VERSION
        | LUA_PLUGIN_DATA_VERSION => {}
        _ => return Err(format!("数据版本 {version} 不受此应用版本支持。")),
    }
    if version < PROFILE_DATA_VERSION {
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS profiles (
                id TEXT NOT NULL UNIQUE,
                game_id TEXT NOT NULL,
                name TEXT NOT NULL,
                data TEXT NOT NULL,
                UNIQUE (game_id, name)
            );",
        )
        .map_err(error_message)?;
    }
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS archived_plugin_data (
            id TEXT PRIMARY KEY,
            game_id TEXT NOT NULL,
            archived_at INTEGER NOT NULL,
            reason TEXT NOT NULL,
            old_task_id TEXT,
            profiles_json TEXT NOT NULL,
            group_refs_json TEXT NOT NULL,
            workspace_json TEXT
        );",
    )
    .map_err(error_message)?;
    tx.commit().map_err(error_message)?;
    Ok(db)
}

fn data_version(db: &Connection) -> Result<u32> {
    db.pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(error_message)
}

// 旧版会改写已获准启动的路径，但看不到启动开关。仅在用户确认启用时保护数据库。
pub(super) fn require_launch_support(db: &Connection) -> Result<()> {
    if data_version(db)? < LAUNCH_DATA_VERSION {
        db.pragma_update(None, "user_version", LAUNCH_DATA_VERSION)
            .map_err(error_message)?;
    }
    Ok(())
}

// 写入后端偏好或旧表归档后升级至版本 6，防止旧版应用回写破坏新列与归档记录。
pub(super) fn require_lua_plugin_support(db: &Connection) -> Result<()> {
    if data_version(db)? < LUA_PLUGIN_DATA_VERSION {
        db.pragma_update(None, "user_version", LUA_PLUGIN_DATA_VERSION)
            .map_err(error_message)?;
    }
    Ok(())
}

pub(super) fn groups(db: &Connection) -> Result<Vec<Group>> {
    records(
        db,
        "SELECT data FROM groups WHERE json_extract(data, '$.mode') = 'live' ORDER BY rowid",
        [],
    )
}

pub(super) fn group(db: &Connection, id: &str) -> Result<Option<Group>> {
    optional_record(
        db,
        "SELECT data FROM groups WHERE id = ?1 AND json_extract(data, '$.mode') = 'live'",
        [id],
    )
}

pub(super) fn group_exists(db: &Connection, id: &str) -> Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM groups WHERE id = ?1)",
        [id],
        |row| row.get(0),
    )
    .map_err(error_message)
}

pub(super) fn groups_due(db: &Connection, time: &str, day: &str) -> Result<Vec<Group>> {
    records(
        db,
        "SELECT data FROM groups
         WHERE enabled = 1 AND start_time = ?1 AND json_extract(data, '$.mode') = 'live'
           AND NOT EXISTS (
             SELECT 1 FROM scheduled_days WHERE group_id = groups.id AND local_day = ?2
         )
         ORDER BY rowid",
        [time, day],
    )
}

pub(super) fn mark_scheduled(db: &Connection, id: &str, day: &str) -> Result<()> {
    db.execute(
        "INSERT INTO scheduled_days (group_id, local_day) VALUES (?1, ?2)",
        [id, day],
    )
    .map_err(error_message)?;
    Ok(())
}

pub(super) fn save_group(db: &Connection, group: &Group) -> Result<()> {
    let mut data = serde_json::to_value(group).map_err(error_message)?;
    retain_legacy_item_field(&mut data);
    // 阻止旧版应用重写它无法识别的真实组配置和多表规则。
    let minimum_version = if group.items.iter().any(|item| item.rules.is_some()) {
        MULTI_PROFILE_DATA_VERSION
    } else {
        2
    };
    if data_version(db)? < minimum_version {
        db.pragma_update(None, "user_version", minimum_version)
            .map_err(error_message)?;
    }
    db.execute(
        "INSERT INTO groups (id, enabled, start_time, data) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET
            enabled = excluded.enabled, start_time = excluded.start_time, data = excluded.data",
        params![group.id, group.enabled, group.time, data.to_string()],
    )
    .map_err(error_message)?;
    Ok(())
}

pub(super) fn delete_group(db: &Connection, id: &str) -> Result<bool> {
    db.execute(
        "DELETE FROM groups WHERE id = ?1 AND json_extract(data, '$.mode') = 'live'",
        [id],
    )
    .map(|changes| changes == 1)
    .map_err(error_message)
}

pub(super) fn profiles(db: &Connection) -> Result<Vec<Profile>> {
    records(db, "SELECT data FROM profiles ORDER BY rowid", [])
}

pub(super) fn profile(db: &Connection, id: &str) -> Result<Option<Profile>> {
    optional_record(db, "SELECT data FROM profiles WHERE id = ?1", [id])
}

pub(super) fn profile_name_taken(db: &Connection, profile: &Profile) -> Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM profiles WHERE game_id = ?1 AND name = ?2 AND id != ?3)",
        params![profile.game_id, profile.name, profile.id],
        |row| row.get(0),
    )
    .map_err(error_message)
}

pub(super) fn save_profile(db: &Connection, profile: &Profile) -> Result<()> {
    let data = serde_json::to_string(profile).map_err(error_message)?;
    db.execute(
        "INSERT INTO profiles (id, game_id, name, data) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET name = excluded.name, data = excluded.data",
        params![profile.id, profile.game_id, profile.name, data],
    )
    .map_err(error_message)?;
    // 存在任务表后阻止旧版覆盖引用，同时保留已启用的多表版本。
    if data_version(db)? < PROFILE_DATA_VERSION {
        db.pragma_update(None, "user_version", PROFILE_DATA_VERSION)
            .map_err(error_message)?;
    }
    Ok(())
}

pub(super) fn delete_profile(db: &Connection, id: &str) -> Result<bool> {
    db.execute("DELETE FROM profiles WHERE id = ?1", [id])
        .map(|changes| changes == 1)
        .map_err(error_message)
}

pub(super) fn has_active_run(db: &Connection, id: &str) -> Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs WHERE group_id = ?1 AND status IN ('queued', 'running')
            AND json_extract(data, '$.mode') = 'live' AND json_extract(data, '$.group.mode') = 'live')",
        [id],
        |row| row.get(0),
    )
    .map_err(error_message)
}

pub(super) fn insert_run(db: &Connection, run: &Run) -> Result<()> {
    // 手动调度可在没有多表定时组的旧库中创建同一游戏的多表快照。
    if run
        .group
        .items
        .windows(2)
        .any(|rows| rows[0].game_id == rows[1].game_id)
        && data_version(db)? < MULTI_PROFILE_DATA_VERSION
    {
        db.pragma_update(None, "user_version", MULTI_PROFILE_DATA_VERSION)
            .map_err(error_message)?;
    }
    let mut data = serde_json::to_value(run).map_err(error_message)?;
    retain_legacy_item_field(&mut data["group"]);
    db.execute(
        "INSERT INTO runs (id, group_id, status, data) VALUES (?1, ?2, ?3, ?4)",
        params![run.id, run.group.id, run.status.as_str(), data.to_string()],
    )
    .map_err(error_message)?;
    Ok(())
}

fn retain_legacy_item_field(group: &mut Value) {
    // 0.3.0 读取真实记录也要求此字段。它只用于旧版读取同一数据库。
    for item in group["items"].as_array_mut().unwrap() {
        item["outcome"] = Value::String("success".into());
    }
}

pub(super) fn update_run(db: &Connection, run: &Run) -> Result<()> {
    let attempts = serde_json::to_string(&run.attempts).map_err(error_message)?;
    // 已入队的任务组快照只在创建运行时写入，保留旧记录中的原始配置。
    db.execute(
        "UPDATE runs SET status = ?2, data = json_set(
            data, '$.status', ?2, '$.finishedAt', ?3, '$.attempts', json(?4)
         ) WHERE id = ?1",
        params![run.id, run.status.as_str(), run.finished_at, attempts],
    )
    .map_err(error_message)?;
    Ok(())
}

pub(super) fn run(db: &Connection, id: &str) -> Result<Option<Run>> {
    optional_record(
        db,
        "SELECT data FROM runs WHERE id = ?1 AND json_extract(data, '$.mode') = 'live'
            AND json_extract(data, '$.group.mode') = 'live'",
        [id],
    )
}

pub(super) fn archive_rehearsal_runs(db: &Connection, now: i64) -> Result<()> {
    // 保留旧快照和结果，只结束活跃状态以释放排队与运行的唯一索引。
    db.execute(
        "WITH archived AS (
            SELECT rowid, max(?1, coalesce(
                json_extract(data, '$.attempts[#-1].finishedAt'),
                json_extract(data, '$.attempts[#-1].startedAt'),
                json_extract(data, '$.createdAt'),
                ?1
            )) AS ended_at
            FROM runs
            WHERE status IN ('queued', 'running')
              AND (json_extract(data, '$.mode') IS NOT 'live'
                OR json_extract(data, '$.group.mode') IS NOT 'live')
         )
         UPDATE runs SET status = 'interrupted', data = json_set(
            CASE WHEN json_extract(data, '$.attempts[#-1].status') = 'running'
                THEN json_set(data, '$.attempts[#-1].status', 'interrupted',
                    '$.attempts[#-1].finishedAt', archived.ended_at)
                ELSE data END,
            '$.status', 'interrupted', '$.finishedAt', archived.ended_at
         )
         FROM archived WHERE runs.rowid = archived.rowid",
        [now],
    )
    .map_err(error_message)?;
    Ok(())
}

pub(super) fn active_runs(db: &Connection) -> Result<Vec<Run>> {
    records(
        db,
        "SELECT data FROM runs WHERE status IN ('queued', 'running')
            AND json_extract(data, '$.mode') = 'live' AND json_extract(data, '$.group.mode') = 'live'",
        [],
    )
}

pub(super) fn next_run(db: &Connection) -> Result<Option<Run>> {
    optional_record(
        db,
        "SELECT data FROM runs WHERE status IN ('queued', 'running')
         AND json_extract(data, '$.mode') = 'live' AND json_extract(data, '$.group.mode') = 'live'
         ORDER BY (status = 'running') DESC, rowid LIMIT 1",
        [],
    )
}

pub(super) fn recent_runs(db: &Connection) -> Result<Vec<Run>> {
    records(
        db,
        "WITH live_runs AS NOT MATERIALIZED (
            SELECT rowid, status, data FROM runs WHERE json_extract(data, '$.mode') = 'live'
            AND json_extract(data, '$.group.mode') = 'live'
         ), finished AS (
            SELECT rowid, data FROM live_runs WHERE status NOT IN ('queued', 'running')
            ORDER BY rowid DESC LIMIT 30
         )
         SELECT data FROM (
            SELECT rowid, data FROM live_runs WHERE status IN ('queued', 'running')
            UNION ALL SELECT rowid, data FROM finished
         ) ORDER BY rowid DESC",
        [],
    )
}

fn records<T: DeserializeOwned>(db: &Connection, sql: &str, params: impl Params) -> Result<Vec<T>> {
    let mut query = db.prepare_cached(sql).map_err(error_message)?;
    let rows = query
        .query_map(params, decode_record)
        .map_err(error_message)?;
    rows.collect::<rusqlite::Result<_>>().map_err(error_message)
}

fn optional_record<T: DeserializeOwned>(
    db: &Connection,
    sql: &str,
    params: impl Params,
) -> Result<Option<T>> {
    db.prepare_cached(sql)
        .map_err(error_message)?
        .query_row(params, decode_record)
        .optional()
        .map_err(error_message)
}

fn decode_record<T: DeserializeOwned>(row: &Row<'_>) -> rusqlite::Result<T> {
    let data: String = row.get(0)?;
    serde_json::from_str(&data)
        .map_err(|error| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error)))
}

fn item_is_incompatible_inline(item: &super::Item, game_id: &str, new_task_id: &str) -> bool {
    item.game_id == game_id
        && item.profile_id.is_none()
        && item.rules.is_none()
        && item.task_id.as_deref() != Some(new_task_id)
}

fn group_references_incompatible(
    group: &Group,
    game_id: &str,
    new_task_id: &str,
    old_ids: &HashSet<&str>,
) -> bool {
    group.items.iter().any(|item| {
        if item.game_id != game_id {
            return false;
        }
        if let Some(rules) = &item.rules {
            return rules
                .iter()
                .any(|rule| old_ids.contains(rule.profile_id.as_str()));
        }
        if let Some(pid) = item.profile_id.as_deref() {
            return old_ids.contains(pid)
                || item
                    .overrides
                    .values()
                    .any(|oid| old_ids.contains(oid.as_str()));
        }
        item_is_incompatible_inline(item, game_id, new_task_id)
    })
}

pub(super) fn inspect_install_impact(
    db: &Connection,
    game_id: &str,
    new_task_id: &str,
) -> Result<InstallImpact> {
    let all_profiles = profiles(db)?;
    let old_profiles: Vec<&Profile> = all_profiles
        .iter()
        .filter(|p| p.game_id == game_id && p.task_id != new_task_id)
        .collect();
    let old_ids: HashSet<&str> = old_profiles.iter().map(|p| p.id.as_str()).collect();
    let affected_groups: Vec<String> = groups(db)?
        .into_iter()
        .filter(|g| group_references_incompatible(g, game_id, new_task_id, &old_ids))
        .map(|g| g.name)
        .collect();
    Ok(InstallImpact {
        incompatible_profiles: old_profiles.into_iter().map(|p| p.name.clone()).collect(),
        affected_groups,
    })
}

/// 游戏无关的旧表原子归档：备份并清理 `task_id != new_task_id` 的任务表、调度引用和工作区，
/// 同时完整保留历史 `runs`、`game_installations.path` 与 `launch_on_demand`。
pub(super) fn archive_incompatible_plugin_data(
    tx: &Connection,
    game_id: &str,
    new_task_id: &str,
    reason: &str,
    now: i64,
) -> Result<Option<ArchivedPluginData>> {
    let all_profiles = profiles(tx)?;
    let old_profiles: Vec<Profile> = all_profiles
        .into_iter()
        .filter(|p| p.game_id == game_id && p.task_id != new_task_id)
        .collect();
    let old_ids: HashSet<String> = old_profiles.iter().map(|p| p.id.clone()).collect();
    let old_id_refs: HashSet<&str> = old_ids.iter().map(String::as_str).collect();

    let mut group_refs = Vec::new();
    let all_groups = groups(tx)?;
    let mut updated_groups = Vec::new();
    let mut inline_old_task_id: Option<String> = None;

    for mut group in all_groups {
        if !group_references_incompatible(&group, game_id, new_task_id, &old_id_refs) {
            continue;
        }
        let original_enabled = group.enabled;
        let affected_items: Vec<super::Item> = group
            .items
            .iter()
            .filter(|item| item.game_id == game_id)
            .cloned()
            .collect();
        for item in &affected_items {
            if inline_old_task_id.is_none() && item_is_incompatible_inline(item, game_id, new_task_id) {
                inline_old_task_id = item.task_id.clone();
            }
        }
        group_refs.push(json!({
            "groupId": group.id,
            "groupName": group.name,
            "wasEnabled": original_enabled,
            "items": affected_items,
        }));

        group.items.retain_mut(|item| {
            if item.game_id != game_id {
                return true;
            }
            if let Some(rules) = &mut item.rules {
                rules.retain(|rule| !old_ids.contains(&rule.profile_id));
                return !rules.is_empty();
            }
            if let Some(pid) = item.profile_id.as_deref() {
                item.overrides.retain(|_, oid| !old_ids.contains(oid));
                return !old_ids.contains(pid);
            }
            !item_is_incompatible_inline(item, game_id, new_task_id)
        });

        let has_effective = group
            .items
            .iter()
            .any(|item| !item.rules.as_ref().is_some_and(Vec::is_empty));
        if original_enabled && !has_effective {
            group.enabled = false;
        }
        updated_groups.push(group);
    }

    if old_profiles.is_empty() && group_refs.is_empty() {
        return Ok(None);
    }

    let workspace_json = if tx
        .table_exists(None, "plugin_workspaces")
        .map_err(error_message)?
    {
        let existing: Option<String> = tx
            .query_row(
                "SELECT data FROM plugin_workspaces WHERE game_id = ?1",
                [game_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(error_message)?;
        tx.execute("DELETE FROM plugin_workspaces WHERE game_id = ?1", [game_id])
            .map_err(error_message)?;
        existing
    } else {
        None
    };

    for group in &updated_groups {
        save_group(tx, group)?;
    }
    for profile in &old_profiles {
        delete_profile(tx, &profile.id)?;
    }

    if tx
        .table_exists(None, "game_installations")
        .map_err(error_message)?
    {
        tx.execute(
            "UPDATE game_installations SET profile_order = '[]' WHERE game_id = ?1",
            [game_id],
        )
        .map_err(error_message)?;
    }

    let old_task_id = old_profiles
        .first()
        .map(|p| p.task_id.clone())
        .or(inline_old_task_id);
    let record = ArchivedPluginData {
        id: Uuid::new_v4().to_string(),
        game_id: game_id.to_owned(),
        archived_at: now,
        reason: reason.to_owned(),
        old_task_id,
        profiles_json: serde_json::to_string(&old_profiles).map_err(error_message)?,
        group_refs_json: serde_json::to_string(&group_refs).map_err(error_message)?,
        workspace_json,
    };

    require_lua_plugin_support(tx)?;
    tx.execute(
        "INSERT INTO archived_plugin_data
            (id, game_id, archived_at, reason, old_task_id, profiles_json, group_refs_json, workspace_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            record.id,
            record.game_id,
            record.archived_at,
            record.reason,
            record.old_task_id,
            record.profiles_json,
            record.group_refs_json,
            record.workspace_json,
        ],
    )
    .map_err(error_message)?;

    Ok(Some(record))
}

fn task_entry_is_valid(entry: &Value, valid_subtask_ids: &HashSet<&str>) -> bool {
    if let Some(id) = entry.as_str() {
        valid_subtask_ids.contains(id)
    } else if let Some(id) = entry.get("taskId").and_then(Value::as_str) {
        valid_subtask_ids.contains(id)
    } else {
        true
    }
}

/// 从任务配置的 `tasks` 数组中剥离不在 `valid_subtask_ids` 内的弃用子任务。
/// 返回 `(被移除条目数, 剩余条目数)`；若 `tasks` 不是数组则返回 `(0, None)`。
pub(crate) fn strip_deprecated_tasks(
    config: &mut Value,
    valid_subtask_ids: &HashSet<&str>,
) -> (usize, Option<usize>) {
    let Some(tasks) = config.get_mut("tasks").and_then(Value::as_array_mut) else {
        return (0, None);
    };
    let before = tasks.len();
    tasks.retain(|entry| task_entry_is_valid(entry, valid_subtask_ids));
    let remaining = tasks.len();
    (before - remaining, Some(remaining))
}

/// 游戏无关的弃用子任务清理：从指定游戏与入口任务表的 `config.tasks` 中移除已弃用子任务，
/// 删除清空的任务表并同步清理 `profile_order` 与调度组引用，完整保留历史 `runs` 与 `game_installations.path`。
pub(crate) fn prune_deprecated_tasks(
    tx: &Connection,
    game_id: &str,
    entry_task_id: &str,
    valid_subtask_ids: &HashSet<&str>,
) -> Result<usize> {
    if valid_subtask_ids.is_empty() {
        return Ok(0);
    }

    let mut affected = 0usize;
    let mut removed_profile_ids = HashSet::new();

    for mut profile in profiles(tx)? {
        if profile.game_id != game_id || profile.task_id != entry_task_id {
            continue;
        }
        let (removed, remaining) = strip_deprecated_tasks(&mut profile.config, valid_subtask_ids);
        if removed == 0 {
            continue;
        }
        affected += 1;
        if remaining == Some(0) {
            removed_profile_ids.insert(profile.id);
        } else {
            save_profile(tx, &profile)?;
        }
    }

    if !removed_profile_ids.is_empty() {
        for profile_id in &removed_profile_ids {
            delete_profile(tx, profile_id)?;
        }
        if tx
            .table_exists(None, "game_installations")
            .map_err(error_message)?
        {
            if let Some(raw_order) = tx
                .query_row(
                    "SELECT profile_order FROM game_installations WHERE game_id = ?1",
                    [game_id],
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .map_err(error_message)?
            {
                if let Ok(mut order) = serde_json::from_str::<Vec<String>>(&raw_order) {
                    let before = order.len();
                    order.retain(|id| !removed_profile_ids.contains(id));
                    if order.len() != before {
                        let updated = serde_json::to_string(&order).map_err(error_message)?;
                        tx.execute(
                            "UPDATE game_installations SET profile_order = ?2 WHERE game_id = ?1",
                            params![game_id, updated],
                        )
                        .map_err(error_message)?;
                    }
                }
            }
        }
    }

    for mut group in groups(tx)? {
        let original_enabled = group.enabled;
        let mut changed = false;
        group.items.retain_mut(|item| {
            if item.game_id != game_id {
                return true;
            }
            if let Some(rules) = &mut item.rules {
                let before = rules.len();
                rules.retain(|rule| !removed_profile_ids.contains(&rule.profile_id));
                if rules.len() != before {
                    changed = true;
                }
                return !rules.is_empty();
            }
            if let Some(pid) = item.profile_id.as_deref() {
                let before_overrides = item.overrides.len();
                item.overrides.retain(|_, oid| !removed_profile_ids.contains(oid));
                if item.overrides.len() != before_overrides {
                    changed = true;
                }
                if removed_profile_ids.contains(pid) {
                    changed = true;
                    return false;
                }
                return true;
            }
            if item.task_id.as_deref() == Some(entry_task_id) {
                let (removed, remaining) =
                    strip_deprecated_tasks(&mut item.config, valid_subtask_ids);
                if removed > 0 {
                    changed = true;
                    affected += 1;
                    if remaining == Some(0) {
                        return false;
                    }
                }
            }
            true
        });

        if changed {
            let has_effective = group
                .items
                .iter()
                .any(|item| !item.rules.as_ref().is_some_and(Vec::is_empty));
            if original_enabled && !has_effective {
                group.enabled = false;
            }
            save_group(tx, &group)?;
        }
    }

    Ok(affected)
}

pub(super) fn archived_plugin_data(
    db: &Connection,
    game_id: Option<&str>,
) -> Result<Vec<ArchivedPluginData>> {
    let map_row = |row: &Row<'_>| -> rusqlite::Result<ArchivedPluginData> {
        Ok(ArchivedPluginData {
            id: row.get(0)?,
            game_id: row.get(1)?,
            archived_at: row.get(2)?,
            reason: row.get(3)?,
            old_task_id: row.get(4)?,
            profiles_json: row.get(5)?,
            group_refs_json: row.get(6)?,
            workspace_json: row.get(7)?,
        })
    };
    if let Some(id) = game_id {
        let mut stmt = db
            .prepare_cached(
                "SELECT id, game_id, archived_at, reason, old_task_id, profiles_json, group_refs_json, workspace_json
                 FROM archived_plugin_data WHERE game_id = ?1 ORDER BY archived_at DESC, rowid DESC",
            )
            .map_err(error_message)?;
        let rows = stmt.query_map([id], map_row).map_err(error_message)?;
        rows.collect::<rusqlite::Result<_>>().map_err(error_message)
    } else {
        let mut stmt = db
            .prepare_cached(
                "SELECT id, game_id, archived_at, reason, old_task_id, profiles_json, group_refs_json, workspace_json
                 FROM archived_plugin_data ORDER BY archived_at DESC, rowid DESC",
            )
            .map_err(error_message)?;
        let rows = stmt.query_map([], map_row).map_err(error_message)?;
        rows.collect::<rusqlite::Result<_>>().map_err(error_message)
    }
}
