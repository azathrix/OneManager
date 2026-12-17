use chrono::{Local, NaiveDate};
use rusqlite::{params, Connection, TransactionBehavior};
use std::path::PathBuf;

// Local single-account budget. Reserve before sending input so a crash cannot restore credit.
pub(super) struct Budget {
    db: Connection,
    day: NaiveDate,
    cap: u16,
}

fn today() -> NaiveDate {
    (Local::now().naive_local() - chrono::Duration::hours(4)).date()
}

impl Budget {
    pub(super) fn open(cap: u16) -> Result<Self, String> {
        let base =
            PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("无法定位本地培养记录目录。")?);
        if !base.is_absolute() {
            return Err("培养记录目录无效。".into());
        }
        let dir = base.join("OneManager").join("wuthering-waves");
        std::fs::create_dir_all(&dir).map_err(|_| "无法创建本地培养记录目录。")?;
        let db =
            Connection::open(dir.join("cultivation.sqlite3")).map_err(|_| "无法打开培养记录。")?;
        Self::new(db, today(), cap)
    }

    fn new(db: Connection, day: NaiveDate, cap: u16) -> Result<Self, String> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS charges(
            id INTEGER PRIMARY KEY, day TEXT NOT NULL, amount INTEGER NOT NULL CHECK(amount>0), confirmed INTEGER NOT NULL DEFAULT 0
        );").map_err(|_|"无法初始化培养记录。")?;
        Ok(Self { db, day, cap })
    }

    fn balance(db: &Connection, day: NaiveDate, cap: u16) -> Result<u16, String> {
        let (used,pending):(u16,u32)=db.query_row("SELECT COALESCE(SUM(amount),0),COALESCE(SUM(confirmed=0),0) FROM charges WHERE day=?1",[day.to_string()],|row|Ok((row.get(0)?,row.get(1)?))).map_err(|_|"无法读取今日培养消耗。")?;
        if pending != 0 {
            return Err(
                "今日培养存在未确认的扣费，已停止共用预算的任务。请核对游戏内库存。".into(),
            );
        }
        Ok(cap.saturating_sub(used))
    }

    pub(super) fn remaining(&self) -> Result<u16, String> {
        Self::balance(&self.db, self.day, self.cap)
    }

    pub(super) fn reserve(&self, amount: u16) -> Result<i64, String> {
        self.reserve_on(today(), amount)
    }

    fn reserve_on(&self, day: NaiveDate, amount: u16) -> Result<i64, String> {
        if self.day != day {
            return Err("已跨过本地 04:00，请重新读取培养进度。".into());
        }
        let tx = rusqlite::Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)
            .map_err(|_| "培养记录忙，请稍后重试。")?;
        if Self::balance(&tx, day, self.cap)? < amount {
            return Err("今日共用培养预算不足，未领取。".into());
        }
        tx.execute(
            "INSERT INTO charges(day,amount) VALUES(?1,?2)",
            params![day.to_string(), amount],
        )
        .map_err(|_| "无法预记培养消耗。")?;
        let id = tx.last_insert_rowid();
        tx.commit().map_err(|_| "无法保存培养消耗。")?;
        Ok(id)
    }

    pub(super) fn confirm(&self, id: i64) -> Result<(), String> {
        let updated = self
            .db
            .execute(
                "UPDATE charges SET confirmed=1 WHERE day=?1 AND id=?2 AND confirmed=0",
                params![self.day.to_string(), id],
            )
            .map_err(|_| "无法保存领取结果。")?;
        if updated != 1 {
            return Err("找不到本次培养预记。".into());
        }
        Ok(())
    }
}

#[test]
fn budget_survives_worker_handoff_and_blocks_unconfirmed_charges() {
    let day = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap();
    let tomorrow = day.succ_opt().unwrap();
    let first = Budget::new(Connection::open_in_memory().unwrap(), day, 100).unwrap();
    let id = first.reserve_on(day, 60).unwrap();
    assert!(first.reserve_on(day, 40).is_err());
    first.confirm(id).unwrap();
    assert!(first.confirm(id).is_err());
    let next = Budget::new(first.db, day, 100).unwrap();
    assert_eq!(next.remaining().unwrap(), 40);
    assert!(next.reserve_on(day, 60).is_err());
    assert!(next.reserve_on(tomorrow, 40).is_err());
    next.reserve_on(day, 40).unwrap();
    let restarted = Budget::new(next.db, day, 100).unwrap();
    assert!(restarted.remaining().is_err());
    let fresh = Budget::new(restarted.db, tomorrow, 100).unwrap();
    assert_eq!(fresh.remaining().unwrap(), 100);
}
