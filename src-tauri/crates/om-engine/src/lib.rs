//! OneManager 通用插件引擎：协议、插件包、采集、输入、Lua 沙箱与 Runner。
//! 本 crate 不依赖 Tauri、WebView2 或调度器，也不包含任何游戏特例。

pub mod capture;
pub mod client;
pub mod control;
pub mod error;
pub mod frame;
pub mod geometry;
pub mod input;
pub mod lua;
pub mod package;
pub mod protocol;
pub mod runner;
pub mod storage;
pub mod target;
pub mod vision;

/// 引擎版本号（SemVer），供插件清单 `minEngineVersion` 兼容性校验使用。
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");
