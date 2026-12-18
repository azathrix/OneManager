use super::{error_message, store, Group, Profile, Result, Scheduler};
pub(crate) use super::store::strip_deprecated_tasks;
use om_engine::{capture::CAPTURE_IDS, input::INPUT_IDS};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameSettings {
    pub(crate) game_id: String,
    game_path: String,
    launch_on_demand: bool,
    paths: Vec<String>,
    profile_order: Vec<String>,
    workspace: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    capture_backend: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    input_backend: Option<String>,
}

fn normalize_backend(value: Option<&str>, allowed: &[&str], label: &str) -> Result<Option<String>> {
    let Some(trimmed) = value.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if !allowed.contains(&trimmed) {
        return Err(format!("不支持的{label}：{trimmed}。"));
    }
    Ok(Some(trimmed.to_owned()))
}

pub(super) fn backend_prefs(
    db: &Connection,
    game_id: &str,
) -> Result<(Option<String>, Option<String>)> {
    #[cfg(test)]
    if !db
        .table_exists(None, "game_installations")
        .map_err(error_message)?
    {
        return Ok((None, None));
    }
    Ok(db
        .query_row(
            "SELECT capture_backend, input_backend FROM game_installations WHERE game_id=?1",
            [game_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(error_message)?
        .unwrap_or((None, None)))
}

fn check_path(path: &str) -> Result<()> {
    if path.chars().any(char::is_control) || path.len() > 1024 {
        return Err("客户端路径格式无效。".into());
    }
    Ok(())
}

fn path_of(config: &Value) -> &str {
    config["gamePath"].as_str().unwrap_or_default()
}

fn configured_paths<'a>(
    profiles: &'a [Profile],
    groups: &'a [Group],
) -> BTreeMap<&'a str, BTreeSet<&'a str>> {
    let from_profiles = profiles.iter().map(|p| (&p.game_id, &p.config));
    // 有独立任务表的旧分组只缓存表配置。内联旧组拥有自己的路径。
    let from_groups = groups
        .iter()
        .flat_map(|g| &g.items)
        .filter(|i| i.profile_id.is_none() && i.rules.is_none())
        .map(|i| (&i.game_id, &i.config));
    let mut paths = BTreeMap::<_, BTreeSet<_>>::new();
    for (game_id, config) in from_profiles.chain(from_groups) {
        paths
            .entry(game_id.as_str())
            .or_default()
            .insert(path_of(config));
    }
    paths
}

fn set_path(config: &mut Value, path: &str) -> Result<()> {
    let params = config
        .as_object_mut()
        .ok_or_else(|| "旧任务表配置格式无效，未更改游戏路径。".to_owned())?;
    params.insert("gamePath".into(), path.into());
    Ok(())
}

fn enabled_path(db: &Connection, game_id: &str) -> Result<Option<String>> {
    db.query_row(
        "SELECT path FROM game_installations WHERE game_id = ?1 AND enabled = 1",
        [game_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(error_message)?
    .ok_or_else(|| "请先在游戏中心安装或启用该游戏插件。".to_string())
}

pub(super) fn launch_setting(db: &Connection, game_id: &str) -> Result<bool> {
    // 独立调度器测试使用注入的内存插件。
    #[cfg(test)]
    if !db
        .table_exists(None, "game_installations")
        .map_err(error_message)?
    {
        return Ok(false);
    }
    db.query_row(
        "SELECT launch_on_demand FROM game_installations WHERE game_id=?1 AND enabled=1",
        [game_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(error_message)?
    .ok_or_else(|| "请先在游戏中心安装或启用该游戏插件。".into())
}

pub(super) fn validate_installation(db: &Connection, profile: &Profile) -> Result<()> {
    #[cfg(test)]
    if !db
        .table_exists(None, "game_installations")
        .map_err(error_message)?
    {
        return Ok(());
    }
    let path = enabled_path(db, &profile.game_id)?;
    let current = path_of(&profile.config);
    if let Some(path) = path {
        if path != current {
            return Err("游戏路径已变更，请重新打开任务表。".into());
        }
    } else if store::profile(db, &profile.id)?.is_none_or(|old| path_of(&old.config) != current) {
        return Err("旧任务表使用不同客户端，请先到游戏设置中统一路径。".into());
    }
    Ok(())
}

impl Scheduler {
    pub fn diagnostic_path(&self, id: &str) -> Result<String> {
        if self.live_worker.is_some() || !store::active_runs(&self.db)?.is_empty() {
            return Err("请等待本轮任务结束后再诊断。".into());
        }
        enabled_path(&self.db, id)?
            .filter(|path| !path.trim().is_empty())
            .ok_or_else(|| "请先在游戏设置中保存唯一的客户端路径。".into())
    }

    pub fn diagnostic_info(
        &self,
        id: &str,
    ) -> Result<(String, Option<String>, Option<String>, Option<Value>)> {
        let path = self.diagnostic_path(id)?;
        let (capture_backend, input_backend) = backend_prefs(&self.db, id)?;
        let workspace = super::profiles::workspace(&self.db, id)?;
        Ok((path, capture_backend, input_backend, workspace))
    }

    pub(super) fn initialize_games(&mut self) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS plugin_workspaces (
                game_id TEXT PRIMARY KEY, data TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS game_installations (
                game_id TEXT PRIMARY KEY, enabled INTEGER NOT NULL,
                path TEXT, profile_order TEXT NOT NULL DEFAULT '[]',
                launch_on_demand INTEGER NOT NULL DEFAULT 0,
                capture_backend TEXT,
                input_backend TEXT
            );",
        )
        .map_err(error_message)?;
        for (column, definition) in [
            ("launch_on_demand", "INTEGER NOT NULL DEFAULT 0"),
            ("capture_backend", "TEXT"),
            ("input_backend", "TEXT"),
        ] {
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM pragma_table_info('game_installations') WHERE name=?1)",
                    [column],
                    |row| row.get(0),
                )
                .map_err(error_message)?;
            if !exists {
                tx.execute_batch(&format!(
                    "ALTER TABLE game_installations ADD COLUMN {column} {definition};"
                ))
                .map_err(error_message)?;
            }
        }
        // NULL 表示旧任务表路径冲突，保持原映射直到用户显式选择。停用的记录不能因重启而重新启用。
        let profiles = store::profiles(&tx)?;
        let groups = store::groups(&tx)?;
        for (game_id, paths) in configured_paths(&profiles, &groups) {
            let path = if paths.len() == 1 {
                paths.first().copied()
            } else {
                None
            };
            tx.execute(
                "INSERT INTO game_installations(game_id,enabled,path) VALUES (?1,1,?2)
                 ON CONFLICT(game_id) DO NOTHING",
                params![game_id, path],
            )
            .map_err(error_message)?;
        }
        tx.commit().map_err(error_message)
    }

    pub fn game_settings(&self) -> Result<Vec<GameSettings>> {
        let profiles = store::profiles(&self.db)?;
        let groups = store::groups(&self.db)?;
        let mut configured = configured_paths(&profiles, &groups);
        let mut query = self.db.prepare(
            "SELECT game_id,path,profile_order,launch_on_demand,capture_backend,input_backend FROM game_installations WHERE enabled=1 ORDER BY rowid",
        ).map_err(error_message)?;
        let rows = query
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, bool>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                ))
            })
            .map_err(error_message)?;
        let mut settings = Vec::new();
        for row in rows {
            let (game_id, path, order, launch_on_demand, capture_backend, input_backend) =
                row.map_err(error_message)?;
            let mut profile_order: Vec<String> =
                serde_json::from_str(&order).map_err(error_message)?;
            let game_profiles = profiles
                .iter()
                .filter(|p| p.game_id == game_id)
                .collect::<Vec<_>>();
            profile_order.retain(|id| game_profiles.iter().any(|p| &p.id == id));
            for p in &game_profiles {
                if !profile_order.contains(&p.id) {
                    profile_order.push(p.id.clone());
                }
            }
            let paths = if path.is_none() {
                configured
                    .remove(game_id.as_str())
                    .unwrap_or_default()
                    .into_iter()
                    .map(str::to_owned)
                    .collect()
            } else {
                Vec::new()
            };
            settings.push(GameSettings {
                workspace: super::profiles::workspace(&self.db, &game_id)?,
                game_id,
                launch_on_demand,
                game_path: path.unwrap_or_default(),
                paths,
                profile_order,
                capture_backend,
                input_backend,
            });
        }
        Ok(settings)
    }

    pub fn inspect_install_impact(
        &self,
        game_id: &str,
        new_task_id: &str,
    ) -> Result<store::InstallImpact> {
        store::inspect_install_impact(&self.db, game_id, new_task_id)
    }

    pub fn archived_plugin_data(
        &self,
        game_id: Option<&str>,
    ) -> Result<Vec<store::ArchivedPluginData>> {
        store::archived_plugin_data(&self.db, game_id)
    }

    pub(crate) fn plugin_requirements(&self, id: &str) -> Result<(bool, Vec<super::Item>)> {
        if self.live_worker.is_some() || !store::active_runs(&self.db)?.is_empty() {
            return Err("运行中或排队时不能安装或升级插件。".into());
        }
        let auto = self
            .db
            .query_row(
                "SELECT launch_on_demand FROM game_installations WHERE game_id=?1",
                [id],
                |row| row.get(0),
            )
            .optional()
            .map_err(error_message)?
            .unwrap_or(false);
        let mut items: Vec<_> = store::profiles(&self.db)?
            .iter()
            .filter(|p| p.game_id == id)
            .map(Profile::to_item)
            .collect();
        items.extend(
            store::groups(&self.db)?
                .into_iter()
                .flat_map(|g| g.items)
                .filter(|i| i.game_id == id && i.profile_id.is_none() && i.rules.is_none()),
        );
        Ok((auto, items))
    }

    pub fn install_game(&self, id: &str, path: &str) -> Result<()> {
        self.install_game_with_archive(
            id,
            path,
            None,
            None,
            false,
            "",
            chrono::Utc::now().timestamp_millis(),
        )
    }

    pub fn install_game_with_archive(
        &self,
        id: &str,
        path: &str,
        new_task_id: Option<&str>,
        valid_subtask_ids: Option<&HashSet<&str>>,
        confirm_archive: bool,
        reason: &str,
        now: i64,
    ) -> Result<()> {
        if !crate::plugins::is_available(id) {
            return Err("当前版本尚未提供该插件。".into());
        }
        check_path(path)?;
        if self.live_worker.is_some() || !store::active_runs(&self.db)?.is_empty() {
            return Err("运行中或排队时不能安装或升级插件。".into());
        }
        let tx = self.db.unchecked_transaction().map_err(error_message)?;
        if let Some(task_id) = new_task_id {
            let impact = store::inspect_install_impact(&tx, id, task_id)?;
            if !impact.incompatible_profiles.is_empty() || !impact.affected_groups.is_empty() {
                if !confirm_archive {
                    return Err("新版本与现有任务表不兼容，请确认归档旧任务表后再安装。".into());
                }
                store::archive_incompatible_plugin_data(&tx, id, task_id, reason, now)?;
            }
            if let Some(valid_ids) = valid_subtask_ids {
                store::prune_deprecated_tasks(&tx, id, task_id, valid_ids)?;
            }
        }
        let auto = crate::plugins::can_launch(id);
        tx.execute(
            "INSERT INTO game_installations(game_id,enabled,path,launch_on_demand) VALUES (?1,1,?2,?3)
             ON CONFLICT(game_id) DO UPDATE SET enabled=1",
            params![id, path, auto],
        )
        .map_err(error_message)?;
        if launch_setting(&tx, id)? {
            store::require_launch_support(&tx)?;
        }
        tx.commit().map_err(error_message)
    }

    pub fn disable_game(&mut self, id: &str) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        let uses = |g: &super::Group| g.items.iter().any(|i| i.game_id == id);
        if store::groups(&tx)?.iter().any(|g| g.enabled && uses(g))
            || store::active_runs(&tx)?.iter().any(|r| uses(&r.group))
        {
            return Err("请先关闭关联调度表的定时，并等待已排队或运行中的任务结束。".into());
        }
        tx.execute(
            "UPDATE game_installations SET enabled=0 WHERE game_id=?1",
            [id],
        )
        .map_err(error_message)?;
        tx.commit().map_err(error_message)
    }

    pub fn order_profiles(&mut self, id: &str, order: &[String]) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        enabled_path(&tx, id)?;
        let current = store::profiles(&tx)?
            .into_iter()
            .filter(|p| p.game_id == id)
            .map(|p| p.id)
            .collect::<HashSet<_>>();
        if order.len() != current.len() || order.iter().cloned().collect::<HashSet<_>>() != current
        {
            return Err("任务表列表已变化，请刷新后重新排序。".into());
        }
        tx.execute(
            "UPDATE game_installations SET profile_order=?2 WHERE game_id=?1",
            params![id, serde_json::to_string(order).map_err(error_message)?],
        )
        .map_err(error_message)?;
        tx.commit().map_err(error_message)
    }

    #[allow(dead_code)]
    pub fn save_game_path(
        &mut self,
        id: &str,
        path: &str,
        confirmed: &[String],
        launch_on_demand: bool,
    ) -> Result<()> {
        self.save_game_path_with_backends(id, path, confirmed, launch_on_demand, None, None)
    }

    pub fn save_game_path_with_backends(
        &mut self,
        id: &str,
        path: &str,
        confirmed: &[String],
        launch_on_demand: bool,
        capture_backend: Option<&str>,
        input_backend: Option<&str>,
    ) -> Result<()> {
        check_path(path)?;
        let capture_backend = normalize_backend(capture_backend, &CAPTURE_IDS, "采集方式")?;
        let input_backend = normalize_backend(input_backend, &INPUT_IDS, "输入方式")?;
        if launch_on_demand && (!crate::plugins::can_launch(id) || path.trim().is_empty()) {
            return Err("请确认插件支持按需启动并指定客户端路径。".into());
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        enabled_path(&tx, id)?;
        let groups = store::groups(&tx)?;
        let affected = groups
            .iter()
            .filter(|g| g.enabled && g.items.iter().any(|i| i.game_id == id))
            .collect::<Vec<_>>();
        if affected.len() != confirmed.len() || affected.iter().any(|g| !confirmed.contains(&g.id))
        {
            return Err("受影响的定时调度表已变化，请重新确认游戏路径。".into());
        }
        if launch_on_demand {
            store::require_launch_support(&tx)?;
        }
        if capture_backend.is_some() || input_backend.is_some() {
            store::require_lua_plugin_support(&tx)?;
        }
        tx.execute(
            "UPDATE game_installations
             SET path=?2, launch_on_demand=?3, capture_backend=?4, input_backend=?5
             WHERE game_id=?1",
            params![id, path, launch_on_demand, capture_backend, input_backend],
        )
        .map_err(error_message)?;
        // 保留现有插件的数据格式。只同步未来计划，已入队和历史运行有各自的不可变快照。
        for mut profile in store::profiles(&tx)?
            .into_iter()
            .filter(|p| p.game_id == id)
        {
            set_path(&mut profile.config, path)?;
            store::save_profile(&tx, &profile)?;
        }
        for mut group in groups {
            if let Some(item) = group
                .items
                .iter_mut()
                .find(|i| i.game_id == id && i.rules.is_none())
            {
                set_path(&mut item.config, path)?;
                store::save_group(&tx, &group)?;
            }
        }
        tx.commit().map_err(error_message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::{Item, ProfileRule, RunMode, RunStatus};
    use serde_json::json;

    const GAME: &str = "wuthering-waves";
    const NOW: i64 = 1_798_000_000_000;
    const FIRST_PATH: &str = r"C:\Games\Wuthering Waves.exe";
    const SECOND_PATH: &str = r"D:\Games\Wuthering Waves.exe";
    const NEW_PATH: &str = r"E:\Games\Wuthering Waves.exe";

    fn profile(id: &str, name: &str, path: &str) -> Profile {
        Profile {
            id: id.into(),
            game_id: GAME.into(),
            name: name.into(),
            task_id: "daily-checks".into(),
            config: json!({"gamePath": path, "tasks": [
                {"id": "probe", "taskId": "probe-window", "params": {"requireDailyPage": false}}
            ]}),
        }
    }

    fn group(id: &str, enabled: bool, item: Item) -> Group {
        Group {
            id: id.into(),
            name: id.into(),
            time: "06:00".into(),
            enabled,
            retries: 0,
            mode: RunMode::Live,
            items: vec![item],
        }
    }

    fn inline(path: &str) -> Item {
        let config = profile("", "", path).config;
        serde_json::from_value(json!({"gameId": GAME, "taskId": "daily-checks", "config": config}))
            .unwrap()
    }

    #[test]
    fn new_installations_auto_start_but_reactivation_preserves_connect_only() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Scheduler::open(&dir.path().join("settings.db"), NOW).unwrap();
        for game in [GAME, "zenless-zone-zero"] {
            s.install_game(game, "").unwrap();
            assert!(launch_setting(&s.db, game).unwrap());
            s.save_game_path(game, "", &[], false).unwrap();
            s.disable_game(game).unwrap();
            s.install_game(game, FIRST_PATH).unwrap();
            assert!(!launch_setting(&s.db, game).unwrap());
        }
    }

    #[test]
    fn legacy_installation_does_not_start_games_and_launch_is_limited_to_first_selected_table() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("legacy.sqlite3");
        let db = store::open(&file).unwrap();
        db.execute_batch("CREATE TABLE game_installations(game_id TEXT PRIMARY KEY, enabled INTEGER NOT NULL, path TEXT, profile_order TEXT NOT NULL DEFAULT '[]');").unwrap();
        db.execute(
            "INSERT INTO game_installations(game_id, enabled, path) VALUES(?1,1,?2)",
            params![GAME, FIRST_PATH],
        )
        .unwrap();
        drop(db);
        let mut s = Scheduler::open(&file, NOW).unwrap();
        assert!(!s.game_settings().unwrap()[0].launch_on_demand);
        let daily = s
            .save_profile(profile("", "日常", FIRST_PATH), &[])
            .unwrap();
        let weekly = s
            .save_profile(profile("", "周常", FIRST_PATH), &[])
            .unwrap();
        let item: Item = serde_json::from_value(json!({"gameId":GAME,"rules":[
            {"profileId":weekly.id,"days":32},{"profileId":daily.id,"days":127}
        ]}))
        .unwrap();
        let mut g = group("morning", true, item);
        g.items[0].launch_on_demand = true;
        assert!(s.save_group(g.clone()).unwrap_err().contains("游戏设置"));
        g.items[0].launch_on_demand = false;
        let week = super::super::WEEKDAYS
            .map(|day| super::super::profiles::select_for_day(&s.db, g.clone(), day).unwrap());
        s.save_scheduled(g.clone(), &week).unwrap();
        assert!(s.save_game_path(GAME, FIRST_PATH, &[], true).is_err());
        assert!(s
            .save_game_path(GAME, "", std::slice::from_ref(&g.id), true)
            .is_err());
        let version = |s: &Scheduler| {
            s.db.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))
                .unwrap()
        };
        assert_eq!(version(&s), 4);
        s.save_game_path(GAME, FIRST_PATH, std::slice::from_ref(&g.id), true)
            .unwrap();
        assert_eq!(version(&s), 5);
        assert!(s.save_scheduled(g.clone(), &week).is_err());
        drop(s);
        let mut s = Scheduler::open(&file, NOW + 1).unwrap();
        assert!(s.game_settings().unwrap()[0].launch_on_demand);
        for day in [chrono::Weekday::Mon, chrono::Weekday::Sat] {
            let selected = super::super::profiles::select_for_day(&s.db, g.clone(), day).unwrap();
            assert_eq!(
                selected.items.len(),
                if day == chrono::Weekday::Mon { 1 } else { 2 }
            );
            for (i, item) in selected.items.iter().enumerate() {
                assert_eq!(item.launch_on_demand, i == 0);
            }
        }
        s.run_group(&g.id, NOW + 1).unwrap();
        let snapshot = s.snapshot().unwrap();
        let queued = &snapshot.runs[0].group.items[0];
        assert!(s
            .enqueue_profile(queued, NOW + 1)
            .unwrap_err()
            .contains("排队"));
        assert_eq!(s.snapshot().unwrap().runs.len(), 1);
    }

    #[test]
    fn temporary_run_rechecks_confirmation_and_preserves_a_separate_snapshot() {
        let directory = tempfile::tempdir().unwrap();
        let mut s = Scheduler::open(&directory.path().join("single.sqlite3"), NOW).unwrap();
        s.install_game(GAME, FIRST_PATH).unwrap();
        let p = s
            .save_profile(profile("", "日常", FIRST_PATH), &[])
            .unwrap();
        let mut item = inline(FIRST_PATH);
        item.profile_id = Some(p.id);
        item.profile_name = Some(p.name);
        s.save_game_path(GAME, FIRST_PATH, &[], true).unwrap();
        assert!(s.enqueue_profile(&item, NOW).is_err());
        item.launch_on_demand = true;
        let mut stale = item.clone();
        stale.config["tasks"][0]["params"]["requireDailyPage"] = json!(true);
        assert!(s.enqueue_profile(&stale, NOW).is_err());
        stale = item.clone();
        stale.profile_name = Some("旧名".into());
        assert!(s.enqueue_profile(&stale, NOW).is_err());
        s.enqueue_profile(&item, NOW).unwrap();
        assert!(s.enqueue_profile(&item, NOW).is_err());
        s.save_game_path(GAME, SECOND_PATH, &[], false).unwrap();
        let snapshot = s.snapshot().unwrap();
        assert!(snapshot.groups.is_empty());
        assert_eq!(snapshot.runs.len(), 1);
        let run = &snapshot.runs[0];
        assert_eq!(run.status, RunStatus::Queued);
        assert_eq!(run.group.items, vec![item.clone()]);
        assert_eq!(run.group.retries, 0);
        assert_eq!(
            s.db.query_row("SELECT count(*) FROM scheduled_days", [], |row| row
                .get::<_, u32>(0))
                .unwrap(),
            0
        );
        assert!(s.disable_game(GAME).is_err());
        s.cancel_run(&run.id, NOW + 1).unwrap();
        s.disable_game(GAME).unwrap();
        item.config["gamePath"] = json!(SECOND_PATH);
        item.launch_on_demand = false;
        assert!(s.enqueue_profile(&item, NOW + 2).is_err());
    }

    #[test]
    fn rejects_uninstalled_plugin_when_saving_or_preparing_live_run() {
        let directory = tempfile::tempdir().unwrap();
        let mut scheduler = Scheduler::open(&directory.path().join("groups.sqlite3"), NOW).unwrap();
        let draft = profile("", "日常", FIRST_PATH);
        assert!(scheduler
            .save_profile(draft.clone(), &[])
            .unwrap_err()
            .contains("先在游戏中心安装"));
        assert!(scheduler
            .install_game("unavailable-game", FIRST_PATH)
            .is_err());

        let inline_group = group("legacy", false, inline(FIRST_PATH));
        store::save_group(&scheduler.db, &inline_group).unwrap();
        assert!(scheduler
            .run_group(&inline_group.id, NOW)
            .unwrap_err()
            .contains("先在游戏中心安装"));
        assert!(scheduler.snapshot().unwrap().runs.is_empty());

        scheduler.install_game(GAME, FIRST_PATH).unwrap();
        scheduler.save_profile(draft, &[]).unwrap();
        scheduler.run_group(&inline_group.id, NOW).unwrap();
        assert!(scheduler.disable_game(GAME).is_err());
        let run = scheduler.snapshot().unwrap().runs.remove(0);
        assert_eq!(run.status, RunStatus::Queued);
        scheduler.cancel_run(&run.id, NOW).unwrap();
    }

    #[test]
    fn disablement_and_profile_tab_order_survive_restart() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("groups.sqlite3");
        let mut scheduler = Scheduler::open(&file, NOW).unwrap();
        scheduler.install_game(GAME, FIRST_PATH).unwrap();
        let daily = scheduler
            .save_profile(profile("", "日常", FIRST_PATH), &[])
            .unwrap();
        let weekly = scheduler
            .save_profile(profile("", "周常", FIRST_PATH), &[])
            .unwrap();
        let order = vec![weekly.id.clone(), daily.id.clone()];
        assert!(scheduler
            .order_profiles(GAME, &[daily.id.clone(), daily.id.clone()])
            .is_err());
        scheduler.order_profiles(GAME, &order).unwrap();
        let item: Item = serde_json::from_value(json!({"gameId": GAME, "rules": [
            {"profileId": daily.id, "days": 127}, {"profileId": weekly.id, "days": 32}
        ]}))
        .unwrap();
        let group = group("keep-order", false, item);
        scheduler.save_group(group.clone()).unwrap();
        scheduler.disable_game(GAME).unwrap();
        drop(scheduler);

        let scheduler = Scheduler::open(&file, NOW + 1).unwrap();
        assert!(scheduler.game_settings().unwrap().is_empty());
        assert_eq!(scheduler.snapshot().unwrap().profiles, vec![daily, weekly]);
        scheduler.install_game(GAME, SECOND_PATH).unwrap();
        let settings = scheduler.game_settings().unwrap().remove(0);
        assert_eq!(settings.profile_order, order);
        assert_eq!(settings.game_path, FIRST_PATH);
        assert_eq!(scheduler.snapshot().unwrap().groups, vec![group]);
    }

    #[test]
    fn migration_uses_inline_paths_and_preserves_conflicts_until_confirmed() {
        let directory = tempfile::tempdir().unwrap();
        for (index, profile_path) in [None, Some(FIRST_PATH), Some(SECOND_PATH)]
            .into_iter()
            .enumerate()
        {
            let file = directory.path().join(format!("legacy-{index}.sqlite3"));
            let db = store::open(&file).unwrap();
            let original = group("inline-old", true, inline(FIRST_PATH));
            store::save_group(&db, &original).unwrap();
            if let Some(path) = profile_path {
                store::save_profile(&db, &profile("old-profile", "旧任务表", path)).unwrap();
            }
            drop(db);

            let mut scheduler = Scheduler::open(&file, NOW).unwrap();
            let settings = scheduler.game_settings().unwrap().remove(0);
            assert_eq!(settings.game_id, GAME);
            if profile_path == Some(SECOND_PATH) {
                assert_eq!(settings.paths, [FIRST_PATH, SECOND_PATH]);
                assert!(settings.game_path.is_empty());
                assert!(scheduler
                    .save_profile(profile("", "需统一", NEW_PATH), &[])
                    .is_err());
                let renamed = profile("old-profile", "旧任务表改名", SECOND_PATH);
                scheduler.save_profile(renamed, &[]).unwrap();
            } else {
                assert_eq!(settings.game_path, FIRST_PATH);
                assert!(settings.paths.is_empty());
            }

            let snapshot = scheduler.snapshot().unwrap();
            assert_eq!(snapshot.groups, vec![original.clone()]);
            assert!(scheduler.disable_game(GAME).is_err());
            scheduler.run_group(&original.id, NOW).unwrap();
            assert!(scheduler
                .save_game_path(GAME, NEW_PATH, &[], false)
                .is_err());
            assert_eq!(scheduler.snapshot().unwrap().groups, vec![original.clone()]);
            scheduler
                .save_game_path(GAME, NEW_PATH, std::slice::from_ref(&original.id), false)
                .unwrap();
            let snapshot = scheduler.snapshot().unwrap();
            assert_eq!(snapshot.runs[0].group, original);
            assert_eq!(path_of(&snapshot.groups[0].items[0].config), NEW_PATH);
            if profile_path.is_some() {
                assert_eq!(path_of(&snapshot.profiles[0].config), NEW_PATH);
            }
            let settings = scheduler.game_settings().unwrap().remove(0);
            assert_eq!(settings.game_path, NEW_PATH);
            assert!(settings.paths.is_empty());
            drop(scheduler);

            let scheduler = Scheduler::open(&file, NOW + 1).unwrap();
            let snapshot = scheduler.snapshot().unwrap();
            assert_eq!(snapshot.runs[0].group, original);
            assert_eq!(path_of(&snapshot.groups[0].items[0].config), NEW_PATH);
            assert_eq!(scheduler.game_settings().unwrap()[0].game_path, NEW_PATH);
        }
    }

    #[test]
    fn scheduled_rule_references_require_path_confirmation_without_mutating_the_rule() {
        let directory = tempfile::tempdir().unwrap();
        let mut scheduler = Scheduler::open(&directory.path().join("groups.sqlite3"), NOW).unwrap();
        scheduler.install_game(GAME, FIRST_PATH).unwrap();
        let saved = scheduler
            .save_profile(profile("", "日常", FIRST_PATH), &[])
            .unwrap();
        let rules = Item {
            launch_on_demand: false,
            rules: Some(vec![ProfileRule {
                profile_id: saved.id.clone(),
                days: 127,
            }]),
            game_id: GAME.into(),
            task_id: None,
            config: json!({}),
            profile_id: None,
            profile_name: None,
            overrides: Default::default(),
        };
        let group = group("scheduled", true, rules);
        let week = super::super::WEEKDAYS.map(|day| {
            super::super::profiles::select_for_day(&scheduler.db, group.clone(), day).unwrap()
        });
        scheduler.save_scheduled(group.clone(), &week).unwrap();
        scheduler.run_group(&group.id, NOW).unwrap();
        assert!(scheduler
            .save_game_path(GAME, NEW_PATH, &["stale".into()], false)
            .is_err());
        assert_eq!(scheduler.snapshot().unwrap().profiles, vec![saved]);
        scheduler
            .save_game_path(GAME, NEW_PATH, std::slice::from_ref(&group.id), false)
            .unwrap();
        let snapshot = scheduler.snapshot().unwrap();
        assert_eq!(snapshot.groups, vec![group]);
        assert_eq!(path_of(&snapshot.profiles[0].config), NEW_PATH);
        assert_eq!(path_of(&snapshot.runs[0].group.items[0].config), FIRST_PATH);
    }

    #[test]
    fn migrates_v5_to_v6_stores_backends_and_atomically_archives_incompatible_data() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("v5_upgrade.sqlite3");

        // 构造 user_version = 5 的旧库（不含 capture_backend / input_backend 列）
        let db = store::open(&file).unwrap();
        db.execute_batch(
            "CREATE TABLE game_installations(
                game_id TEXT PRIMARY KEY,
                enabled INTEGER NOT NULL,
                path TEXT,
                profile_order TEXT NOT NULL DEFAULT '[]',
                launch_on_demand INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE plugin_workspaces(
                game_id TEXT PRIMARY KEY,
                data TEXT NOT NULL
            );",
        )
        .unwrap();
        db.pragma_update(None, "user_version", 5u32).unwrap();
        drop(db);

        let mut scheduler = Scheduler::open(&file, NOW).unwrap();
        scheduler.install_game(GAME, FIRST_PATH).unwrap();
        scheduler
            .install_game("zenless-zone-zero", r"C:\Games\ZZZ.exe")
            .unwrap();
        scheduler
            .save_game_path(GAME, FIRST_PATH, &[], true)
            .unwrap();

        // 保存采集/输入后端偏好 -> 升级到 user_version 6
        assert!(scheduler
            .save_game_path_with_backends(GAME, FIRST_PATH, &[], true, Some("invalid"), None)
            .is_err());
        scheduler
            .save_game_path_with_backends(
                GAME,
                FIRST_PATH,
                &[],
                true,
                Some("wgc"),
                Some("window_message"),
            )
            .unwrap();
        let schema_ver: u32 = scheduler
            .db
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(schema_ver, 6);
        let gs = scheduler
            .game_settings()
            .unwrap()
            .into_iter()
            .find(|g| g.game_id == GAME)
            .unwrap();
        assert_eq!(gs.capture_backend.as_deref(), Some("wgc"));
        assert_eq!(gs.input_backend.as_deref(), Some("window_message"));

        // 写入旧任务表、排序、工作区、调度组与一条历史运行
        let p1 = scheduler
            .save_profile(profile("", "旧日常", FIRST_PATH), &[])
            .unwrap();
        let p2 = scheduler
            .save_profile(profile("", "旧周常", FIRST_PATH), &[])
            .unwrap();
        let zzz_profile = scheduler
            .save_profile(
                Profile {
                    id: String::new(),
                    game_id: "zenless-zone-zero".into(),
                    name: "绝区零日常".into(),
                    task_id: "handbook".into(),
                    config: json!({
                        "gamePath": r"C:\Games\ZZZ.exe",
                        "tasks": [{
                            "id": "s1",
                            "taskId": "check-window",
                            "params": { "sampleIntervalMs": 700, "requireHandbook": false }
                        }]
                    }),
                },
                &[],
            )
            .unwrap();
        scheduler
            .order_profiles(GAME, &[p2.id.clone(), p1.id.clone()])
            .unwrap();
        scheduler
            .save_workspace(GAME, None, json!({"keymap": {"attack": "J"}}), vec![], &[])
            .unwrap();

        // 组 A：仅含旧游戏（开启定时）
        let only_old_group = group(
            "only-old",
            true,
            Item {
                launch_on_demand: false,
                game_id: GAME.into(),
                task_id: None,
                config: json!({}),
                profile_id: None,
                profile_name: None,
                overrides: Default::default(),
                rules: Some(vec![
                    ProfileRule {
                        profile_id: p1.id.clone(),
                        days: 127,
                    },
                    ProfileRule {
                        profile_id: p2.id.clone(),
                        days: 32,
                    },
                ]),
            },
        );
        let week_a = super::super::WEEKDAYS.map(|day| {
            super::super::profiles::select_for_day(&scheduler.db, only_old_group.clone(), day)
                .unwrap()
        });
        scheduler.save_scheduled(only_old_group.clone(), &week_a).unwrap();

        // 组 B：同时含旧游戏和另一个游戏（开启定时）
        let mut mixed_group = group(
            "mixed",
            true,
            Item {
                launch_on_demand: false,
                game_id: GAME.into(),
                task_id: None,
                config: json!({}),
                profile_id: None,
                profile_name: None,
                overrides: Default::default(),
                rules: Some(vec![ProfileRule {
                    profile_id: p1.id.clone(),
                    days: 127,
                }]),
            },
        );
        mixed_group.items.push(Item {
            launch_on_demand: false,
            game_id: "zenless-zone-zero".into(),
            task_id: None,
            config: json!({}),
            profile_id: None,
            profile_name: None,
            overrides: Default::default(),
            rules: Some(vec![ProfileRule {
                profile_id: zzz_profile.id.clone(),
                days: 127,
            }]),
        });
        let week_b = super::super::WEEKDAYS.map(|day| {
            super::super::profiles::select_for_day(&scheduler.db, mixed_group.clone(), day).unwrap()
        });
        scheduler.save_scheduled(mixed_group.clone(), &week_b).unwrap();

        // 记录一条已结束的历史运行，验证归档后保留 runs
        scheduler.run_group(&only_old_group.id, NOW).unwrap();
        let run_id = scheduler.snapshot().unwrap().runs[0].id.clone();
        scheduler.cancel_run(&run_id, NOW + 1).unwrap();

        // 1. inspect_install_impact 检查出 2 张不兼容表和 2 个受影响组
        let impact = scheduler.inspect_install_impact(GAME, "lua-flow").unwrap();
        assert_eq!(impact.incompatible_profiles, vec!["旧日常", "旧周常"]);
        assert_eq!(impact.affected_groups, vec!["only-old", "mixed"]);

        // 2. 未确认时拒绝安装且数据保持原样
        assert!(scheduler
            .install_game_with_archive(GAME, "", Some("lua-flow"), None, false, "升级", NOW + 10)
            .unwrap_err()
            .contains("确认归档"));
        assert_eq!(
            scheduler
                .snapshot()
                .unwrap()
                .profiles
                .iter()
                .filter(|p| p.game_id == GAME)
                .count(),
            2
        );

        // 3. 确认后原子归档旧表、清理组引用、重置 profile_order，但保留 runs / path / launch_on_demand
        scheduler
            .install_game_with_archive(
                GAME,
                "",
                Some("lua-flow"),
                None,
                true,
                "升级至 0.4.0",
                NOW + 20,
            )
            .unwrap();

        let snap = scheduler.snapshot().unwrap();
        assert!(snap.profiles.iter().all(|p| p.game_id != GAME));
        assert!(snap.profiles.iter().any(|p| p.id == zzz_profile.id));

        let g_only = snap.groups.iter().find(|g| g.id == "only-old").unwrap();
        assert!(g_only.items.is_empty());
        assert!(!g_only.enabled);

        let g_mixed = snap.groups.iter().find(|g| g.id == "mixed").unwrap();
        assert_eq!(g_mixed.items.len(), 1);
        assert_eq!(g_mixed.items[0].game_id, "zenless-zone-zero");
        assert!(g_mixed.enabled);

        // 保留 runs、path、launch_on_demand 与后端偏好，清空 workspace 与 profile_order
        assert_eq!(snap.runs.len(), 1);
        assert_eq!(snap.runs[0].id, run_id);
        let gs_after = scheduler
            .game_settings()
            .unwrap()
            .into_iter()
            .find(|g| g.game_id == GAME)
            .unwrap();
        assert_eq!(gs_after.game_path, FIRST_PATH);
        assert!(gs_after.launch_on_demand);
        assert!(gs_after.profile_order.is_empty());
        assert!(gs_after.workspace.is_none());
        assert_eq!(gs_after.capture_backend.as_deref(), Some("wgc"));
        assert_eq!(gs_after.input_backend.as_deref(), Some("window_message"));

        // 4. 查询 archived_plugin_data
        let archived = scheduler.archived_plugin_data(Some(GAME)).unwrap();
        assert_eq!(archived.len(), 1);
        assert_eq!(archived[0].game_id, GAME);
        assert_eq!(archived[0].old_task_id.as_deref(), Some("daily-checks"));
        assert_eq!(archived[0].reason, "升级至 0.4.0");
        let saved_profiles: Vec<Profile> =
            serde_json::from_str(&archived[0].profiles_json).unwrap();
        assert_eq!(saved_profiles.len(), 2);
        let saved_refs: Value = serde_json::from_str(&archived[0].group_refs_json).unwrap();
        assert_eq!(saved_refs.as_array().unwrap().len(), 2);
        assert!(archived[0].workspace_json.as_deref().unwrap().contains("keymap"));
        assert_eq!(scheduler.archived_plugin_data(None).unwrap().len(), 1);
    }

    #[test]
    fn prunes_deprecated_tasks_and_cleans_empty_profiles_and_group_refs() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("prune_deprecated.sqlite3");
        let mut scheduler = Scheduler::open(&file, NOW).unwrap();
        scheduler.install_game(GAME, FIRST_PATH).unwrap();

        let profile_a = Profile {
            id: "profile-a".into(),
            game_id: GAME.into(),
            name: "表A".into(),
            task_id: "lua-flow".into(),
            config: json!({
                "gamePath": FIRST_PATH,
                "tasks": [
                    { "id": "s1", "taskId": "check-window", "params": {} },
                    { "id": "s2", "taskId": "claim-daily", "params": {} },
                    "return-world"
                ]
            }),
        };
        let profile_b = Profile {
            id: "profile-b".into(),
            game_id: GAME.into(),
            name: "表B".into(),
            task_id: "lua-flow".into(),
            config: json!({
                "gamePath": FIRST_PATH,
                "tasks": [
                    { "id": "s1", "taskId": "check-window", "params": {} }
                ]
            }),
        };
        store::save_profile(&scheduler.db, &profile_a).unwrap();
        store::save_profile(&scheduler.db, &profile_b).unwrap();

        scheduler
            .order_profiles(GAME, &[profile_b.id.clone(), profile_a.id.clone()])
            .unwrap();

        let group_b = group(
            "group-b",
            true,
            Item {
                launch_on_demand: false,
                game_id: GAME.into(),
                task_id: None,
                config: json!({}),
                profile_id: None,
                profile_name: None,
                overrides: Default::default(),
                rules: Some(vec![ProfileRule {
                    profile_id: profile_b.id.clone(),
                    days: 127,
                }]),
            },
        );
        store::save_group(&scheduler.db, &group_b).unwrap();

        // 构造一条已结束的历史运行记录
        let mut historical_run = super::super::Run::new(
            group_b.clone(),
            super::super::Trigger::Manual,
            NOW,
            "2026-04-06".into(),
        );
        historical_run.status = RunStatus::Success;
        historical_run.finished_at = Some(NOW + 1);
        let run_id = historical_run.id.clone();
        store::insert_run(&scheduler.db, &historical_run).unwrap();

        // 以 valid_subtask_ids = {"claim-daily"} 执行清理（通过升级事务原子调用）
        let valid: HashSet<&str> = HashSet::from(["claim-daily"]);
        scheduler
            .install_game_with_archive(
                GAME,
                "",
                Some("lua-flow"),
                Some(&valid),
                false,
                "升级清理弃用任务",
                NOW + 10,
            )
            .unwrap();

        let snap = scheduler.snapshot().unwrap();
        assert_eq!(snap.profiles.len(), 1);
        assert_eq!(snap.profiles[0].id, profile_a.id);
        let remaining_tasks = snap.profiles[0].config["tasks"].as_array().unwrap();
        assert_eq!(remaining_tasks.len(), 1);
        assert_eq!(remaining_tasks[0]["taskId"], "claim-daily");

        // 表 B 已删，调度组引用已清空且组定时被关闭
        let g = snap.groups.iter().find(|g| g.id == "group-b").unwrap();
        assert!(g.items.is_empty());
        assert!(!g.enabled);

        // runs 历史、game_installations.path 完好保留，profile_order 仅剩表 A
        assert_eq!(snap.runs.len(), 1);
        assert_eq!(snap.runs[0].id, run_id);
        let gs = scheduler
            .game_settings()
            .unwrap()
            .into_iter()
            .find(|g| g.game_id == GAME)
            .unwrap();
        assert_eq!(gs.game_path, FIRST_PATH);
        assert_eq!(gs.profile_order, vec![profile_a.id]);
    }
}
