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
            Action::HoldSkill | Action::HoldUltimate => {
                let skill = self.action == Action::HoldSkill;
                let action = if skill {
                    Move::Resonance
                } else {
                    Move::Liberation
                };
                return (!sight.cooling_down(action)).then(|| {
                    Input::HoldAbility(if skill { 69 } else { 82 }, Duration::from_millis(self.ms))
                });
            }
            Action::HeavySkill | Action::HeavyUltimate => {
                let (key, action) = if self.action == Action::HeavySkill {
                    (69, Move::Resonance)
                } else {
                    (82, Move::Liberation)
                };
                return Some(if sight.cooling_down(action) {
                    Input::RotationHeavy((0.5, 0.5), Duration::from_millis(self.ms))
                } else {
                    Input::HeavySkill(key, Duration::from_millis(self.ms))
                });
            }
            Action::Wait
            | Action::WaitForte
            | Action::WaitConcerto
            | Action::WaitSkill
            | Action::WaitEcho
            | Action::WaitUltimate => return None,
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
    WaitForte,
    WaitConcerto,
    WaitSkill,
    HoldSkill,
    HoldUltimate,
    HeavySkill,
    HeavyUltimate,
    WaitEcho,
    WaitUltimate,
}

#[test]
fn conditions_hold_the_cursor_and_release_at_timeout_or_on_evidence() {
    let mut axis = Cursor::default();
    let mut sight = Sight {
        previous: &[],
        current: &[],
        concerto: None,
        ring: None,
        forte: false,
    };
    let step = RotationStep {
        slot: 1,
        action: Action::WaitForte,
        ms: 1000,
    };
    for ms in [0, 800] {
        axis.run_step(step, 3, &sight, Duration::from_millis(ms));
        assert_eq!(axis.step, 0);
    }
    axis.run_step(step, 3, &sight, Duration::from_millis(1000));
    assert_eq!(axis.step, 1);
    let combo = RotationStep {
        action: Action::HeavyUltimate,
        ..step
    };
    assert!(matches!(
        combo.input(&sight),
        Some(Input::HeavySkill(82, _))
    ));
    let cooldown = [super::Line {
        text: "12.0".into(),
        x: 0.94,
        y: 0.90,
        width: 0.03,
        height: 0.03,
    }];
    sight.current = &cooldown;
    let wait = RotationStep {
        action: Action::WaitUltimate,
        ..step
    };
    assert!(matches!(
        combo.input(&sight),
        Some(Input::RotationHeavy(..))
    ));
    let mut second = Cursor::default();
    second.run_step(wait, 3, &sight, Duration::from_millis(1001));
    assert_eq!(second.step, 0);
    sight.current = &[];
    second.run_step(wait, 3, &sight, Duration::from_millis(1010));
    assert_eq!(second.step, 1);
    sight.forte = true;
    axis.run_step(step, 3, &sight, Duration::from_millis(1010));
    assert_eq!(axis.step, 2);
    assert!(matches!(
        RotationStep {
            action: Action::HeavySkill,
            ..step
        }
        .input(&sight),
        Some(Input::HeavySkill(69, _))
    ));
    assert!(matches!(
        RotationStep {
            action: Action::HoldUltimate,
            ..step
        }
        .input(&sight),
        Some(Input::HoldAbility(82, _))
    ));
}

#[derive(Default)]
pub(super) struct Cursor {
    step: usize,
    ready_at: Duration,
    waiting_since: Option<Duration>,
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
        let condition = match step.action {
            Action::WaitForte => Some(sight.forte),
            Action::WaitConcerto => Some(sight.concerto.is_some()),
            Action::WaitSkill => Some(!sight.cooling_down(Move::Resonance)),
            Action::WaitEcho => Some(!sight.cooling_down(Move::Echo)),
            Action::WaitUltimate => Some(!sight.cooling_down(Move::Liberation)),
            _ => None,
        };
        if let Some(ready) = condition {
            let since = *self.waiting_since.get_or_insert(elapsed);
            if !ready && elapsed.saturating_sub(since) < Duration::from_millis(step.ms) {
                return None;
            }
            self.waiting_since = None;
            self.step = (self.step + 1) % len;
            self.ready_at = elapsed;
            return None;
        }
        self.step = (self.step + 1) % len;
        self.ready_at = elapsed + Duration::from_millis(step.ms);
        step.input(sight)
    }
}
