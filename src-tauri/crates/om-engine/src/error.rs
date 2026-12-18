use serde::{Deserialize, Serialize};
use std::fmt;

/// 引擎错误分类。Lua 侧通过 `om.error_kind(err)` 读取对应的蛇形字符串。
/// `Failed` 用于没有更具体分类的普通错误（含脚本自身的运行时错误）。
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    Cancelled,
    WindowLost,
    InputDenied,
    Timeout,
    Validation,
    DependencyMissing,
    UnknownOutcome,
    NotImplemented,
    Failed,
}

impl ErrorKind {
    pub const ALL: [ErrorKind; 9] = [
        Self::Cancelled,
        Self::WindowLost,
        Self::InputDenied,
        Self::Timeout,
        Self::Validation,
        Self::DependencyMissing,
        Self::UnknownOutcome,
        Self::NotImplemented,
        Self::Failed,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cancelled => "cancelled",
            Self::WindowLost => "window_lost",
            Self::InputDenied => "input_denied",
            Self::Timeout => "timeout",
            Self::Validation => "validation",
            Self::DependencyMissing => "dependency_missing",
            Self::UnknownOutcome => "unknown_outcome",
            Self::NotImplemented => "not_implemented",
            Self::Failed => "failed",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EngineError {
    pub kind: ErrorKind,
    pub message: String,
}

pub type EngineResult<T> = Result<T, EngineError>;

impl EngineError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
    pub fn cancelled() -> Self {
        Self::new(ErrorKind::Cancelled, "任务已取消")
    }
    pub fn validation(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Validation, message)
    }
    pub fn window_lost(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::WindowLost, message)
    }
    pub fn input_denied(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::InputDenied, message)
    }
    pub fn timeout(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Timeout, message)
    }
    pub fn dependency_missing(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::DependencyMissing, message)
    }
    pub fn failed(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Failed, message)
    }
    pub fn not_implemented(what: &str) -> Self {
        Self::new(
            ErrorKind::NotImplemented,
            format!("{what} 尚未实现（当前引擎版本预留接口）"),
        )
    }
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for EngineError {}

/// 把 Windows API 错误转成引擎错误，保留上下文说明。
pub(crate) fn win<T>(
    result: windows::core::Result<T>,
    context: &str,
    kind: ErrorKind,
) -> EngineResult<T> {
    result.map_err(|error| EngineError::new(kind, format!("{context}：{error}")))
}
