use super::{error_message, store, Group, Profile, Result, Scheduler};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameSettings {
    game_id: String,
    game_path: String,
    paths: Vec<String>,
    profile_order: Vec<String>,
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

pub(super) fn validate_game_installation(db: &Connection, game_id: &str) -> Result<()> {
    // 独立调度器测试使用注入的内存插件。
    #[cfg(test)]
    if !db
        .table_exists(None, "game_installations")
        .map_err(error_message)?
    {
        return Ok(());
    }
    enabled_path(db, game_id).map(|_| ())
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

    pub(super) fn initialize_games(&mut self) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS game_installations (
                game_id TEXT PRIMARY KEY, enabled INTEGER NOT NULL,
                path TEXT, profile_order TEXT NOT NULL DEFAULT '[]'
            );",
        )
        .map_err(error_message)?;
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
            "SELECT game_id,path,profile_order FROM game_installations WHERE enabled=1 ORDER BY rowid",
        ).map_err(error_message)?;
        let rows = query
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(error_message)?;
        let mut settings = Vec::new();
        for row in rows {
            let (game_id, path, order) = row.map_err(error_message)?;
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
                game_id,
                game_path: path.unwrap_or_default(),
                paths,
                profile_order,
            });
        }
        Ok(settings)
    }

    pub fn install_game(&self, id: &str, path: &str) -> Result<()> {
        if !crate::plugins::is_available(id) {
            return Err("当前版本尚未提供该插件。".into());
        }
        check_path(path)?;
        self.db
            .execute(
                "INSERT INTO game_installations(game_id,enabled,path) VALUES (?1,1,?2)
             ON CONFLICT(game_id) DO UPDATE SET enabled=1",
                params![id, path],
            )
            .map_err(error_message)?;
        Ok(())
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

    pub fn save_game_path(&mut self, id: &str, path: &str, confirmed: &[String]) -> Result<()> {
        check_path(path)?;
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
        tx.execute(
            "UPDATE game_installations SET path=?2 WHERE game_id=?1",
            params![id, path],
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
            assert!(scheduler.save_game_path(GAME, NEW_PATH, &[]).is_err());
            assert_eq!(scheduler.snapshot().unwrap().groups, vec![original.clone()]);
            scheduler
                .save_game_path(GAME, NEW_PATH, std::slice::from_ref(&original.id))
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
            .save_game_path(GAME, NEW_PATH, &["stale".into()])
            .is_err());
        assert_eq!(scheduler.snapshot().unwrap().profiles, vec![saved]);
        scheduler
            .save_game_path(GAME, NEW_PATH, std::slice::from_ref(&group.id))
            .unwrap();
        let snapshot = scheduler.snapshot().unwrap();
        assert_eq!(snapshot.groups, vec![group]);
        assert_eq!(path_of(&snapshot.profiles[0].config), NEW_PATH);
        assert_eq!(path_of(&snapshot.runs[0].group.items[0].config), FIRST_PATH);
    }
}
