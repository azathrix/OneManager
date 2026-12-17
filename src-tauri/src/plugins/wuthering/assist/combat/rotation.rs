use super::{attack_input, compact, Control, Element, Input, Line, Settings, Sight};
use std::time::Duration;

const CAST_TIMEOUT: Duration = Duration::from_millis(3500);
const ENCORE_BURST: Duration = Duration::from_millis(9500);

#[derive(Clone, Copy)]
pub(super) enum Move {
    Attack,
    Echo,
    Liberation,
    Resonance,
    Jump,
    Heavy,
}

use Move::{Attack, Echo, Heavy, Jump, Liberation, Resonance};

impl Move {
    pub(super) fn input(self, hold: Duration) -> Input {
        match self {
            Attack => attack_input(Duration::ZERO),
            Echo => Input::Key(b'Q'.into()),
            Liberation => Input::Key(b'R'.into()),
            Resonance => Input::Key(b'E'.into()),
            Jump => Input::Key(0x20),
            Heavy => attack_input(hold),
        }
    }

    pub(super) fn cooling_down(self, lines: &[Line]) -> bool {
        self.cooldown_ms(lines).is_some()
    }

    pub(super) fn cooldown_ms(self, lines: &[Line]) -> Option<u64> {
        // The decimal readout is centered inside its 16:9 HUD cooldown cell.
        let cell = match self {
            Resonance => 0.82..0.86,
            Echo => 0.86..0.91,
            Liberation => 0.91..0.97,
            Attack | Jump | Heavy => return None,
        };
        lines.iter().find_map(|line| {
            if !(0.86..0.93).contains(&line.y) || !cell.contains(&line.x) {
                return None;
            }
            let text = compact(line).replace('．', ".");
            let number = text.trim_end_matches(['s', '秒']);
            let n = number.parse::<f32>().ok()?;
            (number.contains('.') && n > 0.0 && n <= 180.0).then_some((n * 1000.0) as u64)
        })
    }

    fn skill_name(self) -> Option<&'static str> {
        match self {
            Echo => Some("声骸技能（Q）"),
            Liberation => Some("共鸣解放（R）"),
            Resonance => Some("共鸣技能（E）"),
            Attack | Jump | Heavy => None,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) enum Character {
    #[default]
    Generic,
    Auto,
    Profile(super::profiles::Profile),
    Verina,
    Shorekeeper,
    Baizhi,
    Encore,
    Sanhua,
}

impl Character {
    pub(super) fn from_name(name: &str) -> Result<Self, String> {
        match name.trim() {
            "通用" => Ok(Self::Generic),
            "自动识别" => Ok(Self::Auto),
            "维里奈" => Ok(Self::Verina),
            "守岸人" => Ok(Self::Shorekeeper),
            "白芷" => Ok(Self::Baizhi),
            "安可" => Ok(Self::Encore),
            "散华" => Ok(Self::Sanhua),
            name => super::profiles::Profile::find(name)
                .map(Self::Profile)
                .ok_or_else(|| format!("队伍角色「{name}」未适配，请从角色列表选择")),
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Generic => "通用",
            Self::Auto => "自动识别",
            Self::Profile(profile) => profile.name,
            Self::Verina => "维里奈",
            Self::Shorekeeper => "守岸人",
            Self::Baizhi => "白芷",
            Self::Encore => "安可",
            Self::Sanhua => "散华",
        }
    }

    pub(super) fn uses_periodic_heavy(self) -> bool {
        !matches!(self, Self::Encore | Self::Sanhua)
    }

    fn element(self) -> Option<Element> {
        match self {
            Self::Verina | Self::Shorekeeper => Some(Element::Spectro),
            Self::Baizhi | Self::Sanhua => Some(Element::Glacio),
            Self::Encore => Some(Element::Fusion),
            Self::Generic | Self::Auto | Self::Profile(_) => None,
        }
    }

    fn sequence(self, healing: bool) -> &'static [Move] {
        use Character::*;
        match (self, healing) {
            (Verina, true) => &[Liberation, Resonance, Jump, Attack, Attack],
            (Shorekeeper | Baizhi, true) => &[Liberation, Resonance],
            (_, true) => &[Resonance, Liberation],
            (Profile(_) | Auto, false) => unreachable!("角色策略由独立状态机处理"),
            (Generic, false) => &[Attack, Resonance, Attack, Echo, Attack, Liberation],
            (Verina, false) => &[
                Attack, Attack, Attack, Liberation, Resonance, Echo, Jump, Attack, Attack,
            ],
            (Shorekeeper, false) => &[Echo, Liberation, Resonance, Attack],
            (Baizhi, false) => &[Liberation, Resonance, Echo, Attack],
            (Encore, false) => &[Liberation, Resonance, Echo, Attack, Attack],
            (Sanhua, false) => &[Liberation, Heavy, Resonance, Heavy, Echo, Attack],
        }
    }
}

struct Cast {
    action: Move,
    sent_at: Duration,
}

pub(super) enum VisitAction {
    Send(Move),
    Wait,
    Complete(&'static str),
}

#[derive(Default)]
pub(super) struct Visit {
    slot: u8,
    character: Character,
    started_at: Duration,
    step: usize,
    cast: Option<Cast>,
    encore_burst_at: Option<Duration>,
    encore_burst_skill: bool,
    sanhua_ice: bool,
    sanhua_heavy: bool,
    pub(super) heal_attempted: bool,
}

impl Visit {
    pub(super) fn new(slot: u8, character: Character, elapsed: Duration) -> Self {
        Self {
            slot,
            character,
            started_at: elapsed,
            ..Self::default()
        }
    }

    pub(super) fn next(
        &mut self,
        io: &impl Control,
        settings: &Settings,
        sight: &Sight<'_>,
        elapsed: Duration,
        healing: bool,
    ) -> VisitAction {
        if !self.observe_cast(io, sight, elapsed) {
            return VisitAction::Wait;
        }
        if let Some(start) = self.encore_burst_at {
            if elapsed.saturating_sub(start) >= ENCORE_BURST {
                return VisitAction::Complete("安可爆发窗口结束");
            }
            if !self.encore_burst_skill && settings.skill && !sight.cooling_down(Resonance) {
                self.encore_burst_skill = true;
                self.progress(io, "爆发窗口内尝试共鸣技能（E）");
                return VisitAction::Send(Resonance);
            }
            return VisitAction::Send(Attack);
        }

        let concerto_full = sight.concerto.is_some() && sight.concerto == self.character.element();
        if !healing {
            if matches!(self.character, Character::Verina)
                && elapsed.saturating_sub(self.started_at) >= Duration::from_millis(6500)
            {
                return VisitAction::Complete("辅助角色在场时限已到");
            }
            let ready_to_leave = match self.character {
                Character::Verina | Character::Baizhi => true,
                Character::Shorekeeper => self.step >= 3,
                _ => false,
            };
            if settings.rotate && ready_to_leave && concerto_full {
                return VisitAction::Complete("已确认协奏满");
            }
        }

        let sequence = self.character.sequence(healing);
        while let Some(&action) = sequence.get(self.step) {
            self.step += 1;
            if !settings.allows(action)
                || (matches!(action, Heavy) && (!self.sanhua_ice || self.sanhua_heavy))
                || (matches!((self.character, action), (Character::Sanhua, Echo)) && !concerto_full)
                || (healing && matches!(action, Jump | Attack) && !self.heal_attempted)
            {
                continue;
            }
            if sight.cooling_down(action) {
                if let Some(skill) = action.skill_name() {
                    self.progress(io, &format!("{skill}冷却中，跳过"));
                }
                continue;
            }
            if let Some(skill) = action.skill_name() {
                self.progress(io, &format!("尝试{skill}"));
            }
            if healing && matches!(action, Liberation | Resonance) {
                self.heal_attempted = true;
            }
            if matches!(action, Heavy) {
                self.sanhua_heavy = true;
                self.progress(io, "造冰技能已进入冷却，尝试长按破冰");
            }
            if !healing
                && (matches!((self.character, action), (Character::Encore, Liberation))
                    || (!settings.heavy_attack.is_zero()
                        && !self.sanhua_heavy
                        && matches!(
                            (self.character, action),
                            (Character::Sanhua, Liberation | Resonance)
                        )))
            {
                self.cast = Some(Cast {
                    action,
                    sent_at: elapsed,
                });
            }
            return VisitAction::Send(action);
        }

        if !healing && concerto_full {
            VisitAction::Complete("已确认协奏满，角色动作结束")
        } else {
            VisitAction::Complete("角色动作结束")
        }
    }

    fn observe_cast(&mut self, io: &impl Control, sight: &Sight<'_>, elapsed: Duration) -> bool {
        let Some(cast) = &self.cast else {
            return true;
        };
        let skill = cast.action.skill_name().unwrap_or("技能");
        if cast.action.cooling_down(sight.previous) && cast.action.cooling_down(sight.current) {
            match self.character {
                Character::Encore => {
                    self.encore_burst_at = Some(cast.sent_at);
                    self.progress(io, "两帧确认共鸣解放进入冷却，进入爆发窗口");
                }
                Character::Sanhua => {
                    self.sanhua_ice = true;
                    self.progress(io, &format!("两帧确认{skill}进入冷却"));
                }
                _ => {}
            }
        } else if elapsed.saturating_sub(cast.sent_at) < CAST_TIMEOUT {
            return false;
        } else {
            self.progress(io, &format!("未确认{skill}进入冷却，继续后续动作"));
        }
        self.cast = None;
        true
    }

    fn progress(&self, io: &impl Control, detail: &str) {
        io.progress(&format!(
            "{} 号位 {}：{detail}",
            self.slot,
            self.character.name()
        ));
    }
}
