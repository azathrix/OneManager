//! 插件隔离的 SQLite KV 存储（每插件独立 `kv.sqlite3`）。

use crate::{
    error::{EngineError, EngineResult},
    frame::now_ms,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;
use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
};

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS kv (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
"#;

/// 插件本地键值存储，值以 JSON 文本形式持久化。
#[derive(Clone)]
pub struct PluginStorage {
    conn: Arc<Mutex<Connection>>,
}

impl PluginStorage {
    /// 打开指定数据库文件，不存在时自动创建父目录与表结构。
    pub fn open(path: &Path) -> EngineResult<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| EngineError::failed(format!("无法创建存储目录：{e}")))?;
            }
        }
        let conn = Connection::open(path)
            .map_err(|e| EngineError::failed(format!("无法打开插件存储：{e}")))?;
        Self::init(conn)
    }

    /// 在插件数据目录下打开默认 `kv.sqlite3`。
    pub fn open_in_dir(data_dir: &Path) -> EngineResult<Self> {
        Self::open(&data_dir.join("kv.sqlite3"))
    }

    /// 内存存储，供测试或未配置数据目录时使用。
    pub fn in_memory() -> EngineResult<Self> {
        let conn = Connection::open_in_memory()
            .map_err(|e| EngineError::failed(format!("无法创建内存存储：{e}")))?;
        Self::init(conn)
    }

    fn init(conn: Connection) -> EngineResult<Self> {
        conn.pragma_update(None, "journal_mode", "WAL").ok();
        conn.execute_batch(SCHEMA_SQL)
            .map_err(|e| EngineError::failed(format!("初始化插件存储表失败：{e}")))?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub fn get(&self, key: &str) -> EngineResult<Option<Value>> {
        validate_key(key)?;
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let raw: Option<String> = conn
            .query_row("SELECT value FROM kv WHERE key = ?1", params![key], |row| {
                row.get(0)
            })
            .optional()
            .map_err(|e| EngineError::failed(format!("读取存储键失败：{e}")))?;
        match raw {
            Some(text) => serde_json::from_str(&text)
                .map(Some)
                .map_err(|e| EngineError::failed(format!("解析存储值失败：{e}"))),
            None => Ok(None),
        }
    }

    pub fn set(&self, key: &str, value: &Value) -> EngineResult<()> {
        validate_key(key)?;
        let text = serde_json::to_string(value)
            .map_err(|e| EngineError::validation(format!("存储值无法序列化为 JSON：{e}")))?;
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO kv (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, text, now_ms() as i64],
        )
        .map_err(|e| EngineError::failed(format!("写入存储键失败：{e}")))?;
        Ok(())
    }

    pub fn delete(&self, key: &str) -> EngineResult<bool> {
        validate_key(key)?;
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let rows = conn
            .execute("DELETE FROM kv WHERE key = ?1", params![key])
            .map_err(|e| EngineError::failed(format!("删除存储键失败：{e}")))?;
        Ok(rows > 0)
    }

    pub fn keys(&self, prefix: Option<&str>) -> EngineResult<Vec<String>> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut keys = Vec::new();
        match prefix {
            Some(p) if !p.is_empty() => {
                // 使用 ESCAPE 防止前缀中的 % / _ 被当作通配符。
                let escaped = p
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_");
                let pattern = format!("{escaped}%");
                let mut stmt = conn
                    .prepare("SELECT key FROM kv WHERE key LIKE ?1 ESCAPE '\\' ORDER BY key")
                    .map_err(|e| EngineError::failed(format!("查询存储键失败：{e}")))?;
                let rows = stmt
                    .query_map(params![pattern], |row| row.get::<_, String>(0))
                    .map_err(|e| EngineError::failed(format!("读取存储键列表失败：{e}")))?;
                for row in rows {
                    keys.push(
                        row.map_err(|e| EngineError::failed(format!("读取存储键失败：{e}")))?,
                    );
                }
            }
            _ => {
                let mut stmt = conn
                    .prepare("SELECT key FROM kv ORDER BY key")
                    .map_err(|e| EngineError::failed(format!("查询存储键失败：{e}")))?;
                let rows = stmt
                    .query_map([], |row| row.get::<_, String>(0))
                    .map_err(|e| EngineError::failed(format!("读取存储键列表失败：{e}")))?;
                for row in rows {
                    keys.push(
                        row.map_err(|e| EngineError::failed(format!("读取存储键失败：{e}")))?,
                    );
                }
            }
        }
        Ok(keys)
    }
}

fn validate_key(key: &str) -> EngineResult<()> {
    if key.is_empty() || key.len() > 256 {
        return Err(EngineError::validation("存储键长度须在 1 至 256 字节之间"));
    }
    Ok(())
}
