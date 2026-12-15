use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender},
};

use tempfile::TempDir;

use super::*;

const ATTEMPT_DURATION_MS: i64 = ATTEMPT_DURATION.as_millis() as i64;

fn tick(scheduler: &mut Scheduler, now: i64) -> Result<bool> {
    scheduler.tick_at(now, Duration::from_millis(now.try_into().unwrap()))
}

fn local_time(day: u32, hour: u32, minute: u32) -> i64 {
    Local
        .with_ymd_and_hms(2031, 5, day, hour, minute, 0)
        .single()
        .unwrap()
        .timestamp_millis()
}

fn group(id: &str, outcomes: &[Outcome]) -> Group {
    Group {
        id: id.to_owned(),
        name: "演练组".to_owned(),
        time: "13:00".to_owned(),
        enabled: false,
        retries: 1,
        mode: RunMode::Rehearsal,
        items: outcomes
            .iter()
            .enumerate()
            .map(|(index, outcome)| Item {
                game_id: format!("game-{}", index + 1),
                outcome: *outcome,
                task_id: None,
                config: empty_config(),
                profile_id: None,
                profile_name: None,
                overrides: Default::default(),
            })
            .collect(),
    }
}

fn scheduler() -> (TempDir, Scheduler) {
    let directory = tempfile::tempdir().unwrap();
    let scheduler =
        Scheduler::open(&directory.path().join("test.db"), local_time(10, 12, 0)).unwrap();
    (directory, scheduler)
}

#[test]
fn validates_group_inputs() {
    let valid = group("known-group", &[Outcome::Success]);
    assert!(valid.validate().is_ok());
    for time in ["24:00", "12:60", "9:00", "12:00:00", "１:00"] {
        let mut invalid = valid.clone();
        invalid.time = time.to_owned();
        assert!(invalid.validate().is_err(), "accepted {time}");
    }
    for time in ["00:00", "23:59"] {
        let mut end = valid.clone();
        end.time = time.to_owned();
        assert!(end.validate().is_ok());
    }
    let mut invalid = valid.clone();
    invalid.id = " bad".into();
    assert!(invalid.validate().is_err());
    let mut invalid = valid.clone();
    invalid.name = "测".repeat(25);
    assert!(invalid.validate().is_err());
    let mut invalid = valid.clone();
    invalid.retries = 6;
    assert!(invalid.validate().is_err());
    let mut invalid = valid.clone();
    invalid.items.clear();
    assert!(invalid.validate().is_err());
    let mut invalid = valid;
    invalid.items.push(invalid.items[0].clone());
    assert!(invalid.validate().is_err());
    invalid.items.pop();
    invalid.items[0].config = serde_json::json!([]);
    assert!(invalid.validate().is_err());
}

#[test]
fn persists_groups_and_seeds_only_once() {
    let (directory, mut scheduler) = scheduler();
    let seed: Group = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/starter.json"
    )))
    .unwrap();
    assert_eq!(scheduler.snapshot().unwrap().groups, vec![seed.clone()]);
    scheduler.delete_group(&seed.id).unwrap();
    let mut created = group("", &[Outcome::Success, Outcome::FailOnce]);
    created.name = "  晚间演练  ".into();
    let mut saved = scheduler.save_group(created).unwrap();
    assert!(Uuid::parse_str(&saved.id).is_ok());
    assert_eq!(saved.name, "晚间演练");
    saved.items.reverse();
    scheduler.save_group(saved.clone()).unwrap();
    drop(scheduler);

    let mut scheduler =
        Scheduler::open(&directory.path().join("test.db"), local_time(10, 12, 1)).unwrap();
    assert_eq!(scheduler.snapshot().unwrap().groups, vec![saved.clone()]);
    scheduler.delete_group(&saved.id).unwrap();
    drop(scheduler);
    let scheduler =
        Scheduler::open(&directory.path().join("test.db"), local_time(10, 12, 2)).unwrap();
    assert!(scheduler.snapshot().unwrap().groups.is_empty());
}

#[test]
fn exhausts_retries_and_continues_in_queue_order_using_run_snapshot() {
    let (_directory, mut scheduler) = scheduler();
    let first = scheduler
        .save_group(group("first", &[Outcome::Fail, Outcome::Success]))
        .unwrap();
    scheduler
        .save_group(group("second", &[Outcome::FailOnce]))
        .unwrap();
    let now = local_time(10, 12, 0);
    scheduler.run_group("first", now).unwrap();
    assert!(scheduler.run_group("first", now).is_err());
    assert!(scheduler.delete_group("first").is_err());
    scheduler.run_group("second", now).unwrap();

    let mut edited = first.clone();
    edited.items.reverse();
    edited.retries = 0;
    scheduler.save_group(edited).unwrap();

    assert!(tick(&mut scheduler, now).unwrap());
    assert!(!tick(&mut scheduler, now + ATTEMPT_DURATION_MS - 1).unwrap());
    assert_eq!(
        scheduler.snapshot().unwrap().runs[0].status,
        RunStatus::Queued
    );
    for step in 1..=3 {
        assert!(tick(&mut scheduler, now + step * ATTEMPT_DURATION_MS).unwrap());
    }
    let snapshot = scheduler.snapshot().unwrap();
    let first_run = &snapshot.runs[1];
    assert_eq!(first_run.group, first);
    assert_eq!(first_run.trigger, Trigger::Manual);
    assert_eq!(first_run.status, RunStatus::Failed);
    assert_eq!(
        first_run
            .attempts
            .iter()
            .map(|attempt| (attempt.game_id.as_str(), attempt.number, attempt.status))
            .collect::<Vec<_>>(),
        vec![
            ("game-1", 1, AttemptStatus::Failed),
            ("game-1", 2, AttemptStatus::Failed),
            ("game-2", 1, AttemptStatus::Success)
        ]
    );
    let second_run = &snapshot.runs[0];
    assert_eq!(second_run.status, RunStatus::Running);
    assert_eq!(
        Some(second_run.attempts[0].started_at),
        first_run.finished_at
    );
    assert!(tick(&mut scheduler, now + 4 * ATTEMPT_DURATION_MS).unwrap());
    assert!(tick(&mut scheduler, now + 5 * ATTEMPT_DURATION_MS).unwrap());
    assert_eq!(
        scheduler.snapshot().unwrap().runs[0].status,
        RunStatus::Success
    );
}

#[test]
fn cancels_queued_and_running_records_without_starting_more_attempts() {
    let (_directory, mut scheduler) = scheduler();
    scheduler
        .save_group(group("first", &[Outcome::Fail, Outcome::Success]))
        .unwrap();
    scheduler
        .save_group(group("second", &[Outcome::Success]))
        .unwrap();
    let now = local_time(10, 12, 0);
    scheduler.run_group("first", now).unwrap();
    scheduler.run_group("second", now).unwrap();
    tick(&mut scheduler, now).unwrap();
    let snapshot = scheduler.snapshot().unwrap();
    let queued = &snapshot.runs[0].id;
    let running = &snapshot.runs[1].id;
    scheduler.cancel_run(queued, now + 100).unwrap();
    scheduler.cancel_run(running, now + 200).unwrap();
    assert!(scheduler.cancel_run(running, now + 300).is_err());
    assert!(!tick(&mut scheduler, now + ATTEMPT_DURATION_MS).unwrap());
    scheduler.delete_group("first").unwrap();
    let snapshot = scheduler.snapshot().unwrap();
    assert_eq!(snapshot.runs[0].status, RunStatus::Cancelled);
    assert!(snapshot.runs[0].attempts.is_empty());
    assert_eq!(snapshot.runs[1].status, RunStatus::Cancelled);
    assert_eq!(snapshot.runs[1].attempts.len(), 1);
    assert_eq!(
        snapshot.runs[1].attempts[0].status,
        AttemptStatus::Cancelled
    );
    assert_eq!(snapshot.runs[1].attempts[0].finished_at, Some(now + 200));
}

#[test]
fn local_minute_schedules_once_per_day_even_after_reopening() {
    let (directory, mut scheduler) = scheduler();
    let mut enabled = group("enabled", &[Outcome::Success]);
    enabled.enabled = true;
    scheduler.save_group(enabled).unwrap();
    scheduler
        .save_group(group("disabled", &[Outcome::Success]))
        .unwrap();
    assert!(!tick(&mut scheduler, local_time(10, 13, 1)).unwrap());
    assert!(!tick(&mut scheduler, local_time(11, 12, 59)).unwrap());

    let due = local_time(11, 13, 0);
    assert!(tick(&mut scheduler, due).unwrap());
    assert!(tick(&mut scheduler, due + ATTEMPT_DURATION_MS).unwrap());
    assert!(!tick(&mut scheduler, due + 10_000).unwrap());
    drop(scheduler);

    let mut scheduler = Scheduler::open(&directory.path().join("test.db"), due + 11_000).unwrap();
    assert!(!tick(&mut scheduler, due + 11_000).unwrap());
    assert!(tick(&mut scheduler, local_time(12, 13, 0)).unwrap());
    let runs = scheduler.snapshot().unwrap().runs;
    assert_eq!(runs.len(), 2);
    assert!(runs
        .iter()
        .all(|run| run.group.id == "enabled" && run.trigger == Trigger::Scheduled));
}

#[test]
fn overlapping_manual_run_consumes_the_daily_slot() {
    let (_directory, mut scheduler) = scheduler();
    let mut enabled = group("enabled", &[Outcome::Success]);
    enabled.enabled = true;
    scheduler.save_group(enabled).unwrap();
    let due = local_time(10, 13, 0);
    scheduler.run_group("enabled", due - 1).unwrap();
    assert!(tick(&mut scheduler, due).unwrap());
    assert!(tick(&mut scheduler, due + ATTEMPT_DURATION_MS).unwrap());
    assert!(!tick(&mut scheduler, due + 3_000).unwrap());
    let runs = scheduler.snapshot().unwrap().runs;
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].trigger, Trigger::Manual);
}

#[test]
fn reopening_interrupts_pending_records_and_keeps_attempt_results() {
    let (directory, mut scheduler) = scheduler();
    scheduler
        .save_group(group("first", &[Outcome::FailOnce]))
        .unwrap();
    scheduler
        .save_group(group("second", &[Outcome::Success]))
        .unwrap();
    let now = local_time(10, 12, 0);
    scheduler.run_group("first", now).unwrap();
    scheduler.run_group("second", now).unwrap();
    tick(&mut scheduler, now).unwrap();
    tick(&mut scheduler, now + ATTEMPT_DURATION_MS).unwrap();
    drop(scheduler);

    let reopened = now + 3_000;
    let mut scheduler = Scheduler::open(&directory.path().join("test.db"), reopened).unwrap();
    let snapshot = scheduler.snapshot().unwrap();
    assert_eq!(snapshot.runs[0].status, RunStatus::Interrupted);
    assert!(snapshot.runs[0].attempts.is_empty());
    let first = &snapshot.runs[1];
    assert_eq!(first.status, RunStatus::Interrupted);
    assert_eq!(first.finished_at, Some(reopened));
    assert_eq!(first.attempts[0].status, AttemptStatus::Failed);
    assert_eq!(first.attempts[1].status, AttemptStatus::Interrupted);
    assert_eq!(first.attempts[1].finished_at, Some(reopened));
    assert!(!tick(&mut scheduler, reopened).unwrap());
    scheduler.run_group("first", reopened).unwrap();
}

#[test]
fn snapshot_limits_finished_runs_without_discarding_stored_history() {
    let (_directory, mut scheduler) = scheduler();
    scheduler
        .save_group(group("first", &[Outcome::Success]))
        .unwrap();
    let now = local_time(10, 12, 0);
    let mut ids = Vec::new();
    for offset in 0..34 {
        scheduler.run_group("first", now + offset).unwrap();
        ids.push(scheduler.snapshot().unwrap().runs[0].id.clone());
        if offset < 33 {
            scheduler
                .cancel_run(ids.last().unwrap(), now + offset)
                .unwrap();
        }
    }
    let snapshot = scheduler.snapshot().unwrap();
    assert_eq!(snapshot.runs.len(), 31);
    assert_eq!(snapshot.runs[0].status, RunStatus::Queued);
    assert_eq!(snapshot.runs[0].id, ids[33]);
    assert_eq!(snapshot.runs[30].id, ids[3]);
    assert!(store::run(&scheduler.db, &ids[0]).unwrap().is_some());
}

#[test]
fn run_mode_is_explicit_and_legacy_rows_remain_readable() {
    let (directory, mut scheduler) = scheduler();
    scheduler
        .save_group(group("legacy", &[Outcome::Success]))
        .unwrap();
    let now = local_time(10, 12, 0);
    scheduler.run_group("legacy", now).unwrap();
    assert!(tick(&mut scheduler, now).unwrap());
    let running = &scheduler.snapshot().unwrap().runs[0].id;
    scheduler.cancel_run(running, now).unwrap();
    let mut snapshot = serde_json::to_value(scheduler.snapshot().unwrap()).unwrap();
    let record = &mut snapshot["runs"][0];
    assert_eq!(record["mode"], "rehearsal");

    record.as_object_mut().unwrap().remove("mode");
    record["attempts"][0]
        .as_object_mut()
        .unwrap()
        .remove("message");
    let legacy_group = &mut record["group"];
    legacy_group.as_object_mut().unwrap().remove("mode");
    legacy_group["items"][0]
        .as_object_mut()
        .unwrap()
        .remove("config");
    legacy_group["enabled"] = serde_json::json!(true);
    scheduler
        .db
        .execute(
            "UPDATE groups SET enabled = 1, data = ?1 WHERE id = 'legacy'",
            [legacy_group.to_string()],
        )
        .unwrap();
    scheduler
        .db
        .execute(
            "UPDATE runs SET status = 'cancelled', data = ?1",
            [record.to_string()],
        )
        .unwrap();
    drop(scheduler);

    let mut scheduler = Scheduler::open(&directory.path().join("test.db"), now).unwrap();
    let snapshot = serde_json::to_value(scheduler.snapshot().unwrap()).unwrap();
    assert_eq!(snapshot["runs"][0]["mode"], "rehearsal");
    assert_eq!(snapshot["runs"][0]["status"], "cancelled");
    assert_eq!(snapshot["runs"][0]["attempts"][0]["message"], "");
    let saved = scheduler.group("legacy").unwrap();
    assert_eq!(saved.mode, RunMode::Rehearsal);
    assert_eq!(saved.items[0].config, empty_config());
    assert_eq!(saved.items[0].task_id, None);
    assert!(tick(&mut scheduler, local_time(10, 13, 0)).unwrap());
    let snapshot = scheduler.snapshot().unwrap();
    assert_eq!(snapshot.runs[0].mode, RunMode::Rehearsal);
    assert_eq!(snapshot.runs[0].trigger, Trigger::Scheduled);
}

#[test]
fn wall_clock_jumps_do_not_change_attempt_duration() {
    let (_directory, mut scheduler) = scheduler();
    scheduler
        .save_group(group("retry", &[Outcome::FailOnce]))
        .unwrap();
    let now = local_time(10, 12, 0);
    scheduler.run_group("retry", now).unwrap();
    assert!(scheduler.tick_at(now, Duration::ZERO).unwrap());

    let almost_due = ATTEMPT_DURATION - Duration::from_millis(1);
    assert!(!scheduler.tick_at(now + 60_000, almost_due).unwrap());
    assert!(scheduler.tick_at(now - 60_000, ATTEMPT_DURATION).unwrap());
    let snapshot = scheduler.snapshot().unwrap();
    let attempts = &snapshot.runs[0].attempts;
    assert_eq!(attempts[0].status, AttemptStatus::Failed);
    assert_eq!(attempts[0].finished_at, Some(now));
    assert_eq!(attempts[1].started_at, now);
    assert_eq!(attempts[1].status, AttemptStatus::Running);

    assert!(!scheduler
        .tick_at(now - 59_000, ATTEMPT_DURATION + almost_due)
        .unwrap());
    assert!(scheduler
        .tick_at(now - 58_000, ATTEMPT_DURATION * 2)
        .unwrap());
    let snapshot = scheduler.snapshot().unwrap();
    assert_eq!(snapshot.runs[0].status, RunStatus::Success);
    assert_eq!(snapshot.runs[0].finished_at, Some(now));
    assert_eq!(snapshot.runs[0].attempts[1].finished_at, Some(now));
}

const LIVE_TEST_TIMEOUT: Duration = Duration::from_secs(5);

struct LiveCall {
    item: Item,
    cancel: Arc<AtomicBool>,
    progress: Sender<String>,
    complete: Sender<TaskResult>,
}

impl LiveCall {
    fn finish(self, scheduler: &mut Scheduler, success: bool, retryable: bool, message: &str) {
        self.complete
            .send(TaskResult {
                success,
                retryable,
                message: message.into(),
            })
            .unwrap();
        let worker = scheduler.live_worker.as_mut().unwrap();
        let deadline = Instant::now() + LIVE_TEST_TIMEOUT;
        while worker.result.is_none() {
            assert!(Instant::now() < deadline, "模拟插件线程未退出");
            worker.poll();
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn mock_live_scheduler() -> (TempDir, Scheduler, Receiver<LiveCall>) {
    let directory = tempfile::tempdir().unwrap();
    let (call, calls) = mpsc::channel();
    let scheduler = Scheduler::open_with_plugins(
        &directory.path().join("test.db"),
        local_time(10, 12, 0),
        |item| match item.task_id.as_deref() {
            Some("test-task") => Ok(()),
            _ => Err("此游戏任务不受支持。".into()),
        },
        Arc::new(move |item, cancel, progress| {
            let (complete, result) = mpsc::channel();
            call.send(LiveCall {
                item,
                cancel,
                progress,
                complete,
            })
            .unwrap();
            result.recv().unwrap()
        }),
    )
    .unwrap();
    (directory, scheduler, calls)
}

fn live_group(id: &str, game_count: usize) -> Group {
    let mut group = group(id, &vec![Outcome::Fail; game_count]);
    group.mode = RunMode::Live;
    for item in &mut group.items {
        item.task_id = Some("test-task".into());
        item.config = serde_json::json!({"value": 1});
    }
    group
}

fn save_profile(scheduler: &mut Scheduler, game_id: &str, name: &str, value: u32) -> Profile {
    scheduler
        .save_profile(
            Profile {
                id: String::new(),
                game_id: game_id.into(),
                name: name.into(),
                task_id: "test-task".into(),
                config: serde_json::json!({"value": value}),
            },
            &[],
        )
        .unwrap()
}

fn select_profile(item: &mut Item, profile: &Profile) {
    item.profile_id = Some(profile.id.clone());
    item.profile_name = Some(profile.name.clone());
    item.task_id = Some(profile.task_id.clone());
    item.config = profile.config.clone();
}

fn profiled_group(scheduler: &mut Scheduler, id: &str, game_count: usize) -> Group {
    let mut group = live_group(id, game_count);
    for item in &mut group.items {
        let profile = save_profile(scheduler, &item.game_id, id, 1);
        select_profile(item, &profile);
    }
    group
}

#[test]
fn profiles_preserve_legacy_groups_and_runs_and_protect_the_upgraded_schema() {
    for version in [1_u32, 2] {
        let (directory, mut scheduler, _calls) = mock_live_scheduler();
        let original = if version == 1 {
            group("legacy", &[Outcome::Success])
        } else {
            live_group("legacy", 1)
        };
        store::save_group(&scheduler.db, &original).unwrap();
        let now = local_time(10, 12, 0);
        scheduler.run_group(&original.id, now).unwrap();
        let run_id = scheduler.snapshot().unwrap().runs[0].id.clone();
        scheduler.cancel_run(&run_id, now).unwrap();
        scheduler.db.execute_batch("DROP TABLE profiles").unwrap();
        let validate_task = scheduler.validate_task;
        let execute_task = Arc::clone(&scheduler.execute_task);
        let path = directory.path().join("test.db");
        drop(scheduler);

        let mut scheduler =
            Scheduler::open_with_plugins(&path, now, validate_task, execute_task).unwrap();
        let data_version = |db: &Connection| {
            db.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))
                .unwrap()
        };
        assert_eq!(data_version(&scheduler.db), version);
        let snapshot = scheduler.snapshot().unwrap();
        assert!(snapshot.profiles.is_empty());
        assert_eq!(snapshot.runs[0].id, run_id);
        assert_eq!(snapshot.runs[0].group, original);
        assert_eq!(scheduler.save_group(original.clone()).unwrap(), original);
        assert!(original.items[0].profile_id.is_none());
        assert!(original.items[0].overrides.is_empty());
        let live = profiled_group(&mut scheduler, "new-live", 1);
        scheduler.save_group(live).unwrap();
        assert_eq!(data_version(&scheduler.db), 3);
        drop(scheduler);

        let scheduler = Scheduler::open(&path, now).unwrap();
        assert_eq!(data_version(&scheduler.db), 3);
        let snapshot = scheduler.snapshot().unwrap();
        assert_eq!(snapshot.profiles.len(), 1);
        assert_eq!(snapshot.runs[0].group, original);
        assert_eq!(snapshot.runs[0].status, RunStatus::Cancelled);
    }
}

#[test]
fn rejects_invalid_profiles_and_forged_group_references() {
    let (_directory, mut scheduler, _calls) = mock_live_scheduler();
    let primary = save_profile(&mut scheduler, "game-1", "  日常  ", 1);
    assert!(Uuid::parse_str(&primary.id).is_ok());
    assert_eq!(primary.name, "日常");
    let other_game = save_profile(&mut scheduler, "game-2", "日常", 1);
    let mut candidate = primary.clone();
    candidate.id.clear();
    assert!(scheduler.save_profile(candidate.clone(), &[]).is_err());
    candidate.name = "配置\n表".into();
    assert!(scheduler.save_profile(candidate.clone(), &[]).is_err());
    candidate.name = "新任务表".into();
    candidate.task_id = "unknown-task".into();
    assert!(scheduler.save_profile(candidate.clone(), &[]).is_err());
    candidate.task_id = primary.task_id.clone();
    candidate.id = "not-an-existing-profile".into();
    assert!(scheduler.save_profile(candidate, &[]).is_err());
    let mut change_game = primary.clone();
    change_game.game_id = other_game.game_id.clone();
    assert!(scheduler.save_profile(change_game, &[]).is_err());

    let mut live = live_group("actual", 1);
    assert!(scheduler.save_group(live.clone()).is_err());
    select_profile(&mut live.items[0], &other_game);
    assert!(scheduler.save_group(live.clone()).is_err());
    select_profile(&mut live.items[0], &primary);
    live.items[0].profile_name = Some("伪造名称".into());
    assert!(scheduler.save_group(live.clone()).is_err());
    live.items[0].profile_name = Some(primary.name.clone());
    live.items[0].config = serde_json::json!({"value": 22});
    assert!(scheduler.save_group(live.clone()).is_err());
    select_profile(&mut live.items[0], &primary);
    live.items[0]
        .overrides
        .insert("0".into(), primary.id.clone());
    assert!(scheduler.save_group(live.clone()).is_err());
    live.items[0].overrides.clear();
    live.items[0]
        .overrides
        .insert("7".into(), other_game.id.clone());
    assert!(scheduler.save_group(live.clone()).is_err());
    live.items[0].overrides.clear();
    assert_eq!(scheduler.save_group(live.clone()).unwrap(), live);
}

#[test]
fn profile_edits_propagate_atomically_to_groups_and_respect_references() {
    let (_directory, mut scheduler, _calls) = mock_live_scheduler();
    let original = save_profile(&mut scheduler, "game-1", "共用任务表", 1);
    let mut first = live_group("first", 1);
    first.name = "第一组".into();
    select_profile(&mut first.items[0], &original);
    let mut second = first.clone();
    second.id = "second".into();
    second.name = "第二组".into();
    second.enabled = true;
    scheduler.save_group(first.clone()).unwrap();
    scheduler
        .save_scheduled(second.clone(), &vec![second.clone(); 7])
        .unwrap();

    let error = scheduler.delete_profile(&original.id).unwrap_err();
    assert!(error.contains(&first.name) && error.contains(&second.name));
    let mut updated = original.clone();
    updated.name = "更新任务表".into();
    updated.config = serde_json::json!({"value": 2});
    assert!(scheduler
        .save_profile(updated.clone(), std::slice::from_ref(&first.id))
        .is_err());
    assert!(scheduler
        .save_profile(updated.clone(), &[first.id.clone(), second.id.clone()])
        .is_err());
    let error = scheduler.save_profile(updated.clone(), &[]).unwrap_err();
    assert!(error.contains(&second.name));
    scheduler
        .db
        .execute_batch(
            "CREATE TEMP TRIGGER reject_group_edit BEFORE UPDATE ON groups
             WHEN NEW.id = 'second' BEGIN SELECT RAISE(ABORT, 'test rollback'); END;",
        )
        .unwrap();
    let error = scheduler
        .save_profile(updated.clone(), std::slice::from_ref(&second.id))
        .unwrap_err();
    assert!(error.contains("test rollback"));
    assert_eq!(scheduler.snapshot().unwrap().profiles, vec![original]);
    assert_eq!(scheduler.group(&first.id).unwrap(), first);
    assert_eq!(scheduler.group(&second.id).unwrap(), second);
    scheduler
        .db
        .execute_batch("DROP TRIGGER reject_group_edit")
        .unwrap();

    assert_eq!(
        scheduler
            .save_profile(updated.clone(), std::slice::from_ref(&second.id))
            .unwrap(),
        updated
    );
    for mut group in [first, second] {
        select_profile(&mut group.items[0], &updated);
        assert_eq!(scheduler.group(&group.id).unwrap(), group);
        scheduler.delete_group(&group.id).unwrap();
    }
    scheduler.delete_profile(&updated.id).unwrap();
    assert!(scheduler.snapshot().unwrap().profiles.is_empty());
}

#[test]
fn scheduled_runs_use_the_weekday_profile_and_validate_all_seven_confirmations() {
    let (_directory, mut scheduler, calls) = mock_live_scheduler();
    let default = save_profile(&mut scheduler, "game-1", "平日", 1);
    let mut monday = save_profile(&mut scheduler, "game-1", "星期一", 2);
    let mut live = live_group("", 1);
    live.name = "  每日组  ".into();
    live.enabled = true;
    select_profile(&mut live.items[0], &default);
    live.items[0]
        .overrides
        .insert("1".into(), monday.id.clone());
    let mut base = live.clone();
    base.items[0].overrides.clear();
    let mut confirmed_week = vec![base.clone(); 7];
    select_profile(&mut confirmed_week[0].items[0], &monday);
    assert!(scheduler.save_group(live.clone()).is_err());
    assert!(scheduler
        .save_scheduled(live.clone(), &confirmed_week[1..])
        .is_err());
    monday.config = serde_json::json!({"value": 3});
    scheduler.save_profile(monday.clone(), &[]).unwrap();
    assert!(scheduler
        .save_scheduled(live.clone(), &confirmed_week)
        .is_err());
    select_profile(&mut confirmed_week[0].items[0], &monday);
    let saved = scheduler.save_scheduled(live, &confirmed_week).unwrap();
    assert_eq!(saved.name, "每日组");
    let error = scheduler.delete_profile(&monday.id).unwrap_err();
    assert!(error.contains(&saved.name));
    let mut renamed = monday.clone();
    renamed.name = "新星期一".into();
    assert!(scheduler.save_profile(renamed.clone(), &[]).is_err());

    let monday_due = local_time(12, 13, 0);
    assert!(tick(&mut scheduler, monday_due).unwrap());
    let first = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(
        first.item.profile_name.as_deref(),
        Some(monday.name.as_str())
    );
    assert_eq!(first.item.config, monday.config);
    assert!(first.item.overrides.is_empty());
    scheduler
        .save_profile(renamed, std::slice::from_ref(&saved.id))
        .unwrap();
    first.finish(&mut scheduler, true, false, "完成");
    assert!(tick(&mut scheduler, monday_due + 1).unwrap());

    let tuesday_due = local_time(13, 13, 0);
    assert!(tick(&mut scheduler, tuesday_due).unwrap());
    let second = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(second.item.profile_id.as_deref(), Some(default.id.as_str()));
    second.finish(&mut scheduler, true, false, "完成");
    assert!(tick(&mut scheduler, tuesday_due + 1).unwrap());
    let runs = scheduler.snapshot().unwrap().runs;
    assert_eq!(runs[1].group.items[0].profile_name, Some(monday.name));
    assert_eq!(runs[1].group.items[0].config, monday.config);
    assert_eq!(scheduler.group(&saved.id).unwrap(), saved);
}

#[test]
fn manual_confirmation_rejects_changed_override_and_crossing_midnight() {
    let (_directory, mut scheduler, _calls) = mock_live_scheduler();
    let default = save_profile(&mut scheduler, "game-1", "默认", 1);
    let mut monday = save_profile(&mut scheduler, "game-1", "星期一", 2);
    let mut live = live_group("manual", 1);
    select_profile(&mut live.items[0], &default);
    live.items[0]
        .overrides
        .insert("1".into(), monday.id.clone());
    let live = scheduler.save_group(live).unwrap();
    let mut confirmed = live.clone();
    confirmed.items[0].overrides.clear();
    select_profile(&mut confirmed.items[0], &monday);

    let before_midnight = local_time(12, 23, 59);
    let after_midnight = local_time(13, 0, 0);
    assert!(scheduler
        .enqueue_for_day(&live.id, after_midnight, Some(&live), Some(&confirmed))
        .is_err());
    monday.config = serde_json::json!({"value": 3});
    scheduler.save_profile(monday.clone(), &[]).unwrap();
    assert_eq!(scheduler.group(&live.id).unwrap(), live);
    assert!(scheduler
        .enqueue_for_day(&live.id, before_midnight, Some(&live), Some(&confirmed))
        .is_err());
    select_profile(&mut confirmed.items[0], &monday);
    scheduler
        .enqueue_for_day(&live.id, before_midnight, Some(&live), Some(&confirmed))
        .unwrap();

    monday.name = "改名后的星期一".into();
    monday.config = serde_json::json!({"value": 4});
    scheduler.save_profile(monday, &[]).unwrap();
    let snapshot = scheduler.snapshot().unwrap();
    assert_eq!(snapshot.runs[0].status, RunStatus::Queued);
    assert_eq!(snapshot.runs[0].group, confirmed);
}

#[test]
fn manual_live_run_requires_confirmation_of_current_group_and_selection() {
    let (_directory, mut scheduler, calls) = mock_live_scheduler();
    let outdated = profiled_group(&mut scheduler, "manual-live", 1);
    let outdated = scheduler.save_group(outdated).unwrap();
    let mut profile = scheduler.snapshot().unwrap().profiles.remove(0);
    profile.config = serde_json::json!({"value": 2});
    scheduler.save_profile(profile, &[]).unwrap();
    let group = scheduler.group(&outdated.id).unwrap();

    let now = local_time(10, 12, 0);
    assert!(scheduler
        .enqueue_for_day(&group.id, now, None, None)
        .is_err());
    assert!(scheduler
        .enqueue_for_day(&group.id, now, Some(&outdated), Some(&group))
        .is_err());
    assert!(scheduler
        .enqueue_for_day(&group.id, now, Some(&group), Some(&outdated))
        .is_err());
    assert!(scheduler.snapshot().unwrap().runs.is_empty());
    scheduler
        .enqueue_for_day(&group.id, now, Some(&group), Some(&group))
        .unwrap();
    let runs = scheduler.snapshot().unwrap().runs;
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].group, group);
    assert_eq!(runs[0].mode, RunMode::Live);
    assert_eq!(runs[0].trigger, Trigger::Manual);
    assert_eq!(runs[0].status, RunStatus::Queued);
    assert!(calls.try_recv().is_err());
}

#[test]
fn valid_live_group_queues_at_its_local_minute_once_per_day_across_restarts() {
    let (directory, mut scheduler, calls) = mock_live_scheduler();
    let mut enabled = profiled_group(&mut scheduler, "scheduled-live", 1);
    enabled.enabled = true;
    scheduler
        .save_scheduled(enabled.clone(), &vec![enabled.clone(); 7])
        .unwrap();
    scheduler
        .save_group(group("busy", &[Outcome::Success]))
        .unwrap();

    let due = local_time(10, 13, 0);
    scheduler.run_group("busy", due - 1).unwrap();
    assert!(tick(&mut scheduler, due - 1).unwrap());
    assert_eq!(scheduler.snapshot().unwrap().runs.len(), 1);
    assert!(tick(&mut scheduler, due).unwrap());
    let queued = scheduler.snapshot().unwrap().runs.remove(0);
    assert_eq!(queued.group, enabled);
    assert_eq!(queued.mode, RunMode::Live);
    assert_eq!(queued.trigger, Trigger::Scheduled);
    assert_eq!(queued.status, RunStatus::Queued);
    assert!(queued.attempts.is_empty());
    assert!(scheduler.live_worker.is_none());

    let started = due - 1 + ATTEMPT_DURATION_MS;
    assert!(tick(&mut scheduler, started).unwrap());
    let call = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(call.item, enabled.items[0]);
    call.finish(&mut scheduler, true, false, "完成");
    assert!(tick(&mut scheduler, started + 1).unwrap());
    assert!(!tick(&mut scheduler, started + 2).unwrap());

    let validate_task = scheduler.validate_task;
    let execute_task = Arc::clone(&scheduler.execute_task);
    drop(scheduler);
    let reopened = started + 3;
    let mut scheduler = Scheduler::open_with_plugins(
        &directory.path().join("test.db"),
        reopened,
        validate_task,
        execute_task,
    )
    .unwrap();
    assert!(!tick(&mut scheduler, reopened).unwrap());
    let runs = scheduler.snapshot().unwrap().runs;
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].id, queued.id);
    assert_eq!(runs[0].status, RunStatus::Success);

    let next_due = local_time(11, 13, 0);
    assert!(!tick(&mut scheduler, next_due - 1).unwrap());
    assert!(tick(&mut scheduler, next_due).unwrap());
    let call = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(call.item, enabled.items[0]);
    call.finish(&mut scheduler, true, false, "完成");
    assert!(tick(&mut scheduler, next_due + 1).unwrap());
    let runs = scheduler.snapshot().unwrap().runs;
    assert_eq!(runs.len(), 3);
    assert_ne!(runs[0].id, queued.id);
    assert_eq!(runs[0].group, enabled);
    assert_eq!(runs[0].mode, RunMode::Live);
    assert_eq!(runs[0].trigger, Trigger::Scheduled);
    assert_eq!(runs[0].status, RunStatus::Success);
}

#[test]
fn live_progress_and_retries_follow_plugin_results_using_the_run_snapshot() {
    let (_directory, mut scheduler, calls) = mock_live_scheduler();
    let group = profiled_group(&mut scheduler, "live", 3);
    let group = scheduler.save_group(group).unwrap();
    let now = local_time(10, 12, 0);
    scheduler.run_group(&group.id, now).unwrap();
    let mut profile = scheduler.snapshot().unwrap().profiles.remove(0);
    profile.config = serde_json::json!({"value": 2});
    scheduler.save_profile(profile, &[]).unwrap();
    let mut group = scheduler.group(&group.id).unwrap();
    group.items.reverse();
    scheduler.save_group(group).unwrap();

    tick(&mut scheduler, now).unwrap();
    let first = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(first.item.game_id, "game-1");
    assert_eq!(first.item.config, serde_json::json!({"value": 1}));
    first.progress.send("正在执行真实任务".into()).unwrap();
    assert!(tick(&mut scheduler, now + ATTEMPT_DURATION_MS * 2).unwrap());
    let snapshot = scheduler.snapshot().unwrap();
    assert_eq!(snapshot.runs[0].mode, RunMode::Live);
    assert_eq!(snapshot.runs[0].attempts.len(), 1);
    let attempt = &snapshot.runs[0].attempts[0];
    assert_eq!(attempt.status, AttemptStatus::Running);
    assert_eq!(attempt.message, "正在执行真实任务");

    first.finish(&mut scheduler, false, true, "临时失败");
    tick(&mut scheduler, now + ATTEMPT_DURATION_MS * 2 + 1).unwrap();
    let retry = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(retry.item.game_id, "game-1");
    retry.finish(&mut scheduler, true, false, "完成");
    tick(&mut scheduler, now + ATTEMPT_DURATION_MS * 2 + 2).unwrap();
    let second = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(second.item.game_id, "game-2");
    second.finish(&mut scheduler, false, false, "不可重试");
    tick(&mut scheduler, now + ATTEMPT_DURATION_MS * 2 + 3).unwrap();
    let third = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(third.item.game_id, "game-3");
    third.finish(&mut scheduler, true, false, "完成");
    tick(&mut scheduler, now + ATTEMPT_DURATION_MS * 2 + 4).unwrap();

    let snapshot = scheduler.snapshot().unwrap();
    let run = &snapshot.runs[0];
    assert_eq!(run.status, RunStatus::Failed);
    assert_eq!(run.attempts.len(), 4);
    assert_eq!(run.attempts[0].message, "临时失败");
    assert_eq!(run.attempts[0].retryable, Some(true));
    assert_eq!(run.attempts[1].number, 2);
    assert_eq!(run.attempts[1].status, AttemptStatus::Success);
    assert_eq!(run.attempts[2].message, "不可重试");
    assert_eq!(run.attempts[2].retryable, Some(false));
}

#[test]
fn cancelled_live_worker_blocks_the_queue_until_it_exits_and_cannot_overwrite_the_record() {
    let (_directory, mut scheduler, calls) = mock_live_scheduler();
    let first = profiled_group(&mut scheduler, "first", 2);
    let second = profiled_group(&mut scheduler, "second", 1);
    scheduler.save_group(first).unwrap();
    scheduler.save_group(second).unwrap();
    let now = local_time(10, 12, 0);
    scheduler.run_group("first", now).unwrap();
    scheduler.run_group("second", now).unwrap();
    tick(&mut scheduler, now).unwrap();
    let first = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    let first_id = scheduler.snapshot().unwrap().runs[1].id.clone();
    scheduler.cancel_run(&first_id, now + 1).unwrap();
    assert!(first.cancel.load(Ordering::Acquire));
    assert!(!tick(&mut scheduler, now + ATTEMPT_DURATION_MS * 2).unwrap());
    assert_eq!(
        scheduler.snapshot().unwrap().runs[0].status,
        RunStatus::Queued
    );

    first.finish(&mut scheduler, true, false, "迟到的成功结果");
    tick(&mut scheduler, now + ATTEMPT_DURATION_MS * 2 + 1).unwrap();
    let second = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(second.item.game_id, "game-1");
    second.finish(&mut scheduler, true, false, "完成");
    tick(&mut scheduler, now + ATTEMPT_DURATION_MS * 2 + 2).unwrap();
    let snapshot = scheduler.snapshot().unwrap();
    assert_eq!(snapshot.runs[0].status, RunStatus::Success);
    let cancelled = &snapshot.runs[1];
    assert_eq!(cancelled.status, RunStatus::Cancelled);
    assert_eq!(cancelled.attempts.len(), 1);
    assert_eq!(cancelled.attempts[0].status, AttemptStatus::Cancelled);
    assert_eq!(cancelled.attempts[0].message, "真实任务已取消。");
}

#[test]
fn rejects_unsupported_live_items_and_cannot_change_a_saved_groups_mode() {
    let (_directory, mut scheduler, calls) = mock_live_scheduler();
    let mut invalid = live_group("unsupported", 2);
    invalid.items[1].task_id = None;
    invalid.enabled = true;
    assert!(scheduler.save_group(invalid.clone()).is_err());
    let existing = profiled_group(&mut scheduler, "existing", 1);
    let mut existing = scheduler.save_group(existing).unwrap();
    existing.mode = RunMode::Rehearsal;
    assert!(scheduler.save_group(existing).is_err());
    let mut seed = scheduler.group("morning").unwrap();
    seed.mode = RunMode::Live;
    seed.items
        .iter_mut()
        .for_each(|item| item.task_id = Some("test-task".into()));
    assert!(scheduler.save_group(seed).is_err());

    // 模拟保存后插件支持项变化导致原有配置失效。
    store::save_group(&scheduler.db, &invalid).unwrap();
    let due = local_time(10, 13, 0);
    assert!(scheduler.run_group(&invalid.id, due).is_err());
    assert!(tick(&mut scheduler, due).unwrap());
    assert!(!tick(&mut scheduler, due + 1).unwrap());
    let snapshot = scheduler.snapshot().unwrap();
    let invalid_run = &snapshot.runs[0];
    assert_eq!(invalid_run.mode, RunMode::Live);
    assert_eq!(invalid_run.trigger, Trigger::Scheduled);
    assert_eq!(invalid_run.status, RunStatus::Failed);
    assert_eq!(invalid_run.attempts[0].game_id, "game-2");
    assert_eq!(invalid_run.attempts[0].message, "此游戏任务不受支持。");
    assert!(scheduler.live_worker.is_none());
    assert!(calls.try_recv().is_err());
    invalid.enabled = false;
    let mut changed = invalid.clone();
    changed.name.push_str("修改");
    assert!(scheduler.save_group(changed).is_err());
    assert_eq!(scheduler.save_group(invalid.clone()).unwrap(), invalid);
    assert!(scheduler.run_group(&invalid.id, due + 2).is_err());
    invalid.enabled = true;
    assert!(scheduler.save_group(invalid).is_err());
    assert!(calls.try_recv().is_err());
}

#[test]
fn completed_live_result_survives_failed_update_without_replaying_the_plugin() {
    let (_directory, mut scheduler, calls) = mock_live_scheduler();
    let group = profiled_group(&mut scheduler, "live", 2);
    scheduler.save_group(group).unwrap();
    let now = local_time(10, 12, 0);
    scheduler.run_group("live", now).unwrap();
    assert!(tick(&mut scheduler, now).unwrap());
    let first = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(first.item.game_id, "game-1");
    first.finish(&mut scheduler, true, false, "第一项完成");

    scheduler
        .db
        .execute_batch(
            "CREATE TEMP TRIGGER block_live_result BEFORE UPDATE ON runs
         BEGIN SELECT RAISE(ABORT, 'test write failure'); END;",
        )
        .unwrap();
    let error = tick(&mut scheduler, now + 1).unwrap_err();
    assert!(error.contains("test write failure"));
    let snapshot = scheduler.snapshot().unwrap();
    let run = &snapshot.runs[0];
    assert_eq!(run.status, RunStatus::Running);
    assert_eq!(run.attempts.len(), 1);
    assert_eq!(run.attempts[0].status, AttemptStatus::Running);
    assert!(calls.try_recv().is_err());
    scheduler
        .db
        .execute_batch("DROP TRIGGER block_live_result")
        .unwrap();

    assert!(tick(&mut scheduler, now + 2).unwrap());
    let second = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(second.item.game_id, "game-2");
    second.finish(&mut scheduler, true, false, "第二项完成");
    assert!(tick(&mut scheduler, now + 3).unwrap());
    assert!(!tick(&mut scheduler, now + 4).unwrap());
    let snapshot = scheduler.snapshot().unwrap();
    let run = &snapshot.runs[0];
    assert_eq!(run.status, RunStatus::Success);
    assert_eq!(run.attempts.len(), 2);
    assert_eq!(run.attempts[0].status, AttemptStatus::Success);
    assert_eq!(run.attempts[0].message, "第一项完成");
    assert_eq!(run.attempts[1].status, AttemptStatus::Success);
    assert_eq!(run.attempts[1].message, "第二项完成");
    assert!(calls.try_recv().is_err());
}

#[test]
fn live_execution_waits_for_database_changes_and_shutdown_signals_the_worker() {
    let (_directory, mut scheduler, calls) = mock_live_scheduler();
    let group = profiled_group(&mut scheduler, "live", 2);
    scheduler.save_group(group).unwrap();
    let now = local_time(10, 12, 0);
    scheduler.run_group("live", now).unwrap();
    scheduler
        .db
        .execute_batch(
            "CREATE TEMP TRIGGER block_live BEFORE UPDATE ON runs
         BEGIN SELECT RAISE(ABORT, 'test write failure'); END;",
        )
        .unwrap();
    assert!(tick(&mut scheduler, now).is_err());
    assert!(scheduler.live_worker.is_none());
    assert_eq!(
        scheduler.snapshot().unwrap().runs[0].status,
        RunStatus::Queued
    );
    scheduler
        .db
        .execute_batch("DROP TRIGGER block_live")
        .unwrap();

    tick(&mut scheduler, now + 1).unwrap();
    let call = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    scheduler.shutdown();
    assert!(call.cancel.load(Ordering::Acquire));
    call.finish(&mut scheduler, false, true, "取消");
    assert!(!tick(&mut scheduler, now + 2).unwrap());
    assert_eq!(scheduler.snapshot().unwrap().runs[0].attempts.len(), 1);
    assert!(calls.try_recv().is_err());
}
