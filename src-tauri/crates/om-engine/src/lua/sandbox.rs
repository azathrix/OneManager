//! Lua 5.4 沙箱构造、受限 `require`、指令取消 Hook 与错误对象桥接。

use crate::{
    control::ExecutionControl,
    error::{EngineError, EngineResult, ErrorKind},
};
use mlua::{
    Function, HookTriggers, Lua, LuaOptions, MultiValue, Result as LuaResult, StdLib, Table, Value,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

/// 指令 Hook 触发周期：每 10,000 条字节码指令检查一次取消与暂停。
pub const HOOK_INSTRUCTION_INTERVAL: u32 = 10_000;

/// 把 `EngineError` 包装为 `mlua::Error`，跨 Lua 边界保留精确 `ErrorKind`。
pub(crate) fn to_lua_err(err: EngineError) -> mlua::Error {
    mlua::Error::external(err)
}

/// 从 `mlua::Error` 中提取 `(ErrorKind, message)`。
pub(crate) fn extract_engine_error(err: &mlua::Error) -> EngineError {
    match err {
        mlua::Error::ExternalError(ext) => {
            if let Some(e) = ext.downcast_ref::<EngineError>() {
                return e.clone();
            }
            EngineError::failed(ext.to_string())
        }
        mlua::Error::CallbackError { cause, .. } => extract_engine_error(cause),
        other => EngineError::failed(other.to_string()),
    }
}

/// 构造 Lua 侧标准错误对象 `{ kind, message }`，带 `__tostring` 元方法。
pub(crate) fn make_error_table(lua: &Lua, err: &EngineError) -> LuaResult<Table> {
    let tbl = lua.create_table()?;
    tbl.set("kind", err.kind.as_str())?;
    tbl.set("message", err.message.as_str())?;
    let mt = lua.create_table()?;
    mt.set(
        "__tostring",
        lua.create_function(|_, t: Table| {
            t.get::<String>("message")
                .or_else(|_| Ok("engine error".to_string()))
        })?,
    )?;
    tbl.set_metatable(Some(mt))?;
    Ok(tbl)
}

/// 从任意 Lua 值提取错误类别（供 `om.error_kind(err)` 使用）。
pub(crate) fn value_error_kind(val: &Value) -> Option<String> {
    match val {
        Value::Error(err) => Some(extract_engine_error(err).kind.as_str().to_string()),
        Value::Table(tbl) => tbl
            .get::<Option<String>>("kind")
            .ok()
            .flatten()
            .filter(|k| ErrorKind::parse(k).is_some()),
        Value::String(_) => Some(ErrorKind::Failed.as_str().to_string()),
        _ => None,
    }
}

/// 创建受限 Lua 5.4 沙箱：
/// - 仅启用 TABLE/STRING/MATH/UTF8/COROUTINE 及受控 `os`（clock/time/date/difftime）
/// - 禁用 `io`、`package`、`debug`、`dofile`、`loadfile`、`load`、`loadstring`
/// - 安装受限 `require`（仅允许 `scripts/` 内 `.lua` / `/init.lua`，防越界与 C 库，带缓存）
/// - 包装 `pcall`/`xpcall` 使引擎错误以 `{ kind, message }` 暴露给 Lua
/// - 安装每 10,000 条指令检查 `ExecutionControl` 的 Hook
pub(crate) fn create_sandbox(
    scripts_dir: Option<&Path>,
    control: ExecutionControl,
) -> EngineResult<Lua> {
    let libs = StdLib::TABLE
        | StdLib::STRING
        | StdLib::MATH
        | StdLib::UTF8
        | StdLib::COROUTINE
        | StdLib::OS;
    let lua = Lua::new_with(libs, LuaOptions::default())
        .map_err(|e| EngineError::failed(format!("无法创建 Lua 虚拟机：{e}")))?;

    let globals = lua.globals();

    // 1. 裁剪 os，仅保留只读时间函数。
    let safe_os = lua
        .create_table()
        .map_err(|e| EngineError::failed(format!("初始化 os 沙箱失败：{e}")))?;
    if let Ok(orig_os) = globals.get::<Table>("os") {
        for name in ["clock", "time", "date", "difftime"] {
            if let Ok(val) = orig_os.get::<Value>(name) {
                let _ = safe_os.set(name, val);
            }
        }
    }
    globals
        .set("os", safe_os)
        .map_err(|e| EngineError::failed(format!("写入安全 os 失败：{e}")))?;

    // 2. 移除危险全局符号。
    for forbidden in [
        "io",
        "package",
        "debug",
        "dofile",
        "loadfile",
        "load",
        "loadstring",
        "collectgarbage",
    ] {
        let _ = globals.set(forbidden, Value::Nil);
    }

    // 3. 包装 pcall / xpcall，使 Lua 捕获到的引擎错误变成 { kind, message }。
    install_error_wrappers(&lua)?;

    // 4. 安装受限 require（即使 scripts_dir 为 None 也要安装，避免留空或泄漏）。
    install_restricted_require(&lua, scripts_dir)?;

    // 5. 安装指令计数 Hook：取消与暂停最迟 10,000 条指令生效；
    //    取消标志粘滞，即使 pcall 吞掉错误，下一次 Hook 仍会立即再次中断。
    let hook_control = control;
    lua.set_hook(
        HookTriggers::new().every_nth_instruction(HOOK_INSTRUCTION_INTERVAL),
        move |_lua, _debug| {
            if let Err(err) = hook_control.check() {
                return Err(to_lua_err(err));
            }
            Ok(mlua::VmState::Continue)
        },
    )
    .map_err(|e| EngineError::failed(format!("安装取消 Hook 失败：{e}")))?;

    Ok(lua)
}

fn install_error_wrappers(lua: &Lua) -> EngineResult<()> {
    let normalize = lua
        .create_function(|lua, val: Value| match &val {
            Value::Error(err) => {
                let engine_err = extract_engine_error(err);
                Ok(Value::Table(make_error_table(lua, &engine_err)?))
            }
            _ => Ok(val),
        })
        .map_err(|e| EngineError::failed(format!("创建错误归一化函数失败：{e}")))?;

    let globals = lua.globals();
    let raw_pcall: Function = globals
        .get("pcall")
        .map_err(|e| EngineError::failed(format!("读取 pcall 失败：{e}")))?;
    let raw_xpcall: Function = globals
        .get("xpcall")
        .map_err(|e| EngineError::failed(format!("读取 xpcall 失败：{e}")))?;

    let norm_for_pcall = normalize.clone();
    let wrapped_pcall = lua
        .create_function(move |_lua, args: MultiValue| {
            let results: MultiValue = raw_pcall.call(args)?;
            if let Some(Value::Boolean(false)) = results.front() {
                let mut iter = results.into_iter();
                let first = iter.next().unwrap_or(Value::Boolean(false));
                let err = iter.next().unwrap_or(Value::Nil);
                let normalized: Value = norm_for_pcall.call(err)?;
                let mut out = MultiValue::new();
                out.push_back(first);
                out.push_back(normalized);
                return Ok(out);
            }
            Ok(results)
        })
        .map_err(|e| EngineError::failed(format!("包装 pcall 失败：{e}")))?;

    let wrapped_xpcall = lua
        .create_function(move |lua, args: MultiValue| {
            let mut iter = args.into_iter();
            let func = iter.next().unwrap_or(Value::Nil);
            let msgh = iter.next().unwrap_or(Value::Nil);
            let norm = normalize.clone();
            let wrapped_msgh = match msgh {
                Value::Function(handler) => lua.create_function(move |_, err: Value| {
                    let normalized: Value = norm.call(err)?;
                    handler.call::<Value>(normalized)
                })?,
                other => {
                    return raw_xpcall.call((func, other));
                }
            };
            let mut call_args = MultiValue::new();
            call_args.push_back(func);
            call_args.push_back(Value::Function(wrapped_msgh));
            for extra in iter {
                call_args.push_back(extra);
            }
            raw_xpcall.call::<MultiValue>(call_args)
        })
        .map_err(|e| EngineError::failed(format!("包装 xpcall 失败：{e}")))?;

    globals
        .set("pcall", wrapped_pcall)
        .map_err(|e| EngineError::failed(format!("替换 pcall 失败：{e}")))?;
    globals
        .set("xpcall", wrapped_xpcall)
        .map_err(|e| EngineError::failed(format!("替换 xpcall 失败：{e}")))?;
    Ok(())
}

fn install_restricted_require(lua: &Lua, scripts_dir: Option<&Path>) -> EngineResult<()> {
    let canonical_root: Option<Arc<PathBuf>> = match scripts_dir {
        Some(dir) if dir.is_dir() => Some(Arc::new(
            fs::canonicalize(dir)
                .map_err(|e| EngineError::validation(format!("无法规范化 scripts 目录：{e}")))?,
        )),
        _ => None,
    };

    let cache = lua
        .create_table()
        .map_err(|e| EngineError::failed(format!("创建 require 缓存失败：{e}")))?;
    lua.set_named_registry_value("__om_require_cache", cache)
        .map_err(|e| EngineError::failed(format!("注册 require 缓存失败：{e}")))?;

    let require_fn = lua
        .create_function(move |lua, modname: String| {
            let Some(root) = &canonical_root else {
                return Err(to_lua_err(EngineError::validation(
                    "当前运行环境未挂载 scripts 目录，禁止 require",
                )));
            };

            let cache: Table = lua.named_registry_value("__om_require_cache")?;
            if let Ok(cached) = cache.get::<Value>(modname.as_str()) {
                if !cached.is_nil() {
                    return Ok(cached);
                }
            }

            let target = resolve_module_path(root, &modname).map_err(to_lua_err)?;
            let source = fs::read_to_string(&target)
                .map_err(|e| to_lua_err(EngineError::failed(format!("读取模块 '{modname}' 失败：{e}"))))?;
            let chunk_name = format!("@{}", modname.replace('.', "/"));
            let result: Value = lua.load(&source).set_name(&chunk_name).eval()?;
            let stored = if result.is_nil() {
                Value::Boolean(true)
            } else {
                result
            };
            cache.set(modname.as_str(), stored.clone())?;
            Ok(stored)
        })
        .map_err(|e| EngineError::failed(format!("创建 require 函数失败：{e}")))?;

    lua.globals()
        .set("require", require_fn)
        .map_err(|e| EngineError::failed(format!("注册 require 失败：{e}")))?;
    Ok(())
}

/// 将 `modname`（如 `foo.bar`）解析到 `<scripts_root>/foo/bar.lua` 或 `<scripts_root>/foo/bar/init.lua`。
/// 严格拒绝 `..`、绝对路径、驱动器盘符、反斜杠/斜杠越界及 C 动态库后缀。
fn resolve_module_path(scripts_root: &Path, modname: &str) -> EngineResult<PathBuf> {
    let trimmed = modname.trim();
    if trimmed.is_empty()
        || trimmed.contains('\0')
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
    {
        return Err(EngineError::validation(format!(
            "非法模块名 '{modname}'：禁止路径穿越、斜杠或绝对路径"
        )));
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.ends_with(".dll") || lower.ends_with(".so") || lower.ends_with(".dylib") {
        return Err(EngineError::validation(format!(
            "禁止加载原生动态库模块：'{modname}'"
        )));
    }

    let segments: Vec<&str> = trimmed.split('.').collect();
    if segments.iter().any(|s| s.is_empty()) {
        return Err(EngineError::validation(format!(
            "模块名 '{modname}' 包含空段"
        )));
    }

    let mut rel = PathBuf::new();
    for seg in &segments {
        rel.push(seg);
    }

    let direct = scripts_root.join(rel.with_extension("lua"));
    let init = scripts_root.join(&rel).join("init.lua");
    let candidate = if direct.is_file() {
        direct
    } else if init.is_file() {
        init
    } else {
        return Err(EngineError::validation(format!(
            "找不到模块 '{modname}'（仅允许 scripts/ 内的 .lua 模块）"
        )));
    };

    let canonical = fs::canonicalize(&candidate)
        .map_err(|e| EngineError::validation(format!("无法访问模块 '{modname}'：{e}")))?;
    if !canonical.starts_with(scripts_root) || !canonical.is_file() {
        return Err(EngineError::validation(format!(
            "模块 '{modname}' 越出 scripts 目录，已拒绝加载"
        )));
    }
    Ok(canonical)
}
