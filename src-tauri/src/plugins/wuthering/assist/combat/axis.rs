use super::{rotation::Move, Input, Sight};
use serde::Deserialize;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(in crate::plugins::wuthering) struct RotationStep {
    pub(super) slot: u8,
    action: Action,
    ms: u64,
}

impl RotationStep {
    pub(super) fn validate(steps: &[Self]) -> Result<(), String> {
        if steps.len() > 32 {
            return Err("战斗轴最多 32 步".into());
        }
        if let Some(index) = steps
            .iter()
            .position(|step| !(1..=3).contains(&step.slot) || !(80..=5000).contains(&step.ms))
        {
            return Err(format!(
                "战斗轴第 {} 步的栏位须为 1 至 3，时长须为 80 至 5000 毫秒",
                index + 1
            ));
        }
        Ok(())
    }

    fn input(self, sight: &Sight<'_>) -> Option<Input> {
        let action = match self.action {
            Action::Basic => Move::Attack,
            Action::Heavy => {
                return Some(Input::RotationHeavy(
                    (0.5, 0.5),
                    Duration::from_millis(self.ms),
                ));
            }
            Action::Skill => Move::Resonance,
            Action::Echo => Move::Echo,
            Action::Ultimate => Move::Liberation,
            Action::Jump => Move::Jump,
            Action::Dodge => return Some(Input::Key(0xA0)), // Left Shift
            Action::Wait => return None,
        };
        (!sight.cooling_down(action)).then(|| action.input(Duration::ZERO))
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Action {
    Basic,
    Heavy,
    Skill,
    Echo,
    Ultimate,
    Jump,
    Dodge,
    Wait,
}

#[derive(Default)]
pub(super) struct Cursor {
    step: usize,
    ready_at: Duration,
}

impl Cursor {
    pub(super) fn ready(&self, steps: &[RotationStep], elapsed: Duration) -> Option<RotationStep> {
        if elapsed < self.ready_at {
            return None;
        }
        steps.get(self.step).copied()
    }

    pub(super) fn run_step(
        &mut self,
        step: RotationStep,
        len: usize,
        sight: &Sight<'_>,
        elapsed: Duration,
    ) -> Option<Input> {
        self.step = (self.step + 1) % len;
        self.ready_at = elapsed + Duration::from_millis(step.ms);
        step.input(sight)
    }
}
