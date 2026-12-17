use super::{assist::combat, Line, Point, Session};
use std::{
    thread,
    time::{Duration, Instant},
};

pub(super) trait Control {
    fn preflight(&self) -> Result<(), String> {
        Ok(())
    }
    fn read(&self, score: bool) -> Result<Vec<Line>, String>;
    fn read_combat(&self) -> Result<Vec<Line>, String> {
        self.read(false)
    }
    fn read_combat_frame(&self) -> Result<combat::Frame, String> {
        self.read_combat().map(Into::into)
    }
    fn walk_forward(&self, _until: Instant) -> Result<(), String> {
        Err("当前控制器不支持定向移动。".into())
    }
    fn wait(&self, ms: u64) -> Result<(), String>;
    fn key(&self, key: u16) -> Result<(), String>;
    fn hold_ability(
        &self,
        _key: u16,
        _duration: Duration,
        _observe: impl FnMut(&[Line]) -> Result<(), String>,
    ) -> Result<(), String> {
        Err("当前控制器不支持长按技能。".into())
    }
    fn click(&self, point: Point) -> Result<(), String>;
    fn hold_left(
        &self,
        _point: Point,
        _duration: Duration,
        _observe: impl FnMut(&[Line]) -> Result<(), String>,
    ) -> Result<(), String> {
        Err("当前控制器不支持定向重击。".into())
    }
    fn move_to(&self, point: Point) -> Result<(), String>;
    fn scroll(&self, _point: Point, _detents: i16) -> Result<(), String> {
        Err("当前控制器不支持列表滚动。".into())
    }
    fn progress(&self, msg: &str);
    fn daily(&self) -> Result<(Vec<Line>, [bool; 5]), String> {
        Ok((self.read(true)?, [false; 5]))
    }
}

impl Control for Session<'_> {
    fn preflight(&self) -> Result<(), String> {
        self.target().map(|_| ())
    }
    fn read_combat(&self) -> Result<Vec<Line>, String> {
        Ok(self.read_combat_frame()?.lines)
    }
    fn walk_forward(&self, until: Instant) -> Result<(), String> {
        self.walk_forward_until(until)
    }
    fn read_combat_frame(&self) -> Result<combat::Frame, String> {
        self.0.check()?;
        self.1.check()?;
        let slots = [0.206, 0.328, 0.450].map(|y| crate::vision::TextRegion {
            left: 0.897,
            right: 0.924,
            top: y - 0.022,
            bottom: y + 0.022,
            foreground_rgb: |r, g, b| r.min(g).min(b) >= 210,
        });
        let (lines, (concerto, ring, forte)) =
            crate::vision::read_frame(self.1.hwnd(), slots, combat::read_hud)?;
        self.0.check()?;
        self.1.check()?;
        Ok(combat::Frame {
            lines,
            concerto,
            ring,
            forte,
        })
    }
    fn read(&self, score: bool) -> Result<Vec<Line>, String> {
        self.0.read(self.1, score.then(super::score_region))
    }
    fn daily(&self) -> Result<(Vec<Line>, [bool; 5]), String> {
        self.0.check()?;
        self.1.check()?;
        let result = crate::vision::read_frame(
            self.1.hwnd(),
            Some(super::score_region()),
            super::daily::checks,
        )?;
        self.0.check()?;
        self.1.check()?;
        Ok(result)
    }
    fn wait(&self, ms: u64) -> Result<(), String> {
        self.0.wait(ms)
    }
    fn progress(&self, msg: &str) {
        self.0.progress(msg);
    }
    fn hold_ability(
        &self,
        key: u16,
        duration: Duration,
        observe: impl FnMut(&[Line]) -> Result<(), String>,
    ) -> Result<(), String> {
        self.monitor_hold(Held::Ability(key), duration, observe)
    }
    fn key(&self, key: u16) -> Result<(), String> {
        self.send_key(key)
    }
    fn click(&self, point: Point) -> Result<(), String> {
        self.mouse(point, true)
    }
    fn hold_left(
        &self,
        point: Point,
        duration: Duration,
        observe: impl FnMut(&[Line]) -> Result<(), String>,
    ) -> Result<(), String> {
        self.monitor_hold(Held::Mouse(point), duration, observe)
    }
    fn move_to(&self, point: Point) -> Result<(), String> {
        self.mouse(point, false)
    }
    fn scroll(&self, point: Point, detents: i16) -> Result<(), String> {
        self.wheel(point, detents)
    }
}

enum Held {
    Mouse(Point),
    Ability(u16),
}

impl Session<'_> {
    fn monitor_hold(
        &self,
        action: Held,
        duration: Duration,
        mut observe: impl FnMut(&[Line]) -> Result<(), String>,
    ) -> Result<(), String> {
        type Readout<'a> = thread::ScopedJoinHandle<'a, Result<Vec<Line>, String>>;
        fn collect(reader: Readout<'_>) -> Result<Vec<Line>, String> {
            reader
                .join()
                .map_err(|_| "长按期间窗口识别线程异常退出。".to_owned())?
        }
        thread::scope(|scope| {
            let mut reader: Option<Readout<'_>> = None;
            let mut inspect = || {
                if let Some(finished) = reader.take_if(|reader| reader.is_finished()) {
                    observe(&collect(finished)?)?;
                }
                if reader.is_none() {
                    // OCR 可能超过按住时长，不在负责抬键的线程上等待 OCR。
                    reader = Some(
                        thread::Builder::new()
                            .name("combat-hold-ocr".into())
                            .spawn_scoped(scope, || self.read(false))
                            .map_err(|error| format!("无法启动长按画面识别线程（{error}）。"))?,
                    );
                }
                Ok(())
            };
            let held = match action {
                Held::Mouse(point) => self.hold_mouse(point, duration, &mut inspect),
                Held::Ability(key) => {
                    self.hold_ability_until(key, Instant::now() + duration, &mut inspect)
                }
            };
            let final_read = reader.map(collect);
            held?;
            if let Some(lines) = final_read {
                observe(&lines?)?;
            }
            self.0.check()
        })
    }
}
