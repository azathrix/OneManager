use super::{Line, Point, Session};

pub(super) trait Control {
    fn preflight(&self) -> Result<(), String> {
        Ok(())
    }
    fn read(&self, score: bool) -> Result<Vec<Line>, String>;
    fn read_combat(&self) -> Result<Vec<Line>, String> {
        self.read(false)
    }
    fn wait(&self, ms: u64) -> Result<(), String>;
    fn key(&self, key: u16) -> Result<(), String>;
    fn click(&self, point: Point) -> Result<(), String>;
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
        self.0.check()?;
        self.1.check()?;
        let slots = [0.206, 0.328, 0.450].map(|y| crate::vision::TextRegion {
            left: 0.897,
            right: 0.924,
            top: y - 0.022,
            bottom: y + 0.022,
            foreground_rgb: |r, g, b| r.min(g).min(b) >= 210,
        });
        let (lines, ()) = crate::vision::read_frame(self.1.hwnd(), slots, |_| ())?;
        self.0.check()?;
        self.1.check()?;
        Ok(lines)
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
    fn key(&self, key: u16) -> Result<(), String> {
        self.send_key(key)
    }
    fn click(&self, point: Point) -> Result<(), String> {
        self.mouse(point, true)
    }
    fn move_to(&self, point: Point) -> Result<(), String> {
        self.mouse(point, false)
    }
    fn scroll(&self, point: Point, detents: i16) -> Result<(), String> {
        self.wheel(point, detents)
    }
}
