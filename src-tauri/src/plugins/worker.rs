use crate::scheduler::TaskResult;
use descriptor::{enabled_by_default, input_access, Plugin};
use protocol::{encode_frame, read_frame, Action, Input, Output, Reply, VERSION};
use protocol::{Diagnosis, Task};
use serde_json::Value;
use std::{
    io::{self, BufWriter, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::Duration,
};

fn fail(message: impl Into<String>) -> TaskResult {
    TaskResult {
        success: false,
        retryable: false,
        message: message.into(),
    }
}

fn write_frame(output: &mut impl Write, message: &Output) -> io::Result<()> {
    output.write_all(&encode_frame(message)?)?;
    output.flush()
}

fn run(
    id: u64,
    config: Value,
    launch_on_demand: bool,
    cancel: Arc<AtomicBool>,
    output: &mut impl Write,
) -> io::Result<TaskResult> {
    thread::scope(|scope| {
        let (sender, progress) = mpsc::channel();
        let task_cancel = Arc::clone(&cancel);
        let task =
            scope.spawn(move || (ACTIVE.run)(&config, task_cancel, sender, launch_on_demand));
        for progress in progress {
            if let Err(error) = write_frame(output, &Output::Progress { id, progress }) {
                cancel.store(true, Ordering::Release);
                return Err(error);
            }
        }
        task.join()
            .map_err(|_| io::Error::other("plugin task panicked"))
    })
}

fn handle(
    id: u64,
    action: Action,
    cancel: Arc<AtomicBool>,
    output: &mut impl Write,
) -> io::Result<Result<Reply, String>> {
    Ok(match action {
        Action::Describe => ACTIVE
            .describe(ACTIVE.manifest, (ACTIVE.defaults)())
            .map(|manifest| Reply::Manifest(Box::new(manifest))),
        Action::Detect => {
            let defaults = (ACTIVE.defaults)();
            let path = defaults["gamePath"].as_str().unwrap_or_default();
            Ok(Reply::Path(path.to_owned()))
        }
        Action::Diagnose { path } => (ACTIVE.diagnose)(&path).map(Reply::Diagnosis),
        Action::Validate { task_id, config } => ACTIVE
            .check_entry(&task_id)
            .and_then(|()| (ACTIVE.validate)(&config))
            .map(|()| Reply::Valid),
        Action::Run {
            task_id,
            config,
            launch_on_demand,
        } => {
            if let Err(error) = ACTIVE
                .check_entry(&task_id)
                .and_then(|()| (ACTIVE.validate)(&config))
            {
                Err(error)
            } else if launch_on_demand && !ACTIVE.can_launch {
                Err("插件不支持按需启动。".into())
            } else if cancel.load(Ordering::Acquire) {
                Ok(Reply::Task(fail("已取消。")))
            } else {
                Ok(Reply::Task(run(
                    id,
                    config,
                    launch_on_demand,
                    cancel,
                    output,
                )?))
            }
        }
    })
}

pub(crate) fn serve() -> io::Result<()> {
    let (requests, input) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("plugin-input".into())
        .spawn(move || {
            let mut stdin = io::stdin().lock();
            let mut current: Option<(u64, Arc<AtomicBool>)> = None;
            while let Ok(Some(message)) = read_frame(&mut stdin) {
                match message {
                    Input::Request {
                        id,
                        protocol,
                        game_id,
                        action,
                    } => {
                        let cancel = Arc::new(AtomicBool::new(false));
                        current = Some((id, Arc::clone(&cancel)));
                        if requests
                            .send((id, protocol, game_id, action, cancel))
                            .is_err()
                        {
                            return;
                        }
                    }
                    Input::Cancel { id } => {
                        if let Some((_, cancel)) =
                            current.as_ref().filter(|(active, _)| *active == id)
                        {
                            cancel.store(true, Ordering::Release);
                        }
                    }
                }
            }
            if let Some((_, cancel)) = current {
                cancel.store(true, Ordering::Release);
            }
            drop(requests);
            // 管理器退出时先让插件结束当前操作，避免卡在系统调用时留下子进程。
            thread::sleep(Duration::from_secs(8));
            std::process::exit(2);
        })?;

    let mut output = BufWriter::new(io::stdout().lock());
    for (id, protocol, game_id, action, cancel) in input {
        let result = if protocol == VERSION && game_id == ACTIVE.game_id {
            handle(id, action, cancel, &mut output)?
        } else {
            Err("插件标识或进程协议版本不匹配。".into())
        };
        write_frame(&mut output, &Output::Complete { id, result })?;
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn manifest_must_match_actual_handlers() {
    let defaults = (ACTIVE.defaults)();
    assert!(ACTIVE.describe(ACTIVE.manifest, defaults.clone()).is_ok());
    for manifest in [
        ACTIVE
            .manifest
            .replace("\"protocol\": 1", "\"protocol\": 42"),
        ACTIVE.manifest.replace(ACTIVE.entry, "unknown"),
    ] {
        assert!(ACTIVE.describe(&manifest, defaults.clone()).is_err());
    }
    assert!(ACTIVE
        .describe(ACTIVE.manifest, serde_json::json!({}))
        .is_err());
}
