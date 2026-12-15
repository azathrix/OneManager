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
        items: outcomes
            .iter()
            .enumerate()
            .map(|(index, outcome)| Item {
                game_id: format!("game-{}", index + 1),
                outcome: *outcome,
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
    let mut snapshot = serde_json::to_value(scheduler.snapshot().unwrap()).unwrap();
    let record = &mut snapshot["runs"][0];
    assert_eq!(record["mode"], "rehearsal");

    record.as_object_mut().unwrap().remove("mode");
    record["status"] = serde_json::json!("cancelled");
    record["finishedAt"] = serde_json::json!(now);
    scheduler
        .db
        .execute(
            "UPDATE runs SET status = 'cancelled', data = ?1",
            [record.to_string()],
        )
        .unwrap();
    drop(scheduler);

    let scheduler = Scheduler::open(&directory.path().join("test.db"), now).unwrap();
    let snapshot = serde_json::to_value(scheduler.snapshot().unwrap()).unwrap();
    assert_eq!(snapshot["runs"][0]["mode"], "rehearsal");
    assert_eq!(snapshot["runs"][0]["status"], "cancelled");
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
