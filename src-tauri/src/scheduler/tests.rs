use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    time::{Duration, Instant},
};

use rusqlite::params;
use serde_json::json;
use tempfile::TempDir;

use super::*;

fn tick(scheduler: &mut Scheduler, now: i64) -> Result<bool> {
    scheduler.tick(now)
}

fn local_time(day: u32, hour: u32, minute: u32) -> i64 {
    Local
        .with_ymd_and_hms(2031, 5, day, hour, minute, 0)
        .single()
        .unwrap()
        .timestamp_millis()
}

fn live_group(id: &str, game_count: usize) -> Group {
    Group {
        id: id.to_owned(),
        name: "日常组".to_owned(),
        time: "13:00".to_owned(),
        enabled: false,
        retries: 1,
        mode: RunMode::Live,
        items: (1..=game_count)
            .map(|index| Item {
                game_id: format!("game-{index}"),
                task_id: Some("test-task".into()),
                config: json!({"value": 1}),
                profile_id: None,
                profile_name: None,
                overrides: Default::default(),
            })
            .collect(),
    }
}

fn starter() -> Value {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/starter.json"
    )))
    .unwrap()
}

fn insert_group_fixture(db: &Connection, group: &Value) {
    db.execute(
        "INSERT INTO groups (id, enabled, start_time, data) VALUES (?1, ?2, ?3, ?4)",
        params![
            group["id"].as_str().unwrap(),
            group["enabled"].as_bool().unwrap(),
            group["time"].as_str().unwrap(),
            group.to_string()
        ],
    )
    .unwrap();
}

fn insert_run_fixture(db: &Connection, run: &Value) {
    db.execute(
        "INSERT INTO runs (id, group_id, status, data) VALUES (?1, ?2, ?3, ?4)",
        params![
            run["id"].as_str().unwrap(),
            run["group"]["id"].as_str().unwrap(),
            run["status"].as_str().unwrap(),
            run.to_string()
        ],
    )
    .unwrap();
}

fn stored_json(db: &Connection, table: &str, id: &str) -> Value {
    let record: String = db
        .query_row(
            &format!("SELECT data FROM {table} WHERE id = ?1"),
            [id],
            |row| row.get(0),
        )
        .unwrap();
    serde_json::from_str(&record).unwrap()
}

#[test]
fn validates_group_inputs() {
    let valid = live_group("known-group", 1);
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
fn starts_empty_and_persists_created_edited_and_deleted_groups() {
    let (directory, mut scheduler, _calls) = mock_live_scheduler();
    let snapshot = scheduler.snapshot().unwrap();
    assert!(snapshot.groups.is_empty());
    assert!(snapshot.runs.is_empty());
    assert!(snapshot.profiles.is_empty());
    assert!(!store::group_exists(&scheduler.db, "morning").unwrap());
    assert!(!tick(&mut scheduler, local_time(10, 6, 0)).unwrap());
    let mut created = profiled_group(&mut scheduler, "evening", 2);
    created.id.clear();
    created.name = "  晚间任务  ".into();
    let mut saved = scheduler.save_group(created).unwrap();
    assert!(Uuid::parse_str(&saved.id).is_ok());
    assert_eq!(saved.name, "晚间任务");
    saved.items.reverse();
    scheduler.save_group(saved.clone()).unwrap();

    let path = directory.path().join("test.db");
    let mut scheduler = reopen_mock_scheduler(scheduler, &path, local_time(10, 12, 1));
    assert_eq!(scheduler.snapshot().unwrap().groups, vec![saved.clone()]);
    scheduler.delete_group(&saved.id).unwrap();
    drop(scheduler);
    let scheduler = Scheduler::open(&path, local_time(10, 12, 2)).unwrap();
    assert!(scheduler.snapshot().unwrap().groups.is_empty());
    assert!(!store::group_exists(&scheduler.db, "morning").unwrap());
}

#[test]
fn exhausts_retries_and_continues_in_queue_order_using_run_snapshot() {
    let (_directory, mut scheduler, calls) = mock_live_scheduler();
    let first = profiled_group(&mut scheduler, "first", 2);
    let first = scheduler.save_group(first).unwrap();
    let second = profiled_group(&mut scheduler, "second", 1);
    scheduler.save_group(second.clone()).unwrap();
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
    let call = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert!(!tick(&mut scheduler, now + 10_000).unwrap());
    assert_eq!(
        scheduler.snapshot().unwrap().runs[0].status,
        RunStatus::Queued
    );
    assert_eq!(call.item, first.items[0]);
    call.finish(&mut scheduler, false, true, "失败");
    assert!(tick(&mut scheduler, now + 10_001).unwrap());
    let retry = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(retry.item, first.items[0]);
    retry.finish(&mut scheduler, false, true, "重试后仍失败");
    assert!(tick(&mut scheduler, now + 10_002).unwrap());
    let next = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(next.item, first.items[1]);
    next.finish(&mut scheduler, true, false, "完成");
    assert!(tick(&mut scheduler, now + 10_003).unwrap());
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
    let call = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(call.item, second.items[0]);
    call.finish(&mut scheduler, false, true, "临时失败");
    assert!(tick(&mut scheduler, now + 10_004).unwrap());
    let retry = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(retry.item, second.items[0]);
    retry.finish(&mut scheduler, true, false, "完成");
    assert!(tick(&mut scheduler, now + 10_005).unwrap());
    assert_eq!(
        scheduler.snapshot().unwrap().runs[0].status,
        RunStatus::Success
    );
}

#[test]
fn cancels_queued_and_running_records_without_starting_more_attempts() {
    let (_directory, mut scheduler, calls) = mock_live_scheduler();
    let first = profiled_group(&mut scheduler, "first", 2);
    let second = profiled_group(&mut scheduler, "second", 1);
    scheduler.save_group(first).unwrap();
    scheduler.save_group(second).unwrap();
    let now = local_time(10, 12, 0);
    scheduler.run_group("first", now).unwrap();
    scheduler.run_group("second", now).unwrap();
    tick(&mut scheduler, now).unwrap();
    let call = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    let snapshot = scheduler.snapshot().unwrap();
    let queued = &snapshot.runs[0].id;
    let running = &snapshot.runs[1].id;
    scheduler.cancel_run(queued, now + 100).unwrap();
    scheduler.cancel_run(running, now + 200).unwrap();
    assert!(scheduler.cancel_run(running, now + 300).is_err());
    assert!(call.cancel.load(Ordering::Acquire));
    assert!(!tick(&mut scheduler, now + 10_000).unwrap());
    call.finish(&mut scheduler, true, false, "迟到的成功结果");
    assert!(!tick(&mut scheduler, now + 10_001).unwrap());
    assert!(calls.try_recv().is_err());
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
    let (directory, mut scheduler, calls) = mock_live_scheduler();
    let mut enabled = profiled_group(&mut scheduler, "enabled", 1);
    enabled.enabled = true;
    scheduler
        .save_scheduled(enabled.clone(), &vec![enabled; 7])
        .unwrap();
    let disabled = profiled_group(&mut scheduler, "disabled", 1);
    scheduler.save_group(disabled).unwrap();
    assert!(!tick(&mut scheduler, local_time(10, 13, 1)).unwrap());
    assert!(!tick(&mut scheduler, local_time(11, 12, 59)).unwrap());

    let due = local_time(11, 13, 0);
    assert!(tick(&mut scheduler, due).unwrap());
    calls
        .recv_timeout(LIVE_TEST_TIMEOUT)
        .unwrap()
        .finish(&mut scheduler, true, false, "完成");
    assert!(tick(&mut scheduler, due + 1).unwrap());
    assert!(!tick(&mut scheduler, due + 10_000).unwrap());

    let mut scheduler =
        reopen_mock_scheduler(scheduler, &directory.path().join("test.db"), due + 11_000);
    assert!(!tick(&mut scheduler, due + 11_000).unwrap());
    let next_due = local_time(12, 13, 0);
    assert!(tick(&mut scheduler, next_due).unwrap());
    calls
        .recv_timeout(LIVE_TEST_TIMEOUT)
        .unwrap()
        .finish(&mut scheduler, true, false, "完成");
    assert!(tick(&mut scheduler, next_due + 1).unwrap());
    let runs = scheduler.snapshot().unwrap().runs;
    assert_eq!(runs.len(), 2);
    assert!(runs
        .iter()
        .all(|run| run.group.id == "enabled" && run.trigger == Trigger::Scheduled));
}

#[test]
fn overlapping_manual_run_consumes_the_daily_slot() {
    let (_directory, mut scheduler, calls) = mock_live_scheduler();
    let mut enabled = profiled_group(&mut scheduler, "enabled", 1);
    enabled.enabled = true;
    scheduler
        .save_scheduled(enabled.clone(), &vec![enabled; 7])
        .unwrap();
    let due = local_time(10, 13, 0);
    scheduler.run_group("enabled", due - 1).unwrap();
    assert!(tick(&mut scheduler, due).unwrap());
    calls
        .recv_timeout(LIVE_TEST_TIMEOUT)
        .unwrap()
        .finish(&mut scheduler, true, false, "完成");
    assert!(tick(&mut scheduler, due + 1).unwrap());
    assert!(!tick(&mut scheduler, due + 3_000).unwrap());
    let runs = scheduler.snapshot().unwrap().runs;
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].trigger, Trigger::Manual);
}

#[test]
fn reopening_interrupts_pending_records_and_keeps_attempt_results() {
    let (directory, mut scheduler, calls) = mock_live_scheduler();
    let first = profiled_group(&mut scheduler, "first", 1);
    let second = profiled_group(&mut scheduler, "second", 1);
    scheduler.save_group(first).unwrap();
    scheduler.save_group(second).unwrap();
    let now = local_time(10, 12, 0);
    scheduler.run_group("first", now).unwrap();
    scheduler.run_group("second", now).unwrap();
    tick(&mut scheduler, now).unwrap();
    calls
        .recv_timeout(LIVE_TEST_TIMEOUT)
        .unwrap()
        .finish(&mut scheduler, false, true, "临时失败");
    tick(&mut scheduler, now + 1).unwrap();
    let running = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    let reopened = now + 3_000;
    let mut scheduler =
        reopen_mock_scheduler(scheduler, &directory.path().join("test.db"), reopened);
    assert!(running.cancel.load(Ordering::Acquire));
    running
        .complete
        .send(TaskResult {
            success: true,
            retryable: false,
            message: "退出后的结果".into(),
        })
        .unwrap();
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
    let (_directory, mut scheduler, _calls) = mock_live_scheduler();
    let first = profiled_group(&mut scheduler, "first", 1);
    scheduler.save_group(first).unwrap();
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
    for offset in 0..31 {
        insert_run_fixture(
            &scheduler.db,
            &json!({
                "id": format!("rehearsal-{offset}"),
                "group": starter(),
                "status": "cancelled",
                "createdAt": now,
                "finishedAt": now,
                "trigger": "manual",
                "attempts": [],
            }),
        );
    }
    let snapshot = scheduler.snapshot().unwrap();
    assert_eq!(snapshot.runs.len(), 31);
    assert_eq!(snapshot.runs[0].status, RunStatus::Queued);
    assert_eq!(snapshot.runs[0].id, ids[33]);
    assert_eq!(snapshot.runs[30].id, ids[3]);
    assert!(store::run(&scheduler.db, &ids[0]).unwrap().is_some());
}

#[test]
fn retired_groups_and_runs_are_hidden_and_archived_without_erasing_legacy_data() {
    let (directory, mut scheduler, calls) = mock_live_scheduler();
    let now = local_time(10, 6, 0);
    let legacy_group = starter();
    let mut rehearsal_group = legacy_group.clone();
    rehearsal_group["id"] = json!("rehearsal");
    rehearsal_group["mode"] = json!("rehearsal");
    insert_group_fixture(&scheduler.db, &legacy_group);
    insert_group_fixture(&scheduler.db, &rehearsal_group);

    let parsed: Group = serde_json::from_value(legacy_group.clone()).unwrap();
    assert_eq!(parsed.mode, RunMode::Rehearsal);
    assert_eq!(parsed.items[0].config, empty_config());
    assert_eq!(parsed.items[0].task_id, None);
    assert!(scheduler.save_group(parsed).is_err());
    assert!(scheduler
        .save_group(serde_json::from_value(rehearsal_group.clone()).unwrap())
        .is_err());

    let mut running = json!({
        "id": "legacy-running",
        "group": legacy_group,
        "trigger": "scheduled",
        "status": "running",
        "createdAt": now - 10,
        "finishedAt": null,
        "attempts": [
            { "gameId": "wuthering-waves", "number": 1, "status": "failed",
              "startedAt": now - 10, "finishedAt": now + 10 },
            { "gameId": "wuthering-waves", "number": 2, "status": "running",
              "startedAt": now + 10, "finishedAt": null }
        ]
    });
    let mut queued = json!({
        "id": "rehearsal-queued",
        "group": rehearsal_group,
        "mode": "rehearsal",
        "trigger": "manual",
        "status": "queued",
        "createdAt": now - 1,
        "finishedAt": null,
        "attempts": []
    });
    let finished = json!({
        "id": "rehearsal-finished",
        "group": rehearsal_group,
        "mode": "rehearsal",
        "trigger": "scheduled",
        "status": "success",
        "createdAt": now - 1,
        "finishedAt": now,
        "attempts": []
    });
    for record in [&running, &queued, &finished] {
        insert_run_fixture(&scheduler.db, record);
    }
    for id in ["morning", "rehearsal"] {
        assert!(scheduler.group(id).is_err());
        assert!(scheduler.delete_group(id).is_err());
        assert!(scheduler.enqueue_for_day(id, now, None, None).is_err());
        let replacement = profiled_group(&mut scheduler, id, 1);
        assert_eq!(
            scheduler.save_group(replacement).unwrap_err(),
            "此任务组已归档，不能用于真实运行。"
        );
    }
    let mut has_wrong_snapshot_mode = finished.clone();
    has_wrong_snapshot_mode["id"] = json!("mismatched-mode");
    has_wrong_snapshot_mode["mode"] = json!("live");
    insert_run_fixture(&scheduler.db, &has_wrong_snapshot_mode);

    assert!(scheduler.cancel_run("legacy-running", now).is_err());
    assert!(!tick(&mut scheduler, now).unwrap());
    assert!(calls.try_recv().is_err());
    let snapshot = scheduler.snapshot().unwrap();
    assert!(snapshot.groups.is_empty());
    assert!(snapshot.runs.is_empty());
    let scheduled_count: i64 = scheduler
        .db
        .query_row("SELECT count(*) FROM scheduled_days", [], |row| row.get(0))
        .unwrap();
    assert_eq!(scheduled_count, 0);
    assert_eq!(
        stored_json(&scheduler.db, "runs", "legacy-running"),
        running
    );
    assert_eq!(
        stored_json(&scheduler.db, "runs", "rehearsal-queued"),
        queued
    );

    let mut scheduler = reopen_mock_scheduler(scheduler, &directory.path().join("test.db"), now);
    assert!(scheduler.snapshot().unwrap().runs.is_empty());
    assert!(scheduler.cancel_run("rehearsal-queued", now).is_err());
    assert_eq!(
        stored_json(&scheduler.db, "groups", "morning"),
        legacy_group
    );
    assert_eq!(
        stored_json(&scheduler.db, "groups", "rehearsal"),
        rehearsal_group
    );
    assert_eq!(
        stored_json(&scheduler.db, "runs", "rehearsal-finished"),
        finished
    );
    running["status"] = json!("interrupted");
    running["finishedAt"] = json!(now + 10);
    running["attempts"][1]["status"] = json!("interrupted");
    running["attempts"][1]["finishedAt"] = json!(now + 10);
    queued["status"] = json!("interrupted");
    queued["finishedAt"] = json!(now);
    assert_eq!(
        stored_json(&scheduler.db, "runs", "legacy-running"),
        running
    );
    assert_eq!(
        stored_json(&scheduler.db, "runs", "rehearsal-queued"),
        queued
    );
    let archived: i64 = scheduler
        .db
        .query_row(
            "SELECT count(*) FROM runs WHERE status = 'interrupted'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(archived, 2);

    let mut live = profiled_group(&mut scheduler, "live", 1);
    live.enabled = true;
    live.time = "06:00".into();
    scheduler
        .save_scheduled(live.clone(), &vec![live; 7])
        .unwrap();
    assert!(tick(&mut scheduler, now).unwrap());
    calls
        .recv_timeout(LIVE_TEST_TIMEOUT)
        .unwrap()
        .finish(&mut scheduler, true, false, "完成");
    assert!(tick(&mut scheduler, now + 1).unwrap());
    let snapshot = serde_json::to_value(scheduler.snapshot().unwrap()).unwrap();
    assert_eq!(snapshot["groups"].as_array().unwrap().len(), 1);
    assert_eq!(snapshot["runs"].as_array().unwrap().len(), 1);
    assert_eq!(snapshot["groups"][0]["mode"], "live");
    assert_eq!(snapshot["runs"][0]["mode"], "live");
    assert_eq!(snapshot["runs"][0]["trigger"], "scheduled");
    assert_eq!(snapshot["runs"][0]["status"], "success");
    assert!(snapshot["groups"][0]["items"][0].get("outcome").is_none());
    assert!(snapshot["runs"][0]["group"]["items"][0]
        .get("outcome")
        .is_none());
    let run_id = snapshot["runs"][0]["id"].as_str().unwrap();
    assert_eq!(
        stored_json(&scheduler.db, "groups", "live")["items"][0]["outcome"],
        "success"
    );
    assert_eq!(
        stored_json(&scheduler.db, "runs", run_id)["group"]["items"][0]["outcome"],
        "success"
    );
}

#[test]
fn wall_clock_jumps_do_not_complete_attempts_or_reorder_timestamps() {
    let (_directory, mut scheduler, calls) = mock_live_scheduler();
    let group = profiled_group(&mut scheduler, "retry", 1);
    scheduler.save_group(group).unwrap();
    let now = local_time(10, 12, 0);
    scheduler.run_group("retry", now).unwrap();
    assert!(tick(&mut scheduler, now).unwrap());
    let first = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert!(!tick(&mut scheduler, now + 60_000).unwrap());
    assert!(!tick(&mut scheduler, now - 60_000).unwrap());
    first.finish(&mut scheduler, false, true, "临时失败");
    assert!(tick(&mut scheduler, now - 60_000).unwrap());
    let snapshot = scheduler.snapshot().unwrap();
    let attempts = &snapshot.runs[0].attempts;
    assert_eq!(attempts[0].status, AttemptStatus::Failed);
    assert_eq!(attempts[0].finished_at, Some(now));
    assert_eq!(attempts[1].started_at, now);
    assert_eq!(attempts[1].status, AttemptStatus::Running);

    let retry = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert!(!tick(&mut scheduler, now - 59_000).unwrap());
    retry.finish(&mut scheduler, true, false, "完成");
    assert!(tick(&mut scheduler, now - 58_000).unwrap());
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

fn reopen_mock_scheduler(scheduler: Scheduler, path: &Path, now: i64) -> Scheduler {
    let validate_task = scheduler.validate_task;
    let execute_task = Arc::clone(&scheduler.execute_task);
    drop(scheduler);
    Scheduler::open_with_plugins(path, now, validate_task, execute_task).unwrap()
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
        let (directory, scheduler, calls) = mock_live_scheduler();
        let mut original = if version == 1 {
            starter()
        } else {
            let mut group = serde_json::to_value(live_group("legacy", 1)).unwrap();
            group["items"][0]["outcome"] = json!("success");
            group
        };
        original["id"] = json!("legacy");
        insert_group_fixture(&scheduler.db, &original);
        let now = local_time(10, 12, 0);
        let mut original_run = json!({
            "id": "original-run",
            "group": original,
            "trigger": "manual",
            "status": "cancelled",
            "createdAt": now,
            "finishedAt": now,
            "attempts": [{
                "gameId": original["items"][0]["gameId"], "number": 1, "status": "cancelled",
                "startedAt": now, "finishedAt": now
            }]
        });
        if version == 2 {
            original_run["mode"] = json!("live");
        }
        insert_run_fixture(&scheduler.db, &original_run);
        scheduler.db.execute_batch("DROP TABLE profiles").unwrap();
        scheduler
            .db
            .pragma_update(None, "user_version", version)
            .unwrap();
        let path = directory.path().join("test.db");

        let mut scheduler = reopen_mock_scheduler(scheduler, &path, now);
        let data_version = |db: &Connection| {
            db.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))
                .unwrap()
        };
        assert_eq!(data_version(&scheduler.db), version);
        let snapshot = scheduler.snapshot().unwrap();
        assert!(snapshot.profiles.is_empty());
        assert_eq!(stored_json(&scheduler.db, "groups", "legacy"), original);
        assert_eq!(
            stored_json(&scheduler.db, "runs", "original-run"),
            original_run
        );
        let original_group: Group = serde_json::from_value(original.clone()).unwrap();
        assert!(original_group.items[0].profile_id.is_none());
        assert!(original_group.items[0].overrides.is_empty());
        if version == 1 {
            assert!(snapshot.groups.is_empty());
            assert!(snapshot.runs.is_empty());
            assert!(scheduler.save_group(original_group.clone()).is_err());
        } else {
            assert_eq!(snapshot.groups, vec![original_group.clone()]);
            assert_eq!(snapshot.runs[0].id, "original-run");
            assert_eq!(snapshot.runs[0].group, original_group);
            assert_eq!(snapshot.runs[0].attempts[0].message, "");
            assert_eq!(
                scheduler.save_group(original_group.clone()).unwrap(),
                original_group
            );
        }
        let live = profiled_group(&mut scheduler, "new-live", 1);
        scheduler.save_group(live).unwrap();
        assert_eq!(data_version(&scheduler.db), 3);

        let mut scheduler = reopen_mock_scheduler(scheduler, &path, now);
        assert_eq!(data_version(&scheduler.db), 3);
        let snapshot = scheduler.snapshot().unwrap();
        assert_eq!(snapshot.profiles.len(), 1);
        if version == 1 {
            assert!(snapshot.runs.is_empty());
            assert_eq!(stored_json(&scheduler.db, "groups", "legacy"), original);
            assert_eq!(
                stored_json(&scheduler.db, "runs", "original-run"),
                original_run
            );
        } else {
            assert_eq!(snapshot.runs[0].group, original_group);
            assert_eq!(snapshot.runs[0].status, RunStatus::Cancelled);
            scheduler.run_group("legacy", now).unwrap();
            assert!(tick(&mut scheduler, now).unwrap());
            let call = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
            assert_eq!(call.item, original_group.items[0]);
            call.finish(&mut scheduler, true, false, "完成");
            assert!(tick(&mut scheduler, now + 1).unwrap());
            assert_eq!(
                scheduler.snapshot().unwrap().runs[0].status,
                RunStatus::Success
            );
        }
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
    let busy = profiled_group(&mut scheduler, "busy", 1);
    scheduler.save_group(busy.clone()).unwrap();

    let due = local_time(10, 13, 0);
    scheduler.run_group("busy", due - 1).unwrap();
    assert!(tick(&mut scheduler, due - 1).unwrap());
    let busy_call = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(busy_call.item, busy.items[0]);
    assert_eq!(scheduler.snapshot().unwrap().runs.len(), 1);
    assert!(tick(&mut scheduler, due).unwrap());
    let queued = scheduler.snapshot().unwrap().runs.remove(0);
    assert_eq!(queued.group, enabled);
    assert_eq!(queued.mode, RunMode::Live);
    assert_eq!(queued.trigger, Trigger::Scheduled);
    assert_eq!(queued.status, RunStatus::Queued);
    assert!(queued.attempts.is_empty());
    assert!(calls.try_recv().is_err());

    let started = due + 1;
    busy_call.finish(&mut scheduler, true, false, "完成");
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
    let progressed = now + 10_000;
    assert!(tick(&mut scheduler, progressed).unwrap());
    let snapshot = scheduler.snapshot().unwrap();
    assert_eq!(snapshot.runs[0].mode, RunMode::Live);
    assert_eq!(snapshot.runs[0].attempts.len(), 1);
    let attempt = &snapshot.runs[0].attempts[0];
    assert_eq!(attempt.status, AttemptStatus::Running);
    assert_eq!(attempt.message, "正在执行真实任务");

    first.finish(&mut scheduler, false, true, "临时失败");
    tick(&mut scheduler, progressed + 1).unwrap();
    let retry = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(retry.item.game_id, "game-1");
    retry.finish(&mut scheduler, true, false, "完成");
    tick(&mut scheduler, progressed + 2).unwrap();
    let second = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(second.item.game_id, "game-2");
    second.finish(&mut scheduler, false, false, "不可重试");
    tick(&mut scheduler, progressed + 3).unwrap();
    let third = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(third.item.game_id, "game-3");
    third.finish(&mut scheduler, true, false, "完成");
    tick(&mut scheduler, progressed + 4).unwrap();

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
    let later = now + 10_000;
    assert!(!tick(&mut scheduler, later).unwrap());
    assert_eq!(
        scheduler.snapshot().unwrap().runs[0].status,
        RunStatus::Queued
    );

    first.finish(&mut scheduler, true, false, "迟到的成功结果");
    tick(&mut scheduler, later + 1).unwrap();
    let second = calls.recv_timeout(LIVE_TEST_TIMEOUT).unwrap();
    assert_eq!(second.item.game_id, "game-1");
    second.finish(&mut scheduler, true, false, "完成");
    tick(&mut scheduler, later + 2).unwrap();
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
    insert_group_fixture(&scheduler.db, &starter());
    let seed = profiled_group(&mut scheduler, "morning", 1);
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
