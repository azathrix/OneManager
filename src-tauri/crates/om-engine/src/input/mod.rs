//! 可插拔输入后端、通用键位表与长按守卫。不包含任何游戏键位约定。

mod foreground;
mod keymap;
mod uipi;
mod virtual_input;
mod window_message;

pub use foreground::ForegroundSendInput;
pub use keymap::KeyMap;
pub use virtual_input::{InputEvent, VirtualInput};
pub use window_message::WindowMessageInput;

use crate::{
    error::{EngineError, EngineResult},
    geometry::NormPoint,
    target::WindowTarget,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// 输入后端标识，与插件清单 `capabilities.input` 的取值一致。
pub const INPUT_IDS: [&str; 3] = ["window_message", "foreground_send_input", "virtual"];

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    XButton1,
    XButton2,
}

impl MouseButton {
    pub fn parse(text: &str) -> EngineResult<Self> {
        match text.to_ascii_lowercase().as_str() {
            "left" => Ok(Self::Left),
            "right" => Ok(Self::Right),
            "middle" => Ok(Self::Middle),
            "xbutton1" | "x1" | "mouse4" => Ok(Self::XButton1),
            "xbutton2" | "x2" | "mouse5" => Ok(Self::XButton2),
            other => Err(EngineError::validation(format!("未知的鼠标按键：{other}"))),
        }
    }
}

/// 输入后端只负责发送单个原子事件；按下与释放的配对由 [`HeldInputGuard`] 保证。
pub trait InputBackend: Send + Sync {
    fn id(&self) -> &'static str;
    /// 发送前的权限与目标检查（如 UIPI 完整性级别、前台窗口）。
    fn preflight(&self, target: &WindowTarget) -> EngineResult<()>;
    fn mouse_move(&self, target: &WindowTarget, point: NormPoint) -> EngineResult<()>;
    fn mouse_button(
        &self,
        target: &WindowTarget,
        point: NormPoint,
        button: MouseButton,
        down: bool,
    ) -> EngineResult<()>;
    fn mouse_wheel(&self, target: &WindowTarget, point: NormPoint, detents: i16)
        -> EngineResult<()>;
    fn key_event(&self, target: &WindowTarget, vk: u16, down: bool) -> EngineResult<()>;
    /// 发送 Unicode 文本输入（默认返回未实现，由各后端按需支持）。
    fn input_text(&self, _target: &WindowTarget, _text: &str) -> EngineResult<()> {
        Err(EngineError::not_implemented("InputBackend::input_text"))
    }
    /// 启停后台防抢光标守卫（默认空操作，仅支持后台消息输入的后端需要）。
    fn set_cursor_guard(&self, _enabled: bool) {}
    fn cursor_guard_enabled(&self) -> bool {
        false
    }
}

/// 按标识创建输入后端。
pub fn create_input(id: &str) -> EngineResult<Arc<dyn InputBackend>> {
    Ok(match id {
        "window_message" => Arc::new(WindowMessageInput::new()),
        "foreground_send_input" => Arc::new(ForegroundSendInput::new()),
        "virtual" => Arc::new(VirtualInput::new()),
        other => return Err(EngineError::validation(format!("未知的输入方式：{other}"))),
    })
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Held {
    Key(u16),
    Mouse(MouseButton, NormPointBits),
}

/// 可用于哈希集合的归一化坐标包装，避免浮点比较歧义。
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct NormPointBits {
    x: u32,
    y: u32,
}

impl From<NormPoint> for NormPointBits {
    fn from(p: NormPoint) -> Self {
        Self {
            x: p.x.to_bits(),
            y: p.y.to_bits(),
        }
    }
}

impl From<NormPointBits> for NormPoint {
    fn from(b: NormPointBits) -> Self {
        Self {
            x: f32::from_bits(b.x),
            y: f32::from_bits(b.y),
        }
    }
}

impl Held {
    pub fn mouse(button: MouseButton, point: NormPoint) -> Self {
        Self::Mouse(button, NormPointBits::from(point))
    }
}

/// 长按守卫：创建时发送按下，释放或析构时补发抬起。
/// 补发前校验目标窗口仍属于本任务，避免向被复用的句柄发送输入；
/// 释放不受取消或暂停影响，确保异常、超时、取消时都能抬键。
pub struct HeldInputGuard<'a> {
    input: &'a dyn InputBackend,
    target: &'a WindowTarget,
    held: Option<Held>,
}

impl<'a> HeldInputGuard<'a> {
    pub fn press(
        input: &'a dyn InputBackend,
        target: &'a WindowTarget,
        held: Held,
    ) -> EngineResult<Self> {
        target.check()?;
        match held {
            Held::Key(vk) => input.key_event(target, vk, true)?,
            Held::Mouse(button, point) => {
                input.mouse_button(target, point.into(), button, true)?
            }
        }
        Ok(Self {
            input,
            target,
            held: Some(held),
        })
    }

    pub fn held(&self) -> Option<Held> {
        self.held
    }

    /// 主动释放并返回释放结果；之后析构不再重复发送。
    pub fn release(mut self) -> EngineResult<()> {
        self.release_inner()
    }

    fn release_inner(&mut self) -> EngineResult<()> {
        let Some(held) = self.held.take() else {
            return Ok(());
        };
        self.target.check()?;
        match held {
            Held::Key(vk) => self.input.key_event(self.target, vk, false),
            Held::Mouse(button, point) => {
                self.input
                    .mouse_button(self.target, point.into(), button, false)
            }
        }
    }
}

impl Drop for HeldInputGuard<'_> {
    fn drop(&mut self) {
        let _ = self.release_inner();
    }
}
