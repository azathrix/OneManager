use super::*;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
};

struct SimulatedDesktop {
    target: StartTarget,
    now: Cell<Instant>,
    observations: RefCell<VecDeque<Observation<u8>>>,
    launches: Cell<u32>,
    messages: RefCell<Vec<String>>,
}

impl SimulatedDesktop {
    fn new(observations: impl Into<VecDeque<Observation<u8>>>) -> Self {
        Self {
            target: target(),
            now: Cell::new(Instant::now()),
            observations: RefCell::new(observations.into()),
            launches: Cell::new(0),
            messages: RefCell::new(Vec::new()),
        }
    }

    fn run(
        &self,
        active: &mut Option<ActiveStart>,
        check: impl Fn() -> Result<(), String>,
        on_wait: impl Fn() -> Result<(), String>,
    ) -> Result<(u8, bool), String> {
        wait_ready(
            StartRequest {
                active,
                target: self.target.clone(),
            },
            || self.now.get(),
            || {
                Ok(self
                    .observations
                    .borrow_mut()
                    .pop_front()
                    .unwrap_or(Observation::Absent))
            },
            || {
                self.launches.set(self.launches.get() + 1);
                Ok(Start::Launched)
            },
            check,
            |ms| {
                self.now.set(self.now.get() + Duration::from_millis(ms));
                on_wait()
            },
            |message| self.messages.borrow_mut().push(message.into()),
        )
    }
}

fn target() -> StartTarget {
    StartTarget {
        launcher: PathBuf::from(r"\\?\C:\Games\Wuthering Waves.exe"),
        session: 1,
    }
}

#[test]
fn reuses_a_ready_window_with_no_launch_or_wait() {
    let desktop = SimulatedDesktop::new([Observation::Ready(7)]);
    assert_eq!(
        desktop.run(&mut None, || Ok(()), || panic!("already ready")),
        Ok((7, false))
    );
    assert_eq!(desktop.launches.get(), 0);
}

#[test]
fn waits_for_an_existing_client_even_if_its_window_disappears() {
    let desktop = SimulatedDesktop::new([
        Observation::Pending(Waiting::Client),
        Observation::Absent,
        Observation::Ready(7),
    ]);
    assert_eq!(desktop.run(&mut None, || Ok(()), || Ok(())), Ok((7, true)));
    assert_eq!(desktop.launches.get(), 0);
}

#[test]
fn starts_once_and_waits_for_the_launcher_and_background_handoff() {
    let desktop = SimulatedDesktop::new([
        Observation::Absent,
        Observation::Pending(Waiting::Launcher),
        Observation::Pending(Waiting::Foreground),
        Observation::Ready(7),
    ]);
    let mut active = None;
    assert_eq!(
        desktop.run(&mut active, || Ok(()), || Ok(())),
        Ok((7, true))
    );
    assert_eq!(desktop.launches.get(), 1);
    assert!(active.is_none());
    let messages = desktop.messages.borrow();
    assert!(messages
        .iter()
        .any(|message| message.contains("启动程序正在运行")));
    assert!(messages.iter().any(|message| message.contains("后台就绪")));
}

#[test]
fn cancellation_before_launch_has_no_side_effects() {
    let desktop = SimulatedDesktop::new([Observation::Absent]);
    assert_eq!(
        desktop.run(&mut None, || Err("任务已取消".into()), || Ok(())),
        Err("任务已取消".into())
    );
    assert_eq!(desktop.launches.get(), 0);
}

#[test]
fn repeated_request_after_cancellation_does_not_relaunch_during_handoff() {
    let desktop = SimulatedDesktop::new([
        Observation::Absent,
        Observation::Absent,
        Observation::Ready(7),
    ]);
    let mut active = None;
    assert_eq!(
        desktop.run(&mut active, || Ok(()), || Err("任务已取消".into())),
        Err("任务已取消".into())
    );
    assert!(active.is_some());
    assert_eq!(
        desktop.run(&mut active, || Ok(()), || Ok(())),
        Ok((7, true))
    );
    assert_eq!(desktop.launches.get(), 1);
}

#[test]
fn a_different_installation_cannot_start_during_the_original_handoff() {
    let original = SimulatedDesktop::new([Observation::Absent]);
    let mut changed = SimulatedDesktop::new([Observation::Absent, Observation::Ready(8)]);
    changed.target.launcher = PathBuf::from(r"\\?\D:\Games\Wuthering Waves.exe");
    let mut active = None;
    assert_eq!(
        original.run(&mut active, || Ok(()), || Err("任务已取消".into())),
        Err("任务已取消".into())
    );
    changed.now.set(original.now.get());
    let error = changed
        .run(
            &mut active,
            || Ok(()),
            || panic!("a different launch must be rejected"),
        )
        .unwrap_err();
    assert!(error.contains("原安装路径"));
    assert!(changed.messages.borrow().is_empty());

    // Existing windows can still be connected without clearing another target's handoff.
    assert_eq!(
        changed.run(&mut active, || Ok(()), || panic!("already ready")),
        Ok((8, false))
    );
    assert!(active
        .as_ref()
        .is_some_and(|start| start.target == original.target));
    assert_eq!(original.launches.get(), 1);
    assert_eq!(changed.launches.get(), 0);
}

#[test]
fn a_different_session_does_not_adopt_the_original_handoff() {
    let original = SimulatedDesktop::new([Observation::Absent]);
    let mut changed = SimulatedDesktop::new([Observation::Absent]);
    changed.target.session += 1;
    let mut active = None;
    assert_eq!(
        original.run(&mut active, || Ok(()), || Err("任务已取消".into())),
        Err("任务已取消".into())
    );
    changed.now.set(original.now.get());
    let error = changed
        .run(
            &mut active,
            || Ok(()),
            || panic!("the other session must not wait"),
        )
        .unwrap_err();
    assert!(error.contains("其他 Windows 会话"));
    assert_eq!(changed.launches.get(), 0);
}

#[test]
fn times_out_once_with_the_latest_reason() {
    let desktop = SimulatedDesktop::new([]);
    let error = desktop.run(&mut None, || Ok(()), || Ok(())).unwrap_err();
    assert!(error.contains("等待超时"));
    assert!(error.contains("已请求启动"));
    assert_eq!(desktop.launches.get(), 1);

    let error = wait_ready(
        StartRequest {
            active: &mut None,
            target: target(),
        },
        || desktop.now.get(),
        || Ok::<Observation<u8>, String>(Observation::Pending(Waiting::Foreground)),
        || panic!("client is already open"),
        || Ok(()),
        |ms| {
            desktop
                .now
                .set(desktop.now.get() + Duration::from_millis(ms));
            Ok(())
        },
        |_| {},
    )
    .unwrap_err();
    assert!(error.contains("等待超时"));
    assert!(error.contains("切回管理器"));
}

#[test]
fn rejects_a_ready_observation_after_the_deadline() {
    let desktop = SimulatedDesktop::new([
        Observation::Pending(Waiting::Foreground),
        Observation::Ready(7),
    ]);
    let error = desktop
        .run(
            &mut None,
            || Ok(()),
            || {
                desktop.now.set(desktop.now.get() + START_TIMEOUT);
                Ok(())
            },
        )
        .unwrap_err();
    assert!(error.contains("等待超时"));
    assert!(error.contains("切回管理器"));
    assert_eq!(desktop.launches.get(), 0);
}

#[test]
fn rejects_a_probe_that_finishes_ready_after_the_deadline() {
    let now = Cell::new(Instant::now());
    let waiting = Cell::new(true);
    let error = wait_ready(
        StartRequest {
            active: &mut None,
            target: target(),
        },
        || now.get(),
        || {
            if waiting.get() {
                return Ok(Observation::Pending(Waiting::Client));
            }
            now.set(now.get() + START_TIMEOUT);
            Ok(Observation::Ready(7))
        },
        || panic!("client is already open"),
        || Ok(()),
        |_| {
            waiting.set(false);
            Ok(())
        },
        |_| {},
    )
    .unwrap_err();
    assert!(error.contains("等待超时"));
    assert!(error.contains("检测到游戏客户端进程"));
}

#[test]
fn reuses_a_window_that_appears_during_signature_verification() {
    let result = wait_ready(
        StartRequest {
            active: &mut None,
            target: target(),
        },
        Instant::now,
        || Ok(Observation::Absent),
        || Ok(Start::Observed(Observation::Ready(7))),
        || Ok(()),
        |_| panic!("already ready"),
        |_| {},
    );
    assert_eq!(result, Ok((7, false)));
}

#[test]
fn preserves_window_blockers_and_reports_windows_launch_permissions() {
    let result = wait_ready::<u8>(
        StartRequest {
            active: &mut None,
            target: target(),
        },
        Instant::now,
        || Err("检测到多个游戏窗口".into()),
        || panic!("window identity is ambiguous"),
        || Ok(()),
        |_| panic!("ambiguous windows are a terminal error"),
        |_| {},
    );
    assert_eq!(result, Err("检测到多个游戏窗口".into()));
    assert!(launch_error(io::Error::from_raw_os_error(
        ERROR_ELEVATION_REQUIRED.0 as i32
    ))
    .contains("UAC"));
    assert!(
        launch_error(io::Error::from_raw_os_error(ERROR_ACCESS_DENIED.0 as i32))
            .contains("访问权限")
    );
}
