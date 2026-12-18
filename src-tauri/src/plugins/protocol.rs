use crate::scheduler::{Progress, TaskResult};
use om_engine::package::{
    Capabilities, DependencySpec, PackManifest, PresetSpec, SchemaField, SettingsSchema,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    io::{self, BufRead, Read},
};

pub(super) const VERSION: u32 = 1;
const MAX_FRAME: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum PluginKind {
    #[default]
    #[serde(rename = "native")]
    Native,
    #[serde(rename = "lua-pack")]
    LuaPack,
}

impl PluginKind {
    #[allow(dead_code)]
    pub fn is_native(&self) -> bool {
        matches!(self, Self::Native)
    }
}

/// 前端 `SettingsSchema` 格式：每个 tab 内直接携带已展开的 `SchemaField` 列表。
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsTabDto {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub fields: Vec<SchemaField>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSchemaDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tabs: Option<Vec<SettingsTabDto>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Vec<SchemaField>>,
}

#[allow(dead_code)]
fn convert_settings_schema(schema: &SettingsSchema) -> SettingsSchemaDto {
    if schema.tabs.is_empty() {
        return SettingsSchemaDto {
            tabs: None,
            fields: if schema.fields.is_empty() {
                None
            } else {
                Some(schema.fields.clone())
            },
        };
    }
    let by_key: HashMap<&str, &SchemaField> = schema
        .fields
        .iter()
        .map(|field| (field.key.as_str(), field))
        .collect();
    let mut assigned = HashSet::new();
    let mut tabs = Vec::with_capacity(schema.tabs.len());
    for tab in &schema.tabs {
        let mut fields = Vec::new();
        for key in &tab.fields {
            if let Some(field) = by_key.get(key.as_str()) {
                assigned.insert(key.as_str());
                fields.push((*field).clone());
            }
        }
        tabs.push(SettingsTabDto {
            id: tab.id.clone(),
            label: tab.label.clone(),
            fields,
        });
    }
    let remaining: Vec<SchemaField> = schema
        .fields
        .iter()
        .filter(|field| !assigned.contains(field.key.as_str()))
        .cloned()
        .collect();
    SettingsSchemaDto {
        tabs: Some(tabs),
        fields: if remaining.is_empty() {
            None
        } else {
            Some(remaining)
        },
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub(crate) protocol: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) kind: Option<PluginKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) min_engine_version: Option<String>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) capabilities: Option<Capabilities>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) settings_schema: Option<SettingsSchemaDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) presets: Option<Vec<PresetSpec>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) dependencies: Option<Vec<DependencySpec>>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Task {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) defaults: Value,
    #[serde(default)]
    pub(crate) category: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) params_schema: Option<Vec<SchemaField>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) retryable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) needs_game: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) resident: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) page: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) effects: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) limits: Option<String>,
}

impl Manifest {
    #[allow(dead_code)]
    pub(crate) fn from_pack_manifest(pack: &PackManifest) -> Self {
        Self {
            protocol: om_engine::protocol::PROTOCOL_VERSION,
            kind: Some(PluginKind::LuaPack),
            min_engine_version: Some(pack.min_engine_version.clone()),
            game_id: pack.game_id.clone(),
            name: pack.name.clone(),
            version: pack.version.clone(),
            can_launch: pack.capabilities.launch_on_demand,
            release_notes: pack.release_notes.clone(),
            description: pack.description.clone(),
            task_id: pack.task_id.clone(),
            default_config: pack.default_config.clone(),
            capabilities: Some(pack.capabilities.clone()),
            settings_schema: pack.settings_schema.as_ref().map(convert_settings_schema),
            presets: if pack.presets.is_empty() {
                None
            } else {
                Some(pack.presets.clone())
            },
            dependencies: if pack.dependencies.is_empty() {
                None
            } else {
                Some(pack.dependencies.clone())
            },
            tasks: pack
                .tasks
                .iter()
                .map(|task| Task {
                    id: task.id.clone(),
                    name: task.name.clone(),
                    description: task.description.clone(),
                    defaults: task.defaults.clone(),
                    category: task.category.clone(),
                    params_schema: if task.params_schema.is_empty() {
                        None
                    } else {
                        Some(task.params_schema.clone())
                    },
                    retryable: Some(task.retryable),
                    needs_game: Some(task.needs_game),
                    resident: Some(task.resident),
                    page: task.page.clone(),
                    effects: task.effects.clone(),
                    limits: task.limits.clone(),
                })
                .collect(),
        }
    }

    pub(crate) fn check(&self, game_id: &str) -> Result<(), String> {
        let expected_protocol = match self.kind.unwrap_or(PluginKind::Native) {
            PluginKind::Native => VERSION,
            PluginKind::LuaPack => om_engine::protocol::PROTOCOL_VERSION,
        };
        if self.protocol != expected_protocol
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
