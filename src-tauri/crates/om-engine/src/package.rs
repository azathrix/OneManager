//! Lua 插件包（目录或 `.ompkg` ZIP）与 `manifest.json` 的解析、校验与参数规范化。

use crate::{
    capture::CAPTURE_IDS,
    error::{EngineError, EngineResult},
    geometry::NormRect,
    input::INPUT_IDS,
    ENGINE_VERSION,
};
use regex::Regex;
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{self, Read},
    path::{Component, Path, PathBuf},
    sync::OnceLock,
};
use zip::ZipArchive;

/// `manifest.json` 最大字节数（512 KiB）。
pub const MAX_MANIFEST_BYTES: usize = 512 * 1024;

/// `.ompkg` 压缩包最大字节数（96 MiB）。
pub const MAX_OMPKG_BYTES: u64 = 96 * 1024 * 1024;

/// 当前支持的清单 schemaVersion。
pub const MANIFEST_SCHEMA_VERSION: u32 = 1;

fn default_entry() -> String {
    "scripts/main.lua".to_string()
}

fn default_object() -> Value {
    Value::Object(Map::new())
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackManifest {
    pub schema_version: u32,
    pub game_id: String,
    pub name: String,
    pub version: String,
    pub min_engine_version: String,
    pub config_version: u32,
    #[serde(default = "default_entry")]
    pub entry: String,
    pub task_id: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub release_notes: String,
    pub capabilities: Capabilities,
    pub client: ClientSpec,
    #[serde(default)]
    pub dependencies: Vec<DependencySpec>,
    pub tasks: Vec<TaskSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_schema: Option<SettingsSchema>,
    #[serde(default)]
    pub presets: Vec<PresetSpec>,
    #[serde(default = "default_object")]
    pub default_config: Value,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub capture: Vec<String>,
    pub recommended_capture: String,
    pub input: Vec<String>,
    pub recommended_input: String,
    #[serde(default)]
    pub launch_on_demand: bool,
    #[serde(default)]
    pub resident: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ClientMode {
    Win32,
    Virtual,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AspectRatioSpec {
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub tolerance_px: u32,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverSpec {
    #[serde(default)]
    pub fixed_dirs: Vec<String>,
    #[serde(default)]
    pub registry_app_paths: Vec<String>,
    #[serde(default)]
    pub uninstall_names: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchSpec {
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub allow_lua_args_hook: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadySpec {
    #[serde(default = "default_true")]
    pub require_visible: bool,
    #[serde(default)]
    pub allow_shell_cloaked: bool,
    #[serde(default)]
    pub require_frame_update: bool,
}

impl Default for ReadySpec {
    fn default() -> Self {
        Self {
            require_visible: true,
            allow_shell_cloaked: false,
            require_frame_update: false,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientSpec {
    pub mode: ClientMode,
    #[serde(default)]
    pub executable: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative_executable: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launcher_executable: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_class: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_pattern: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(default)]
    pub require_signature: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aspect_ratio: Option<AspectRatioSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid_mask_rect: Option<NormRect>,
    #[serde(default)]
    pub discover: DiscoverSpec,
    #[serde(default)]
    pub launch: LaunchSpec,
    #[serde(default)]
    pub ready: ReadySpec,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DependencyKind {
    Onnxruntime,
    OcrPack,
    OnnxModel,
    Data,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DependencySpec {
    pub id: String,
    pub kind: DependencyKind,
    pub version: String,
    pub sha256: String,
    pub size_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extract_to: Option<String>,
    #[serde(default = "default_true")]
    pub required: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSpec {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub retryable: bool,
    #[serde(default = "default_true")]
    pub needs_game: bool,
    #[serde(default)]
    pub resident: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effects: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<String>,
    #[serde(default)]
    pub params_schema: Vec<SchemaField>,
    #[serde(default = "default_object")]
    pub defaults: Value,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsTab {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub fields: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSchema {
    #[serde(default)]
    pub tabs: Vec<SettingsTab>,
    #[serde(default)]
    pub fields: Vec<SchemaField>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetSpec {
    pub id: String,
    pub name: String,
    pub tasks: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effects: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SchemaFieldType {
    Boolean,
    Integer,
    Number,
    String,
    Select,
    Multiselect,
    StringList,
    Hotkey,
    Object,
    Array,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VisibleWhen {
    pub field: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eq: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ne: Option<Value>,
    #[serde(rename = "in", default, skip_serializing_if = "Option::is_none")]
    pub in_values: Option<Vec<Value>>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectOption {
    pub value: Value,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaField {
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub field_type: SchemaFieldType,
    #[serde(default)]
    pub default: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default)]
    pub advanced: bool,
    #[serde(default)]
    pub sensitive: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_when: Option<VisibleWhen>,
    // integer / number
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    // string
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_length: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub multiline: bool,
    // select / multiselect
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<SelectOption>>,
    // stringList / array
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_items: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_items: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_pattern: Option<String>,
    // hotkey
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forbidden: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflict_group: Option<String>,
    // object / array
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Vec<SchemaField>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_schema: Option<Box<SchemaField>>,
}

fn game_id_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-z][a-z0-9-]{0,63}$").expect("valid regex"))
}

fn sha256_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[0-9a-fA-F]{64}$").expect("valid regex"))
}

impl PackManifest {
    /// 解析并校验 `manifest.json` 原始字节。
    pub fn parse_json(bytes: &[u8]) -> EngineResult<Self> {
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(EngineError::validation(format!(
                "manifest.json 大小超出上限（最大 {} 字节）",
                MAX_MANIFEST_BYTES
            )));
        }
        let manifest: Self = serde_json::from_slice(bytes)
            .map_err(|e| EngineError::validation(format!("manifest.json 解析失败：{e}")))?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// 校验清单结构、字段合法性与内部引用一致性。
    pub fn validate(&self) -> EngineResult<()> {
        if self.schema_version != MANIFEST_SCHEMA_VERSION {
            return Err(EngineError::validation(format!(
                "不支持的 manifest schemaVersion：{}（期望 {}）",
                self.schema_version, MANIFEST_SCHEMA_VERSION
            )));
        }
        if !game_id_regex().is_match(&self.game_id) {
            return Err(EngineError::validation(format!(
                "gameId '{}' 不合法，须匹配 ^[a-z][a-z0-9-]{{0,63}}$",
                self.game_id
            )));
        }
        let name_len = self.name.chars().count();
        if !(1..=64).contains(&name_len) {
            return Err(EngineError::validation("插件名称长度须在 1 至 64 个字符之间"));
        }
        Version::parse(&self.version).map_err(|e| {
            EngineError::validation(format!("version '{}' 不是合法的 SemVer：{e}", self.version))
        })?;
        Version::parse(&self.min_engine_version).map_err(|e| {
            EngineError::validation(format!(
                "minEngineVersion '{}' 不是合法的 SemVer：{e}",
                self.min_engine_version
            ))
        })?;
        if self.config_version < 1 {
            return Err(EngineError::validation("configVersion 必须大于或等于 1"));
        }
        if self.task_id.trim().is_empty() {
            return Err(EngineError::validation("taskId 不能为空"));
        }
        validate_safe_rel_path(&self.entry, "entry")?;
        if !self.entry.ends_with(".lua") {
            return Err(EngineError::validation("entry 必须指向 .lua 脚本文件"));
        }
        if !self.default_config.is_object() {
            return Err(EngineError::validation("defaultConfig 必须为 JSON 对象"));
        }

        self.validate_capabilities()?;
        self.validate_client()?;
        self.validate_dependencies()?;
        self.validate_tasks()?;
        if let Some(schema) = &self.settings_schema {
            validate_schema_fields(&schema.fields, "settingsSchema")?;
        }
        self.validate_presets()?;
        Ok(())
    }

    fn validate_capabilities(&self) -> EngineResult<()> {
        if self.capabilities.capture.is_empty() {
            return Err(EngineError::validation("capabilities.capture 不能为空"));
        }
        for id in &self.capabilities.capture {
            if !CAPTURE_IDS.contains(&id.as_str()) {
                return Err(EngineError::validation(format!(
                    "capabilities.capture 包含未知后端：{id}"
                )));
            }
        }
        if !self
            .capabilities
            .capture
            .contains(&self.capabilities.recommended_capture)
        {
            return Err(EngineError::validation(
                "capabilities.recommendedCapture 必须包含在 capabilities.capture 中",
            ));
        }

        if self.capabilities.input.is_empty() {
            return Err(EngineError::validation("capabilities.input 不能为空"));
        }
        for id in &self.capabilities.input {
            if !INPUT_IDS.contains(&id.as_str()) {
                return Err(EngineError::validation(format!(
                    "capabilities.input 包含未知后端：{id}"
                )));
            }
        }
        if !self
            .capabilities
            .input
            .contains(&self.capabilities.recommended_input)
        {
            return Err(EngineError::validation(
                "capabilities.recommendedInput 必须包含在 capabilities.input 中",
            ));
        }
        Ok(())
    }

    fn validate_client(&self) -> EngineResult<()> {
        if self.client.mode == ClientMode::Win32 && self.client.executable.trim().is_empty() {
            return Err(EngineError::validation(
                "client.mode 为 win32 时，client.executable 不能为空",
            ));
        }
        if let Some(ratio) = &self.client.aspect_ratio {
            if ratio.width == 0 || ratio.height == 0 {
                return Err(EngineError::validation("client.aspectRatio 的宽高必须大于 0"));
            }
        }
        if let Some(mask) = &self.client.uid_mask_rect {
            NormRect::new(mask.x, mask.y, mask.w, mask.h)?;
        }
        if let Some(pat) = &self.client.title_pattern {
            Regex::new(pat).map_err(|e| {
                EngineError::validation(format!("client.titlePattern 不是合法正则：{e}"))
            })?;
        }
        Ok(())
    }

    fn validate_dependencies(&self) -> EngineResult<()> {
        let mut ids = HashSet::new();
        for dep in &self.dependencies {
            if dep.id.trim().is_empty() || !ids.insert(dep.id.as_str()) {
                return Err(EngineError::validation(format!(
                    "dependencies 中存在空或重复的 id：'{}'",
                    dep.id
                )));
            }
            if !sha256_regex().is_match(&dep.sha256) {
                return Err(EngineError::validation(format!(
                    "依赖 '{}' 的 sha256 格式无效（须为 64 位十六进制）",
                    dep.id
                )));
            }
            if let Some(url) = &dep.url {
                if !url.starts_with("https://") {
                    return Err(EngineError::validation(format!(
                        "依赖 '{}' 的下载链接必须使用 HTTPS",
                        dep.id
                    )));
                }
            }
            if let Some(extract_to) = &dep.extract_to {
                validate_safe_rel_path(extract_to, "dependencies.extractTo")?;
            }
        }
        Ok(())
    }

    fn validate_tasks(&self) -> EngineResult<()> {
        if self.tasks.is_empty() {
            return Err(EngineError::validation("tasks 至少需要定义一个任务"));
        }
        let mut ids = HashSet::new();
        for task in &self.tasks {
            if task.id.trim().is_empty() || !ids.insert(task.id.as_str()) {
                return Err(EngineError::validation(format!(
                    "任务 id '{}' 为空或重复",
                    task.id
                )));
            }
            if task.name.trim().is_empty() {
                return Err(EngineError::validation(format!(
                    "任务 '{}' 的名称不能为空",
                    task.id
                )));
            }
            if !task.defaults.is_object() {
                return Err(EngineError::validation(format!(
                    "任务 '{}' 的 defaults 必须为 JSON 对象",
                    task.id
                )));
            }
            validate_schema_fields(&task.params_schema, &format!("tasks[{}].paramsSchema", task.id))?;
        }
        Ok(())
    }

    fn validate_presets(&self) -> EngineResult<()> {
        let task_ids: HashSet<&str> = self.tasks.iter().map(|t| t.id.as_str()).collect();
        let mut preset_ids = HashSet::new();
        for preset in &self.presets {
            if preset.id.trim().is_empty() || !preset_ids.insert(preset.id.as_str()) {
                return Err(EngineError::validation(format!(
                    "预设 id '{}' 为空或重复",
                    preset.id
                )));
            }
            if preset.name.trim().is_empty() {
                return Err(EngineError::validation(format!(
                    "预设 '{}' 名称不能为空",
                    preset.id
                )));
            }
            for tid in &preset.tasks {
                if !task_ids.contains(tid.as_str()) {
                    return Err(EngineError::validation(format!(
                        "预设 '{}' 引用了不存在的任务 '{}'",
                        preset.id, tid
                    )));
                }
            }
        }
        Ok(())
    }

    /// 校验当前引擎版本是否满足 `minEngineVersion`。
    pub fn check_engine_version(&self, engine_version: &str) -> EngineResult<()> {
        let current = Version::parse(engine_version).map_err(|e| {
            EngineError::validation(format!("引擎版本号 '{engine_version}' 无效：{e}"))
        })?;
        let required = Version::parse(&self.min_engine_version).map_err(|e| {
            EngineError::validation(format!(
                "minEngineVersion '{}' 无效：{e}",
                self.min_engine_version
            ))
        })?;
        if current < required {
            return Err(EngineError::validation(format!(
                "插件 '{}' 需要引擎版本 >= {}，当前引擎版本为 {}",
                self.game_id, required, current
            )));
        }
        Ok(())
    }

    /// 按当前编译的 `ENGINE_VERSION` 校验兼容性。
    pub fn check_current_engine(&self) -> EngineResult<()> {
        self.check_engine_version(ENGINE_VERSION)
    }

    pub fn find_task(&self, task_id: &str) -> Option<&TaskSpec> {
        self.tasks.iter().find(|t| t.id == task_id)
    }

    /// 校验任务参数并补齐默认值。
    ///
    /// 注意：调用方传入的 `task_id` 既可以是单个任务 `tasks[].id`，
    /// 也可以是插件清单入口 `manifest.task_id`（此时若 config 中含 `tasks` 数组，会逐项校验；
    /// 同时兼容直接对单任务配置校验）。
    pub fn validate_task_params(&self, task_id: &str, config: &Value) -> EngineResult<Value> {
        let obj = config
            .as_object()
            .ok_or_else(|| EngineError::validation("任务配置必须为 JSON 对象"))?;

        if let Some(task) = self.find_task(task_id) {
            return normalize_with_defaults(&task.params_schema, &task.defaults, obj);
        }

        if task_id == self.task_id {
            // 入口任务表模式：合并 default_config 并校验已知子任务参数。
            let mut merged = self
                .default_config
                .as_object()
                .cloned()
                .unwrap_or_default();
            for (k, v) in obj {
                merged.insert(k.clone(), v.clone());
            }
            if let Some(selected) = merged.get("tasks").and_then(Value::as_array) {
                for item in selected {
                    let Some(tid) = item.as_str() else {
                        return Err(EngineError::validation("tasks 列表元素必须为任务 ID 字符串"));
                    };
                    if self.find_task(tid).is_none() {
                        return Err(EngineError::validation(format!("未知任务 ID：{tid}")));
                    }
                }
            }
            if let Some(opts) = merged.get("options").and_then(Value::as_object).cloned() {
                let mut normalized_opts = opts.clone();
                for (tid, sub_cfg) in opts {
                    if let Some(task) = self.find_task(&tid) {
                        let sub_obj = sub_cfg.as_object().ok_or_else(|| {
                            EngineError::validation(format!("任务 '{tid}' 的参数必须为 JSON 对象"))
                        })?;
                        let norm =
                            normalize_with_defaults(&task.params_schema, &task.defaults, sub_obj)?;
                        normalized_opts.insert(tid, norm);
                    }
                }
                merged.insert("options".to_string(), Value::Object(normalized_opts));
            }
            return Ok(Value::Object(merged));
        }

        Err(EngineError::validation(format!(
            "插件 '{}' 中不存在任务 '{}'",
            self.game_id, task_id
        )))
    }
}

/// 按 `SchemaField` 列表校验对象值并填充缺失字段的默认值。
pub fn validate_schema_values(fields: &[SchemaField], input: &Value) -> EngineResult<Value> {
    let obj = input
        .as_object()
        .ok_or_else(|| EngineError::validation("配置必须为 JSON 对象"))?;
    normalize_with_defaults(fields, &Value::Object(Map::new()), obj)
}

fn normalize_with_defaults(
    fields: &[SchemaField],
    defaults: &Value,
    input: &Map<String, Value>,
) -> EngineResult<Value> {
    let mut out = defaults.as_object().cloned().unwrap_or_default();
    for (k, v) in input {
        out.insert(k.clone(), v.clone());
    }
    for field in fields {
        let val = match out.get(&field.key) {
            Some(v) if !v.is_null() => v.clone(),
            _ => {
                if !field.default.is_null() {
                    field.default.clone()
                } else {
                    default_for_type(field.field_type)
                }
            }
        };
        let validated = validate_field_value(field, &val)?;
        out.insert(field.key.clone(), validated);
    }
    Ok(Value::Object(out))
}

fn default_for_type(ty: SchemaFieldType) -> Value {
    match ty {
        SchemaFieldType::Boolean => Value::Bool(false),
        SchemaFieldType::Integer | SchemaFieldType::Number => Value::from(0),
        SchemaFieldType::String | SchemaFieldType::Hotkey => Value::String(String::new()),
        SchemaFieldType::Select => Value::Null,
        SchemaFieldType::Multiselect | SchemaFieldType::StringList | SchemaFieldType::Array => {
            Value::Array(Vec::new())
        }
        SchemaFieldType::Object => Value::Object(Map::new()),
    }
}

fn validate_schema_fields(fields: &[SchemaField], ctx: &str) -> EngineResult<()> {
    let mut keys = HashSet::new();
    for field in fields {
        if field.key.trim().is_empty() || !keys.insert(field.key.as_str()) {
            return Err(EngineError::validation(format!(
                "{ctx} 中存在空或重复的字段 key：'{}'",
                field.key
            )));
        }
        if let Some(pat) = &field.pattern {
            Regex::new(pat).map_err(|e| {
                EngineError::validation(format!(
                    "{ctx}.{} 的 pattern 正则无效：{e}",
                    field.key
                ))
            })?;
        }
        if let Some(pat) = &field.item_pattern {
            Regex::new(pat).map_err(|e| {
                EngineError::validation(format!(
                    "{ctx}.{} 的 itemPattern 正则无效：{e}",
                    field.key
                ))
            })?;
        }
        if let (Some(min), Some(max)) = (field.min, field.max) {
            if min > max {
                return Err(EngineError::validation(format!(
                    "{ctx}.{} 的 min({min}) 大于 max({max})",
                    field.key
                )));
            }
        }
        if matches!(
            field.field_type,
            SchemaFieldType::Select | SchemaFieldType::Multiselect
        ) && field.options.as_ref().is_none_or(Vec::is_empty)
        {
            return Err(EngineError::validation(format!(
                "{ctx}.{} 必须提供非空 options",
                field.key
            )));
        }
        if let Some(sub) = &field.fields {
            validate_schema_fields(sub, &format!("{ctx}.{}", field.key))?;
        }
        if let Some(item) = &field.item_schema {
            validate_schema_fields(&[item.as_ref().clone()], &format!("{ctx}.{}[]", field.key))?;
        }
    }
    Ok(())
}

fn validate_field_value(field: &SchemaField, val: &Value) -> EngineResult<Value> {
    let key = &field.key;
    match field.field_type {
        SchemaFieldType::Boolean => {
            if !val.is_boolean() {
                return Err(EngineError::validation(format!("字段 '{key}' 必须为布尔值")));
            }
            Ok(val.clone())
        }
        SchemaFieldType::Integer => {
            let num = val
                .as_i64()
                .ok_or_else(|| EngineError::validation(format!("字段 '{key}' 必须为整数")))?;
            let f = num as f64;
            if let Some(min) = field.min {
                if f < min {
                    return Err(EngineError::validation(format!(
                        "字段 '{key}' 不能小于 {min}"
                    )));
                }
            }
            if let Some(max) = field.max {
                if f > max {
                    return Err(EngineError::validation(format!(
                        "字段 '{key}' 不能大于 {max}"
                    )));
                }
            }
            Ok(val.clone())
        }
        SchemaFieldType::Number => {
            let num = val
                .as_f64()
                .filter(|v| v.is_finite())
                .ok_or_else(|| EngineError::validation(format!("字段 '{key}' 必须为有限数值")))?;
            if let Some(min) = field.min {
                if num < min {
                    return Err(EngineError::validation(format!(
                        "字段 '{key}' 不能小于 {min}"
                    )));
                }
            }
            if let Some(max) = field.max {
                if num > max {
                    return Err(EngineError::validation(format!(
                        "字段 '{key}' 不能大于 {max}"
                    )));
                }
            }
            Ok(val.clone())
        }
        SchemaFieldType::String => {
            let s = val
                .as_str()
                .ok_or_else(|| EngineError::validation(format!("字段 '{key}' 必须为字符串")))?;
            let len = s.chars().count();
            if let Some(min) = field.min_length {
                if len < min {
                    return Err(EngineError::validation(format!(
                        "字段 '{key}' 长度不能少于 {min}"
                    )));
                }
            }
            if let Some(max) = field.max_length {
                if len > max {
                    return Err(EngineError::validation(format!(
                        "字段 '{key}' 长度不能超过 {max}"
                    )));
                }
            }
            if let Some(pat) = &field.pattern {
                let re = Regex::new(pat)
                    .map_err(|e| EngineError::validation(format!("字段 '{key}' 正则无效：{e}")))?;
                if !re.is_match(s) {
                    return Err(EngineError::validation(format!(
                        "字段 '{key}' 格式不满足约束"
                    )));
                }
            }
            Ok(val.clone())
        }
        SchemaFieldType::Select => {
            let opts = field.options.as_deref().unwrap_or(&[]);
            if !opts.iter().any(|o| &o.value == val) {
                return Err(EngineError::validation(format!(
                    "字段 '{key}' 的值不在允许选项中"
                )));
            }
            Ok(val.clone())
        }
        SchemaFieldType::Multiselect => {
            let arr = val
                .as_array()
                .ok_or_else(|| EngineError::validation(format!("字段 '{key}' 必须为数组")))?;
            let opts = field.options.as_deref().unwrap_or(&[]);
            for item in arr {
                if !opts.iter().any(|o| &o.value == item) {
                    return Err(EngineError::validation(format!(
                        "字段 '{key}' 包含不在允许选项中的值"
                    )));
                }
            }
            Ok(val.clone())
        }
        SchemaFieldType::StringList => {
            let arr = val
                .as_array()
                .ok_or_else(|| EngineError::validation(format!("字段 '{key}' 必须为字符串数组")))?;
            if let Some(max) = field.max_items {
                if arr.len() > max {
                    return Err(EngineError::validation(format!(
                        "字段 '{key}' 最多允许 {max} 项"
                    )));
                }
            }
            let re = match &field.item_pattern {
                Some(pat) => Some(Regex::new(pat).map_err(|e| {
                    EngineError::validation(format!("字段 '{key}' itemPattern 无效：{e}"))
                })?),
                None => None,
            };
            for item in arr {
                let s = item.as_str().ok_or_else(|| {
                    EngineError::validation(format!("字段 '{key}' 的每一项必须为字符串"))
                })?;
                if let Some(re) = &re {
                    if !re.is_match(s) {
                        return Err(EngineError::validation(format!(
                            "字段 '{key}' 的元素 '{s}' 不满足格式要求"
                        )));
                    }
                }
            }
            Ok(val.clone())
        }
        SchemaFieldType::Hotkey => {
            let s = val
                .as_str()
                .ok_or_else(|| EngineError::validation(format!("字段 '{key}' 必须为按键名字符串")))?;
            if !s.is_empty() {
                let upper = s.trim().to_ascii_uppercase();
                if let Some(forbidden) = &field.forbidden {
                    if forbidden
                        .iter()
                        .any(|f| f.trim().eq_ignore_ascii_case(&upper))
                    {
                        return Err(EngineError::validation(format!(
                            "字段 '{key}' 不允许使用禁用按键 '{s}'"
                        )));
                    }
                }
            }
            Ok(val.clone())
        }
        SchemaFieldType::Object => {
            let obj = val
                .as_object()
                .ok_or_else(|| EngineError::validation(format!("字段 '{key}' 必须为对象")))?;
            let sub_fields = field.fields.as_deref().unwrap_or(&[]);
            normalize_with_defaults(sub_fields, &Value::Object(Map::new()), obj)
        }
        SchemaFieldType::Array => {
            let arr = val
                .as_array()
                .ok_or_else(|| EngineError::validation(format!("字段 '{key}' 必须为数组")))?;
            if let Some(min) = field.min_items {
                if arr.len() < min {
                    return Err(EngineError::validation(format!(
                        "字段 '{key}' 至少需要 {min} 项"
                    )));
                }
            }
            if let Some(max) = field.max_items {
                if arr.len() > max {
                    return Err(EngineError::validation(format!(
                        "字段 '{key}' 最多允许 {max} 项"
                    )));
                }
            }
            if let Some(item_schema) = &field.item_schema {
                let mut normalized = Vec::with_capacity(arr.len());
                for item in arr {
                    normalized.push(validate_field_value(item_schema, item)?);
                }
                Ok(Value::Array(normalized))
            } else {
                Ok(val.clone())
            }
        }
    }
}

/// 校验相对路径：禁止绝对路径、盘符、父目录 `..` 或空字符。
pub fn validate_safe_rel_path(rel: &str, what: &str) -> EngineResult<PathBuf> {
    if rel.is_empty() || rel.contains('\0') {
        return Err(EngineError::validation(format!("{what} 路径无效")));
    }
    let normalized = rel.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains(':') {
        return Err(EngineError::validation(format!("{what} 不能使用绝对路径或盘符")));
    }
    let mut out = PathBuf::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(seg) => out.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(EngineError::validation(format!("{what} 包含非法路径片段")));
            }
        }
    }
    if out.as_os_str().is_empty() {
        return Err(EngineError::validation(format!("{what} 路径不能为空")));
    }
    Ok(out)
}

/// 已加载到磁盘目录的插件包。
#[derive(Clone, Debug)]
pub struct LoadedPackage {
    pub manifest: PackManifest,
    pub root_dir: PathBuf,
}

impl LoadedPackage {
    /// 从解包后的目录加载并校验插件包（开发期目录或已解包缓存目录）。
    pub fn from_dir(dir: &Path) -> EngineResult<Self> {
        let root_dir = fs::canonicalize(dir)
            .map_err(|e| EngineError::validation(format!("无法访问插件目录：{e}")))?;
        let manifest_path = root_dir.join("manifest.json");
        let meta = fs::metadata(&manifest_path)
            .map_err(|e| EngineError::validation(format!("缺少 manifest.json：{e}")))?;
        if meta.len() > MAX_MANIFEST_BYTES as u64 {
            return Err(EngineError::validation("manifest.json 超出 512 KiB 限制"));
        }
        let bytes = fs::read(&manifest_path)
            .map_err(|e| EngineError::validation(format!("读取 manifest.json 失败：{e}")))?;
        let manifest = PackManifest::parse_json(&bytes)?;
        let entry_path = root_dir.join(validate_safe_rel_path(&manifest.entry, "entry")?);
        if !entry_path.is_file() {
            return Err(EngineError::validation(format!(
                "入口脚本不存在：{}",
                manifest.entry
            )));
        }
        Ok(Self { manifest, root_dir })
    }

    /// 将 `.ompkg`（ZIP）校验并安全解包到 `extract_to` 后加载。
    pub fn from_ompkg(ompkg_path: &Path, extract_to: &Path) -> EngineResult<Self> {
        let meta = fs::metadata(ompkg_path)
            .map_err(|e| EngineError::validation(format!("无法读取插件包：{e}")))?;
        if meta.len() > MAX_OMPKG_BYTES {
            return Err(EngineError::validation("插件包大小超过 96 MiB 上限"));
        }
        let file = File::open(ompkg_path)
            .map_err(|e| EngineError::validation(format!("无法打开插件包：{e}")))?;
        let mut archive = ZipArchive::new(file)
            .map_err(|e| EngineError::validation(format!("插件包不是合法的 ZIP 归档：{e}")))?;

        fs::create_dir_all(extract_to)
            .map_err(|e| EngineError::failed(format!("无法创建解包目录：{e}")))?;

        let mut total_unpacked: u64 = 0;
        let max_unpacked: u64 = MAX_OMPKG_BYTES * 4;
        for i in 0..archive.len() {
            let mut entry = archive
                .by_index(i)
                .map_err(|e| EngineError::validation(format!("读取归档条目失败：{e}")))?;
            let raw_name = entry.name().to_string();
            let rel = validate_safe_rel_path(&raw_name, "zip entry")?;
            let target = extract_to.join(&rel);
            if entry.is_dir() {
                fs::create_dir_all(&target)
                    .map_err(|e| EngineError::failed(format!("创建目录失败：{e}")))?;
                continue;
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| EngineError::failed(format!("创建父目录失败：{e}")))?;
            }
            let mut out = File::create(&target)
                .map_err(|e| EngineError::failed(format!("写入解包文件失败：{e}")))?;
            let copied = io::copy(&mut entry, &mut out)
                .map_err(|e| EngineError::failed(format!("解压文件失败：{e}")))?;
            total_unpacked = total_unpacked.saturating_add(copied);
            if total_unpacked > max_unpacked {
                return Err(EngineError::validation("插件包解压总大小超出安全上限"));
            }
        }
        Self::from_dir(extract_to)
    }

    /// 定位包内 `scripts/` 下的脚本文件，确保规范化后不越界。
    pub fn resolve_script(&self, rel: &str) -> EngineResult<PathBuf> {
        let scripts_root = self.root_dir.join("scripts");
        let canonical_root = fs::canonicalize(&scripts_root)
            .map_err(|e| EngineError::validation(format!("插件包缺少 scripts 目录：{e}")))?;
        let safe = validate_safe_rel_path(rel, "script")?;
        let candidate = canonical_root.join(safe);
        let canonical = fs::canonicalize(&candidate)
            .map_err(|e| EngineError::validation(format!("脚本不存在：{e}")))?;
        if !canonical.starts_with(&canonical_root) || !canonical.is_file() {
            return Err(EngineError::validation("脚本路径越出 scripts 目录"));
        }
        Ok(canonical)
    }

    /// 定位包内 `assets/` 下的资源文件，确保规范化后不越界。
    pub fn resolve_asset(&self, rel: &str) -> EngineResult<PathBuf> {
        let assets_root = self.root_dir.join("assets");
        let canonical_root = fs::canonicalize(&assets_root)
            .map_err(|e| EngineError::validation(format!("插件包缺少 assets 目录：{e}")))?;
        let safe = validate_safe_rel_path(rel, "asset")?;
        let candidate = canonical_root.join(safe);
        let canonical = fs::canonicalize(&candidate)
            .map_err(|e| EngineError::validation(format!("资源不存在：{e}")))?;
        if !canonical.starts_with(&canonical_root) || !canonical.is_file() {
            return Err(EngineError::validation("资源路径越出 assets 目录"));
        }
        Ok(canonical)
    }

    pub fn entry_path(&self) -> EngineResult<PathBuf> {
        let rel = validate_safe_rel_path(&self.manifest.entry, "entry")?;
        let candidate = self.root_dir.join(rel);
        let canonical = fs::canonicalize(&candidate)
            .map_err(|e| EngineError::validation(format!("入口脚本不存在：{e}")))?;
        if !canonical.starts_with(&self.root_dir) {
            return Err(EngineError::validation("入口脚本越出插件包目录"));
        }
        Ok(canonical)
    }
}

/// 不解包直接从 `.ompkg` 读取并校验 `manifest.json`（供宿主安装前检查影响范围）。
pub fn read_manifest_from_ompkg(ompkg_path: &Path) -> EngineResult<PackManifest> {
    let meta = fs::metadata(ompkg_path)
        .map_err(|e| EngineError::validation(format!("无法读取插件包：{e}")))?;
    if meta.len() > MAX_OMPKG_BYTES {
        return Err(EngineError::validation("插件包大小超过 96 MiB 上限"));
    }
    let file = File::open(ompkg_path)
        .map_err(|e| EngineError::validation(format!("无法打开插件包：{e}")))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| EngineError::validation(format!("插件包不是合法的 ZIP 归档：{e}")))?;
    let mut entry = archive
        .by_name("manifest.json")
        .map_err(|e| EngineError::validation(format!("插件包缺少 manifest.json：{e}")))?;
    let mut buf = Vec::new();
    entry
        .by_ref()
        .take(MAX_MANIFEST_BYTES as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| EngineError::validation(format!("读取 manifest.json 失败：{e}")))?;
    PackManifest::parse_json(&buf)
}

/// `features.json` 最大字节数（2 MiB）。
pub const MAX_FEATURES_BYTES: usize = 2 * 1024 * 1024;

fn default_ref_width() -> u32 {
    crate::vision::DEFAULT_REF_WIDTH
}

fn default_ref_height() -> u32 {
    crate::vision::DEFAULT_REF_HEIGHT
}

fn default_feature_threshold() -> f32 {
    0.85
}

fn feature_name_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-zA-Z0-9_-]{1,128}$").expect("valid regex"))
}

/// 严格校验特征或区域名称（仅允许 `[a-zA-Z0-9_-]`，长度 1..=128，防止路径穿越）。
pub fn validate_feature_name(name: &str) -> EngineResult<()> {
    if !feature_name_regex().is_match(name) {
        return Err(EngineError::validation(format!(
            "特征名称 '{name}' 不合法，仅允许字母、数字、下划线和连字符（1–128 字符）"
        )));
    }
    Ok(())
}

/// `assets/features.json` 中的单个视觉特征定义。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeatureSpec {
    pub template: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#box: Option<NormRect>,
    #[serde(default = "default_feature_threshold")]
    pub threshold: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ref_width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ref_height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preprocess: Option<crate::vision::ImagePreprocess>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h_variance: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub v_variance: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h_center: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub v_center: Option<bool>,
    #[serde(default)]
    pub description: String,
}

/// 插件包 `<packDir>/assets/features.json` 特征与归一化区域目录。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeatureCatalog {
    #[serde(default = "default_ref_width")]
    pub reference_width: u32,
    #[serde(default = "default_ref_height")]
    pub reference_height: u32,
    #[serde(default)]
    pub boxes: BTreeMap<String, NormRect>,
    #[serde(default)]
    pub features: BTreeMap<String, FeatureSpec>,
}

impl Default for FeatureCatalog {
    fn default() -> Self {
        Self {
            reference_width: default_ref_width(),
            reference_height: default_ref_height(),
            boxes: BTreeMap::new(),
            features: BTreeMap::new(),
        }
    }
}

impl FeatureCatalog {
    /// 解析并校验 `features.json` 原始字节。
    pub fn parse_json(bytes: &[u8]) -> EngineResult<Self> {
        if bytes.len() > MAX_FEATURES_BYTES {
            return Err(EngineError::validation(format!(
                "features.json 大小超出上限（最大 {} 字节）",
                MAX_FEATURES_BYTES
            )));
        }
        let catalog: Self = serde_json::from_slice(bytes)
            .map_err(|e| EngineError::validation(format!("features.json 解析失败：{e}")))?;
        catalog.validate()?;
        Ok(catalog)
    }

    /// 校验参考分辨率、所有命名区域与特征配置。
    pub fn validate(&self) -> EngineResult<()> {
        if self.reference_width == 0 || self.reference_height == 0 {
            return Err(EngineError::validation(
                "features.json 的 referenceWidth 与 referenceHeight 必须大于 0",
            ));
        }
        for (name, rect) in &self.boxes {
            validate_feature_name(name)?;
            NormRect::new(rect.x, rect.y, rect.w, rect.h)?;
        }
        for (name, spec) in &self.features {
            validate_feature_name(name)?;
            validate_safe_rel_path(&spec.template, &format!("features[{name}].template"))?;
            if !spec.threshold.is_finite() || !(0.0..=1.0).contains(&spec.threshold) {
                return Err(EngineError::validation(format!(
                    "特征 '{name}' 的 threshold 必须在 [0.0, 1.0] 范围内"
                )));
            }
            if let Some(rect) = &spec.r#box {
                NormRect::new(rect.x, rect.y, rect.w, rect.h)?;
            }
            match (spec.ref_width, spec.ref_height) {
                (Some(rw), Some(rh)) if rw > 0 && rh > 0 => {}
                (None, None) => {}
                _ => {
                    return Err(EngineError::validation(format!(
                        "特征 '{name}' 的 refWidth 与 refHeight 必须同时设置且大于 0"
                    )));
                }
            }
            if let Some(ref pre) = spec.preprocess {
                pre.validate()?;
            }
            if let Some(hv) = spec.h_variance {
                if !hv.is_finite() || !(0.0..=1.0).contains(&hv) {
                    return Err(EngineError::validation(format!(
                        "特征 '{name}' 的 hVariance 必须在 [0.0, 1.0] 范围内"
                    )));
                }
            }
            if let Some(vv) = spec.v_variance {
                if !vv.is_finite() || !(0.0..=1.0).contains(&vv) {
                    return Err(EngineError::validation(format!(
                        "特征 '{name}' 的 vVariance 必须在 [0.0, 1.0] 范围内"
                    )));
                }
            }
        }
        Ok(())
    }

    /// 从磁盘读取并校验 `features.json`。
    pub fn load_from_file(path: &Path) -> EngineResult<Self> {
        let meta = fs::metadata(path)
            .map_err(|e| EngineError::validation(format!("无法访问 features.json：{e}")))?;
        if meta.len() > MAX_FEATURES_BYTES as u64 {
            return Err(EngineError::validation("features.json 超出 2 MiB 上限"));
        }
        let bytes = fs::read(path)
            .map_err(|e| EngineError::validation(format!("读取 features.json 失败：{e}")))?;
        Self::parse_json(&bytes)
    }

    /// 校验后以格式化 JSON 写入磁盘。
    pub fn save_to_file(&self, path: &Path) -> EngineResult<()> {
        self.validate()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| EngineError::failed(format!("创建 features.json 目录失败：{e}")))?;
        }
        let mut bytes = serde_json::to_vec_pretty(self)
            .map_err(|e| EngineError::failed(format!("序列化 features.json 失败：{e}")))?;
        bytes.push(b'\n');
        fs::write(path, bytes)
            .map_err(|e| EngineError::failed(format!("写入 features.json 失败：{e}")))
    }
}
