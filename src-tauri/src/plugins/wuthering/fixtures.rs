use super::{Control, Line, Point};
use std::cell::RefCell;

#[derive(Default)]
pub(super) struct Screens {
    pub frames: RefCell<std::collections::VecDeque<(Vec<Line>, [bool; 5])>>,
    pub actions: RefCell<Vec<String>>,
}
impl Screens {
    pub fn twice(&self, lines: Vec<Line>, checked: bool) {
        for _ in 0..2 {
            self.frames
                .borrow_mut()
                .push_back((lines.clone(), [checked; 5]));
        }
    }
}
impl Control for Screens {
    fn daily(&self) -> Result<(Vec<Line>, [bool; 5]), String> {
        self.frames
            .borrow_mut()
            .pop_front()
            .ok_or("画面不足".into())
    }
    fn read(&self, _: bool) -> Result<Vec<Line>, String> {
        self.daily().map(|(lines, _)| lines)
    }
    fn wait(&self, _: u64) -> Result<(), String> {
        Ok(())
    }
    fn walk_forward(&self, _: std::time::Instant) -> Result<(), String> {
        self.actions.borrow_mut().push("walk".into());
        Ok(())
    }
    fn key(&self, key: u16) -> Result<(), String> {
        self.actions.borrow_mut().push(format!("key {key}"));
        Ok(())
    }
    fn click(&self, p: Point) -> Result<(), String> {
        self.actions
            .borrow_mut()
            .push(format!("click {} {}", p.0, p.1));
        Ok(())
    }
    fn move_to(&self, _: Point) -> Result<(), String> {
        panic!("unexpected cursor movement")
    }
    fn progress(&self, _: &str) {}
}
