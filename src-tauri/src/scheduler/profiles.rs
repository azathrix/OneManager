use std::collections::HashMap;

use chrono::Weekday;
use rusqlite::{Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::{error_message, store, valid_id, Group, Item, Result, Scheduler};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub game_id: String,
    pub name: String,
    pub task_id: String,
    pub config: Value,
}

impl Profile {
    fn to_item(&self) -> Item {
        Item {
            launch_on_demand: false,
            game_id: self.game_id.clone(),
            task_id: Some(self.task_id.clone()),
            config: self.config.clone(),
            profile_id: Some(self.id.clone()),
            profile_name: Some(self.name.clone()),
            overrides: Default::default(),
            rules: None,
        }
    }

    fn matches(&self, item: &Item) -> bool {
        Some(self.name.as_str()) == item.profile_name.as_deref()
            && Some(self.task_id.as_str()) == item.task_id.as_deref()
            && self.config == item.config
    }

    fn update_item(&self, item: &mut Item) {
        item.profile_name = Some(self.name.clone());
        item.task_id = Some(self.task_id.clone());
        item.config.clone_from(&self.config);
    }
}

impl Scheduler {
    /// 临时运行只创建运行快照，不写调度表或当天的定时触发记录。
    pub fn enqueue_profile(&mut self, confirmed: &Item, now: i64) -> Result<()> {
        if self.shutting_down.get() {
            return Err("调度器正在退出。".into());
        }
        let id = confirmed
            .profile_id
            .as_deref()
            .ok_or("请选择已保存的任务表。")?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        let profile = profile_for_item(&tx, id, confirmed)?;
        super::game_settings::validate_installation(&tx, &profile)?;
        let mut item = profile.to_item();
        item.launch_on_demand = super::game_settings::launch_setting(&tx, &item.game_id)?;
        if &item != confirmed {
            return Err("任务表或启动方式已变化，请重新核对后再运行。".into());
        }
        (self.validate_task)(&item)?;
        // 独立命名空间，避免与任何合法调度表 ID 冲突。
        let run_key = format!("profile:{id}");
        if store::active_runs(&tx)?.iter().any(|run| {
            run.group
                .items
                .iter()
                .any(|row| row.profile_id.as_deref() == Some(id))
        }) {
            return Err("该任务表已在排队或运行中，请等待本轮结束后再试。".into());
        }
        let local = chrono::DateTime::from_timestamp_millis(now)
            .ok_or("当前时间超出可用范围。")?
            .with_timezone(&chrono::Local);
        let group = Group {
            id: run_key,
            name: format!("单表运行 · {}", profile.name),
            enabled: false,
            time: local.format("%H:%M").to_string(),
            mode: super::RunMode::Live,
            retries: 0,
            items: vec![item],
        };
        store::insert_run(
            &tx,
            &super::Run::new(
                group,
                super::Trigger::Manual,
                now,
                local.date_naive().to_string(),
            ),
        )?;
        tx.commit().map_err(error_message)
    }

    pub fn save_profile(
        &mut self,
        mut profile: Profile,
        confirmed_groups: &[String],
    ) -> Result<Profile> {
        profile.name = profile.name.trim().to_owned();
        if !(1..=24).contains(&profile.name.chars().count())
            || profile.name.chars().any(char::is_control)
        {
            return Err("任务表名称须为 1 至 24 个字符，且不能包含控制字符。".into());
        }
        if !valid_id(&profile.game_id) {
            return Err("游戏 ID 只能使用小写字母、数字和连字符。".into());
        }
        if !profile.config.is_object() {
            return Err("游戏任务配置须为 JSON 对象。".into());
        }
        let create = profile.id.is_empty();
        if create {
            profile.id = Uuid::new_v4().to_string();
        } else if !valid_id(&profile.id) {
            return Err("任务表 ID 只能使用小写字母、数字和连字符。".into());
        }

        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        if !create {
            let original = store::profile(&tx, &profile.id)?
                .ok_or_else(|| "任务表不存在，请刷新后重试。".to_owned())?;
            if original.game_id != profile.game_id {
                return Err("任务表不可改用其他游戏。".into());
            }
            if original == profile {
                return Ok(profile);
            }
        }
        super::game_settings::validate_installation(&tx, &profile)?;
        (self.validate_task)(&profile.to_item())?;
        if store::profile_name_taken(&tx, &profile)? {
            return Err("此游戏已有同名任务表。".into());
        }

        let groups = if create {
            Vec::new()
        } else {
            referencing_groups(&tx, &profile.id)?
        };
        let enabled: Vec<_> = groups.iter().filter(|group| group.enabled).collect();
        if enabled.len() != confirmed_groups.len()
            || enabled.iter().any(|g| !confirmed_groups.contains(&g.id))
        {
            let names = enabled.iter().map(|g| g.name.as_str()).collect::<Vec<_>>();
            return Err(if names.is_empty() {
                "定时分组引用已变化，请重新确认。".into()
            } else {
                format!(
                    "以下任务组已开启定时，请核对任务表后重新确认。{}",
                    names.join("、")
                )
            });
        }
        store::save_profile(&tx, &profile)?;
        for mut group in groups {
            if let Some(item) = group
                .items
                .iter_mut()
                .find(|item| item.profile_id.as_deref() == Some(&profile.id))
            {
                profile.update_item(item);
                store::save_group(&tx, &group)?;
            }
        }
        tx.commit().map_err(error_message)?;
        Ok(profile)
    }

    pub fn delete_profile(&mut self, id: &str) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error_message)?;
        let groups = referencing_groups(&tx, id)?;
        if !groups.is_empty() {
            let names: Vec<_> = groups.iter().map(|group| group.name.as_str()).collect();
            return Err(format!(
                "任务表仍被任务组引用：{}。请先为这些任务组更换任务表。",
                names.join("、")
            ));
        }
        if !store::delete_profile(&tx, id)? {
            return Err("任务表不存在。".into());
        }
        tx.commit().map_err(error_message)
    }
}

pub(super) fn validate_group(db: &Connection, group: &Group, saved: Option<&Group>) -> Result<()> {
    for item in &group.items {
        if item.launch_on_demand {
            return Err("请在游戏设置中修改启动方式。".into());
        }
        if let Some(rules) = &item.rules {
            if item.profile_id.is_some()
                || item.profile_name.is_some()
                || item.task_id.is_some()
                || item.config != super::empty_config()
                || !item.overrides.is_empty()
            {
                return Err("不能同时设置任务表行和旧式默认任务表或星期覆盖。".into());
            }
            let mut selected_days = HashMap::new();
            for rule in rules {
                if !(1..=0b111_1111).contains(&rule.days) {
                    return Err("每行任务表须勾选周一至周日至少一天。".into());
                }
                let days = selected_days.entry(&rule.profile_id).or_insert(0);
                if *days & rule.days != 0 {
                    return Err("同一任务表不能在同一天重复执行，请调整星期。".into());
                }
                *days |= rule.days;
                profile_for_item(db, &rule.profile_id, item)?;
            }
            continue;
        }
        match item.profile_id.as_deref() {
            Some(id) => {
                let profile = profile_for_item(db, id, item)?;
                if !profile.matches(item) {
                    return Err("任务组配置与所选任务表不一致，请刷新后重新选择并确认。".into());
                }
                for (weekday, id) in &item.overrides {
                    if !matches!(weekday.as_str(), "1" | "2" | "3" | "4" | "5" | "6" | "7") {
                        return Err("任务表覆盖的星期须为周一到周日。".into());
                    }
                    profile_for_item(db, id, item)?;
                }
            }
            None => {
                let preserves_legacy = saved.is_some_and(|original| {
                    (!group.enabled || original.enabled) && original.items.contains(item)
                });
                if item.profile_name.is_some() || !preserves_legacy {
                    return Err("请为真实任务选择一个任务表。".into());
                }
            }
        }
    }
    Ok(())
}

pub(super) fn select_for_day(db: &Connection, mut group: Group, weekday: Weekday) -> Result<Group> {
    let bit = 1 << weekday.num_days_from_monday();
    let day = weekday.number_from_monday().to_string();
    let mut selected = Vec::new();
    for mut item in group.items {
        let previous_count = selected.len();
        if let Some(rules) = item.rules.take() {
            for rule in rules.iter().filter(|rule| rule.days & bit != 0) {
                selected.push(profile_for_item(db, &rule.profile_id, &item)?.to_item());
            }
        } else if let Some(id) = item.overrides.get(&day).or(item.profile_id.as_ref()) {
            selected.push(profile_for_item(db, id, &item)?.to_item());
        } else {
            // 兼容存量尚未绑定任务表的内联游戏任务配置。
            item.overrides.clear();
            selected.push(item);
        }
        if let Some(item) = selected.get_mut(previous_count) {
            item.launch_on_demand = super::game_settings::launch_setting(db, &item.game_id)?;
        }
    }
    group.items = selected;
    Ok(group)
}

fn profile_for_item(db: &Connection, id: &str, item: &Item) -> Result<Profile> {
    let profile =
        store::profile(db, id)?.ok_or_else(|| "所选任务表不存在，请刷新后重新选择。".to_owned())?;
    if profile.game_id != item.game_id {
        return Err("任务表必须与所选游戏一致。".into());
    }
    Ok(profile)
}

fn referencing_groups(db: &Connection, profile_id: &str) -> Result<Vec<Group>> {
    let mut groups = store::groups(db)?;
    groups.retain(|group| {
        group.items.iter().any(|item| {
            item.profile_id.as_deref() == Some(profile_id)
                || item.overrides.values().any(|id| id == profile_id)
                || item
                    .rules
                    .iter()
                    .flatten()
                    .any(|rule| rule.profile_id == profile_id)
        })
    });
    Ok(groups)
}
