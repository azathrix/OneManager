use std::path::Path;

use rusqlite::{
    params, types::Type, Connection, OptionalExtension, Params, Row, TransactionBehavior,
};
use serde::de::DeserializeOwned;

use super::{error_message, Group, Result, Run};

const STARTER: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/starter.json"));

pub(super) fn open(path: &Path) -> Result<Connection> {
    let mut db = Connection::open(path).map_err(error_message)?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error_message)?;
    let version: u32 = tx
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(error_message)?;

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
            let starter: Group = serde_json::from_str(STARTER).map_err(error_message)?;
            starter.validate()?;
            save_group(&tx, &starter)?;
            tx.pragma_update(None, "user_version", 1)
                .map_err(error_message)?;
        }
        1 => {}
        _ => return Err(format!("数据版本 {version} 不受此应用版本支持。")),
    }
    tx.commit().map_err(error_message)?;
    Ok(db)
}

pub(super) fn groups(db: &Connection) -> Result<Vec<Group>> {
    records(db, "SELECT data FROM groups ORDER BY rowid", [])
}

pub(super) fn group(db: &Connection, id: &str) -> Result<Option<Group>> {
    optional_record(db, "SELECT data FROM groups WHERE id = ?1", [id])
}

pub(super) fn groups_due(db: &Connection, time: &str, day: &str) -> Result<Vec<Group>> {
    records(
        db,
        "SELECT data FROM groups
         WHERE enabled = 1 AND start_time = ?1 AND NOT EXISTS (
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
    let data = serde_json::to_string(group).map_err(error_message)?;
    db.execute(
        "INSERT INTO groups (id, enabled, start_time, data) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET
            enabled = excluded.enabled, start_time = excluded.start_time, data = excluded.data",
        params![group.id, group.enabled, group.time, data],
    )
    .map_err(error_message)?;
    Ok(())
}

pub(super) fn delete_group(db: &Connection, id: &str) -> Result<bool> {
    db.execute("DELETE FROM groups WHERE id = ?1", [id])
        .map(|changes| changes == 1)
        .map_err(error_message)
}

pub(super) fn has_active_run(db: &Connection, id: &str) -> Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs WHERE group_id = ?1 AND status IN ('queued', 'running'))",
        [id],
        |row| row.get(0),
    )
    .map_err(error_message)
}

pub(super) fn insert_run(db: &Connection, run: &Run) -> Result<()> {
    let data = serde_json::to_string(run).map_err(error_message)?;
    db.execute(
        "INSERT INTO runs (id, group_id, status, data) VALUES (?1, ?2, ?3, ?4)",
        params![run.id, run.group.id, run.status.as_str(), data],
    )
    .map_err(error_message)?;
    Ok(())
}

pub(super) fn update_run(db: &Connection, run: &Run) -> Result<()> {
    let data = serde_json::to_string(run).map_err(error_message)?;
    db.execute(
        "UPDATE runs SET status = ?2, data = ?3 WHERE id = ?1",
        params![run.id, run.status.as_str(), data],
    )
    .map_err(error_message)?;
    Ok(())
}

pub(super) fn run(db: &Connection, id: &str) -> Result<Option<Run>> {
    optional_record(db, "SELECT data FROM runs WHERE id = ?1", [id])
}

pub(super) fn active_runs(db: &Connection) -> Result<Vec<Run>> {
    records(
        db,
        "SELECT data FROM runs WHERE status IN ('queued', 'running')",
        [],
    )
}

pub(super) fn next_run(db: &Connection) -> Result<Option<Run>> {
    optional_record(
        db,
        "SELECT data FROM runs WHERE status IN ('queued', 'running')
         ORDER BY (status = 'running') DESC, rowid LIMIT 1",
        [],
    )
}

pub(super) fn recent_runs(db: &Connection) -> Result<Vec<Run>> {
    records(
        db,
        "WITH finished AS (
            SELECT rowid, data FROM runs WHERE status NOT IN ('queued', 'running')
            ORDER BY rowid DESC LIMIT 30
         )
         SELECT data FROM (
            SELECT rowid, data FROM runs WHERE status IN ('queued', 'running')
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
