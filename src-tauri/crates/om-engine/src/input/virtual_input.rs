use super::{InputBackend, MouseButton};
use crate::{error::EngineResult, geometry::NormPoint, target::WindowTarget};
use serde::Serialize;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

/// 虚拟输入记录的事件，坐标为归一化值。
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum InputEvent {
    MouseMove { x: f32, y: f32 },
    MouseButton { button: MouseButton, down: bool, x: f32, y: f32 },
    Wheel { x: f32, y: f32, detents: i16 },
    Key { vk: u16, down: bool },
    Text { text: String },
}

type Observer = Box<dyn Fn(&InputEvent) + Send + Sync>;

/// 虚拟输入：只记录事件供断言或实时日志，不向任何窗口发送消息。
#[derive(Default)]
pub struct VirtualInput {
    log: Arc<Mutex<Vec<InputEvent>>>,
    observer: Option<Observer>,
    cursor_guard_enabled: AtomicBool,
}

impl VirtualInput {
    pub fn new() -> Self {
        Self::default()
    }

    /// 每记录一个事件时回调（Runner 用来把事件转成实时日志）。
    pub fn with_observer(mut self, observer: impl Fn(&InputEvent) + Send + Sync + 'static) -> Self {
        self.observer = Some(Box::new(observer));
        self
    }

    /// 共享的事件记录，可在任务运行前取出用于断言。
    pub fn log(&self) -> Arc<Mutex<Vec<InputEvent>>> {
        Arc::clone(&self.log)
    }

    pub fn events(&self) -> Vec<InputEvent> {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn record(&self, event: InputEvent) -> EngineResult<()> {
        if let Some(observer) = &self.observer {
            observer(&event);
        }
        self.log.lock().unwrap_or_else(|e| e.into_inner()).push(event);
        Ok(())
    }
}

impl InputBackend for VirtualInput {
    fn id(&self) -> &'static str {
        "virtual"
    }
    fn preflight(&self, target: &WindowTarget) -> EngineResult<()> {
        target.check()
    }
    fn mouse_move(&self, _target: &WindowTarget, p: NormPoint) -> EngineResult<()> {
        self.record(InputEvent::MouseMove { x: p.x, y: p.y })
    }
    fn mouse_button(
        &self,
        _target: &WindowTarget,
        p: NormPoint,
        button: MouseButton,
        down: bool,
    ) -> EngineResult<()> {
        self.record(InputEvent::MouseButton {
            button,
            down,
            x: p.x,
            y: p.y,
        })
    }
    fn mouse_wheel(&self, _target: &WindowTarget, p: NormPoint, detents: i16) -> EngineResult<()> {
        self.record(InputEvent::Wheel {
            x: p.x,
            y: p.y,
            detents,
        })
    }
    fn key_event(&self, _target: &WindowTarget, vk: u16, down: bool) -> EngineResult<()> {
        self.record(InputEvent::Key { vk, down })
    }
    fn input_text(&self, _target: &WindowTarget, text: &str) -> EngineResult<()> {
        self.record(InputEvent::Text {
            text: text.to_string(),
        })
    }
    fn set_cursor_guard(&self, enabled: bool) {
        self.cursor_guard_enabled.store(enabled, Ordering::Release);
    }
    fn cursor_guard_enabled(&self) -> bool {
        self.cursor_guard_enabled.load(Ordering::Acquire)
    }
}
