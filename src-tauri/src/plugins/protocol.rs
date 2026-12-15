use crate::scheduler::{Progress, TaskResult};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashSet,
    io::{self, BufRead, Read},
};

pub(super) const VERSION: u32 = 1;
const MAX_FRAME: usize = 1024 * 1024;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub(crate) protocol: u32,
    pub(crate) game_id: String,
    pub(crate) name: String,
    pub(crate) version: String,
    #[serde(default)]
    pub(crate) can_launch: bool,
    #[serde(default)]
    pub(crate) release_notes: String,
    pub(crate) description: String,
    pub(crate) task_id: String,
    pub(crate) tasks: Vec<Task>,
    #[serde(default)]
    pub(crate) default_config: Value,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Task {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) defaults: Value,
    #[serde(default)]
    pub(crate) category: String,
}

impl Manifest {
    pub(super) fn check(&self, game_id: &str) -> Result<(), String> {
        if self.protocol != VERSION
            || self.game_id != game_id
            || self.task_id.is_empty()
            || self.name.is_empty()
            || self.version.is_empty()
            || !self.default_config.is_object()
        {
            return Err("插件标识、入口或协议版本不匹配。".into());
        }
        let mut ids = HashSet::new();
        if self.tasks.is_empty()
            || self.tasks.iter().any(|task| {
                task.id.is_empty() || task.name.is_empty() || !ids.insert(task.id.as_str())
            })
        {
            return Err("插件任务定义缺失或标识重复。".into());
        }
        Ok(())
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Diagnosis {
    pub(super) capture: Result<String, String>,
    pub(super) input_access: Result<String, String>,
}

#[derive(Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(super) enum Input {
    Request {
        id: u64,
        protocol: u32,
        game_id: String,
        action: Action,
    },
    Cancel {
        id: u64,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(super) enum Action {
    Describe,
    Detect,
    Diagnose {
        path: String,
    },
    Validate {
        task_id: String,
        config: Value,
    },
    Run {
        task_id: String,
        config: Value,
        launch_on_demand: bool,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Output {
    Progress {
        id: u64,
        progress: Progress,
    },
    Complete {
        id: u64,
        result: Result<Reply, String>,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub(super) enum Reply {
    Manifest(Box<Manifest>),
    Path(String),
    Diagnosis(Diagnosis),
    Valid,
    Task(TaskResult),
}

pub(super) fn read_frame<T: DeserializeOwned>(input: &mut impl BufRead) -> io::Result<Option<T>> {
    let mut frame = Vec::new();
    if input
        .take(MAX_FRAME as u64 + 1)
        .read_until(b'\n', &mut frame)?
        == 0
    {
        return Ok(None);
    }
    if frame.len() > MAX_FRAME || !frame.ends_with(b"\n") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid plugin frame size",
        ));
    }
    serde_json::from_slice(&frame)
        .map(Some)
        .map_err(io::Error::other)
}

pub(super) fn encode_frame<T: Serialize>(message: &T) -> io::Result<Vec<u8>> {
    let mut frame = serde_json::to_vec(message).map_err(io::Error::other)?;
    if frame.len() >= MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "plugin frame too large",
        ));
    }
    frame.push(b'\n');
    Ok(frame)
}
