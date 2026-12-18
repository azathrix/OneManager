//! Protocol 2 IPC 消息定义（stdin/stdout JSON 行，单帧上限 1 MiB）。
//! 字段命名与宿主 `plugins/protocol.rs` 及前端 `LiveEvent` 保持一致。

use crate::package::PackManifest;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{self, BufRead, Read, Write},
};

/// Lua 插件使用的 IPC 协议版本号（原生插件为 1）。
pub const PROTOCOL_VERSION: u32 = 2;

/// 单条 JSON 帧上限（1 MiB）。
pub const MAX_FRAME: usize = 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TaskResult {
    pub success: bool,
    pub retryable: bool,
    pub message: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum Progress {
    Message(String),
    Step {
        id: String,
        status: StepStatus,
        message: String,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StepStatus {
    Running,
    Success,
    Failed,
    Cancelled,
    Interrupted,
    Unknown,
    Skipped,
}

impl StepStatus {
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "running" => Some(Self::Running),
            "success" => Some(Self::Success),
            "failed" => Some(Self::Failed),
            "cancelled" | "canceled" => Some(Self::Cancelled),
            "interrupted" => Some(Self::Interrupted),
            "unknown" => Some(Self::Unknown),
            "skipped" => Some(Self::Skipped),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Diagnosis {
    pub capture: Result<String, String>,
    pub input_access: Result<String, String>,
}

/// 预览帧上的识别框叠加信息（归一化坐标）。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// 实时监视事件，与前端 `LiveMonitor.vue` 对齐。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LiveEvent {
    Log {
        ts_ms: i64,
        level: String,
        target: String,
        message: String,
    },
    Var {
        key: String,
        value: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    FramePreview {
        ts_ms: i64,
        width: u32,
        height: u32,
        jpeg_base64: String,
        #[serde(default)]
        overlays: Vec<OverlayBox>,
    },
    Paused {
        paused: bool,
    },
}

/// 宿主下发的后端与键位偏好。
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LuaPrefs {
    #[serde(default)]
    pub capture_backend: Option<String>,
    #[serde(default)]
    pub input_backend: Option<String>,
    #[serde(default)]
    pub keymap: HashMap<String, String>,
}

/// 随请求传入的 Lua 插件运行上下文。
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LuaContext {
    pub pack_dir: String,
    #[serde(default)]
    pub data_dir: Option<String>,
    #[serde(default)]
    pub runtime_paths: HashMap<String, String>,
    #[serde(default)]
    pub prefs: LuaPrefs,
    /// 插件级工作区设置（来自 `plugin_workspaces`，供 `om.task.settings()` 读取）。
    #[serde(default)]
    pub workspace: Value,
    /// 当前运行 ID（供 `om.task.scope()` 读取）。
    #[serde(default)]
    pub run_id: Option<String>,
    /// 上次运行状态摘要（供 `om.task.scope()` 读取）。
    #[serde(default)]
    pub last_scope: Option<Value>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MigrateTarget {
    Profile,
    Workspace,
}

impl MigrateTarget {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Profile => "profile",
            Self::Workspace => "workspace",
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Input {
    Request {
        id: u64,
        protocol: u32,
        game_id: String,
        #[serde(default)]
        context: LuaContext,
        action: Action,
    },
    Cancel {
        id: u64,
    },
    Pause {
        id: u64,
        paused: bool,
    },
    /// 动态切换是否推送预览帧（仅实时监视面板展开时开启）。
    SetPreview {
        enabled: bool,
    },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Action {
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
        #[serde(default)]
        launch_on_demand: bool,
        #[serde(default)]
        preview_enabled: bool,
    },
    Migrate {
        from_version: u32,
        target_kind: MigrateTarget,
        data: Value,
    },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Output {
    Progress {
        id: u64,
        progress: Progress,
    },
    Event {
        id: u64,
        event: LiveEvent,
    },
    Complete {
        id: u64,
        result: Result<Reply, String>,
    },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum Reply {
    Manifest(Box<PackManifest>),
    Path(String),
    Diagnosis(Diagnosis),
    Valid,
    Task(TaskResult),
    Migrated(Value),
}

/// 读取一行 JSON 帧；遇到 EOF 返回 `Ok(None)`，超限或无换行符返回 `InvalidData`。
pub fn read_frame<T: DeserializeOwned>(input: &mut impl BufRead) -> io::Result<Option<T>> {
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

/// 编码单行 JSON 帧（末尾带 `\n`），超过上限时返回 `InvalidData`。
pub fn encode_frame<T: Serialize>(message: &T) -> io::Result<Vec<u8>> {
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

/// 编码并写入一行 JSON 帧并立即 flush。
pub fn write_frame<T: Serialize>(output: &mut impl Write, message: &T) -> io::Result<()> {
    let bytes = encode_frame(message)?;
    output.write_all(&bytes)?;
    output.flush()
}
