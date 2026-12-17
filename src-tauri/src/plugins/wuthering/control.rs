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
    fn heavy_skill(
        &self,
        _key: u16,
        _duration: Duration,
        _observe: impl FnMut(&[Line]) -> Result<(), String>,
    ) -> Result<(), String> {
        Err("当前控制器不支持组合重击。".into())
    }
    fn lock_target(&self) -> Result<(), String> {
        Err("当前控制器不支持锁敌。".into())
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

const DEFAULT_KEYS: &[u8; 4] = b"EQRF";

#[derive(Debug, Clone, Copy)]
pub(super) struct Keys([u8; 4]);

impl Keys {
    pub(super) fn parse(keys: Option<&str>) -> Result<Self, String> {
        let keys = keys.unwrap_or("EQRF").as_bytes();
        if keys.len() != 4
            || keys.iter().enumerate().any(|(i, k)| {
                !k.is_ascii_uppercase() || b"WASD".contains(k) || keys[..i].contains(k)
            })
        {
            return Err("技能、声骸、解放和交互键须为互不重复的字母，不能使用移动键。".into());
        }
        Ok(Self([keys[0], keys[1], keys[2], keys[3]]))
    }
    fn prompts(self, mut lines: Vec<Line>) -> Vec<Line> {
        let bound = char::from(self.0[3]);
        if bound != 'F' {
            for line in &mut lines {
                if !(0.49..0.79).contains(&(line.x - line.width / 2.0))
                    || !(0.3..0.74).contains(&line.y)
                    || line.height >= 0.075
                {
                    continue;
                }
                let text = line.text.trim();
                if let Some(suffix) = text.strip_prefix(bound).filter(|rest| {
                    rest.is_empty()
                        || rest.starts_with(char::is_whitespace)
                        || rest.starts_with(|c: char| ('\u{3400}'..='\u{9fff}').contains(&c))
                }) {
                    line.text = format!("F{suffix}");
                } else if super::assist::is_f_key(line) {
                    line.text = format!("未绑定{text}");
                }
            }
        }
        lines
    }
    fn resolve(self, key: u16) -> u16 {
        DEFAULT_KEYS
            .iter()
            .position(|&k| u16::from(k) == key)
            .map_or(key, |i| self.0[i].into())
    }
}

pub(super) struct Bound<'a> {
    pub session: Session<'a>,
    pub keys: Keys,
}
impl<'a> std::ops::Deref for Bound<'a> {
    type Target = Session<'a>;
    fn deref(&self) -> &Session<'a> {
        &self.session
    }
}

impl Control for Bound<'_> {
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
        let (lines, ((concerto, ring, forte), portraits, unlocked)) =
            crate::vision::read_frame(self.1.hwnd(), slots, |image| {
                (
                    combat::read_hud(image),
                    combat::recognize(image),
                    combat::unlocked(image),
                )
            })?;
        self.0.check()?;
        self.1.check()?;
        Ok(combat::Frame {
            unlocked,
            portraits,
            lines: self.keys.prompts(lines),
            concerto,
            ring,
            forte,
        })
    }
    fn read(&self, score: bool) -> Result<Vec<Line>, String> {
        self.0
            .read(self.1, score.then(super::score_region))
            .map(|lines| self.keys.prompts(lines))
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
        self.send_key(self.keys.resolve(key))
    }
    fn heavy_skill(
        &self,
        key: u16,
        duration: Duration,
        observe: impl FnMut(&[Line]) -> Result<(), String>,
    ) -> Result<(), String> {
        if !matches!(key, 69 | 82) {
            return Err("组合重击按键不合法".into());
        }
        self.monitor_hold(Held::HeavySkill(key), duration, observe)
    }
    fn click(&self, point: Point) -> Result<(), String> {
        self.mouse(point, true)
    }
    fn lock_target(&self) -> Result<(), String> {
        self.session.lock_target()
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

#[test]
fn hotkeys_preserve_unrelated_inputs_and_reject_conflicts() {
    let k = Keys::parse(Some("RQET")).unwrap();
    assert_eq!(k.resolve(69), 82);
    assert_eq!(k.resolve(82), 69);
    assert_eq!(k.resolve(70), 84);
    let prompts = k.prompts(vec![
        super::tests::line("T 拾取", 0.57, 0.44),
        super::tests::line("F 领取", 0.58, 0.5),
    ]);
    assert_eq!(super::assist::f_prompt(&prompts).unwrap().2, "拾取");
    assert_eq!(k.resolve(49), 49);
    assert!(Keys::parse(Some("EERF")).is_err());
    assert!(Keys::parse(Some("EQWF")).is_err());
}

enum Held {
    HeavySkill(u16),
    Mouse(Point),
    Ability(u16),
}

impl Bound<'_> {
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
            let mut tap = if let Held::HeavySkill(k) = action {
                Some(k)
            } else {
                None
            };
            let mut inspect = || {
                if let Some(finished) = reader.take_if(|reader| reader.is_finished()) {
                    observe(&collect(finished)?)?;
                }
                if let Some(key) = tap.take() {
                    // This callback only runs after button-down and before release.
                    self.key(key)?;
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
                Held::HeavySkill(_) => self.hold_mouse((0.5, 0.5), duration, &mut inspect),
                Held::Mouse(point) => self.hold_mouse(point, duration, &mut inspect),
                Held::Ability(key) => self.hold_ability_until(
                    key,
                    self.keys.resolve(key),
                    Instant::now() + duration,
                    &mut inspect,
                ),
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
