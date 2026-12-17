//! The role programs decide a single action from observed state. They never send input.
use super::{compact, stable_health, Input, Move, Settings, Sight};
use serde::Deserialize;
use std::{sync::LazyLock, time::Duration};

mod healer;
mod main_dps;
mod sub_dps;
#[cfg(test)]
mod tests;

#[derive(Deserialize, Debug)]
struct Entry {
    id: &'static str,
    name: &'static str,
    element: &'static str,
    role: &'static str,
}

static CATALOG: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("roster.json")).expect("validated combat roster")
});

#[derive(Clone, Copy, Debug)]
pub(super) struct Profile {
    entry: &'static Entry,
    pub(super) name: &'static str,
    element: &'static str,
    c6: bool,
    dps: bool,
}

impl Profile {
    fn role(self) -> &'static str {
        if self.dps || self.c6 {
            "main"
        } else {
            self.entry.role
        }
    }

    fn buff_seconds(self) -> u64 {
        match self.entry.id {
            "Chisa" if !self.dps => 20,
            "Suoming" => 8,
            "Lily" => 30,
            _ if self.role() == "support" => 28,
            _ => 14,
        }
    }

    pub(super) fn same_character(self, other: Self) -> bool {
        self.entry.id == other.entry.id
            && (self.element.is_empty()
                || other.element.is_empty()
                || self.element == other.element)
    }

    pub(super) fn find(name: &str) -> Option<Self> {
        let (base, special) = match name {
            "尤诺·6链" => ("尤诺", "c6"),
            "洛可可·6链" => ("洛可可", "c6"),
            "千咲·主输出" => ("千咲", "dps"),
            "锁冥·主输出" => ("锁冥", "dps"),
            "漂泊者·衍射" => ("漂泊者", "Spectro"),
            "漂泊者·湮灭" => ("漂泊者", "Havoc"),
            "漂泊者·气动" => ("漂泊者", "Aero"),
            "漂泊者·导电" => ("漂泊者", "Electro"),
            _ => (name, ""),
        };
        let entry = CATALOG.iter().find(|entry| entry.name == base)?;
        let variant = match (entry.id, special) {
            ("Iuno", "c6") => "尤诺·6链",
            ("Roccia", "c6") => "洛可可·6链",
            ("Chisa", "dps") => "千咲·主输出",
            ("Suoming", "dps") => "锁冥·主输出",
            ("Rover", "Spectro") => "漂泊者·衍射",
            ("Rover", "Havoc") => "漂泊者·湮灭",
            ("Rover", "Aero") => "漂泊者·气动",
            ("Rover", "Electro") => "漂泊者·导电",
            _ => entry.name,
        };
        Some(Self {
            entry,
            name: variant,
            c6: special == "c6",
            dps: special == "dps",
            element: if entry.id == "Rover" {
                special
            } else {
                entry.element
            },
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Attack,
    Skill,
    Echo,
    Ult,
    Jump,
    Dodge,
    Heavy(u64),
    HoldSkill(u64),
    HoldUlt(u64),
    Wait(u64),
    Swap,
    SwapIntro,
}

#[derive(Default, Debug)]
struct Memory {
    phase: usize,
    count: usize,
    mark: u64,
    flags: u32,
    timers: [u64; 4],
    stacks: [u8; 4],
}

#[derive(Default, Debug)]
struct Facts {
    now: u64,
    elapsed: u64,
    skill: bool,
    echo: bool,
    ult: bool,
    ult_cooldown_ms: Option<u64>,
    heavy: bool,
    intro: bool,
    concerto: bool,
    concerto_percent: Option<u8>,
    forte: bool,
    forte_mouse: bool,
    airborne: bool,
    healing: bool,
    c6: bool,
    dps: bool,
    hp: u8,
    element: &'static str,
    previous: &'static str,
    team: [&'static str; 3],
    cast: Option<Action>,
    labels: Vec<String>,
}

impl Facts {
    fn has(&self, label: &str) -> bool {
        self.labels.iter().any(|s| s.contains(label))
    }
    fn has_teammate(&self, id: &str) -> bool {
        self.team.contains(&id)
    }
}

fn decide(entry: &Entry, memory: &mut Memory, facts: &Facts) -> Option<Action> {
    match entry.role {
        "main" => main_dps::decide(entry.id, memory, facts),
        "sub" => sub_dps::decide(entry.id, memory, facts),
        "support" => healer::decide(entry.id, memory, facts),
        _ => None,
    }
}

#[derive(Default)]
pub(super) struct Engine {
    slots: [Memory; 3],
    slot: usize,
    previous: &'static str,
    intro: bool,
    outgoing: bool,
    buff_until: [Duration; 3],
    last_entry: [Option<Duration>; 3],
    support_chain: bool,
    shore_until: Duration,
    shore_uses: u8,
    air_dodged: bool,
    freeze_start: Option<Duration>,
    casts: [u16; 3],
    entered: u64,
    ready: u64,
    pending: [Option<u64>; 3],
    confirmed: Option<Action>,
}

pub(super) enum Decision {
    Send(Input),
    Wait,
    Leave,
}

impl Engine {
    // Only count a HUD interruption bracketed by an issued R and a confirmed cooldown.
    pub(super) fn animation(&mut self, visible: bool, elapsed: Duration, sight: &Sight<'_>) {
        if self.pending[2].is_none() {
            self.freeze_start = None;
            return;
        }
        if !visible {
            self.freeze_start.get_or_insert(elapsed);
            return;
        }
        let Some(start) = self.freeze_start.take() else {
            return;
        };
        let gap = elapsed.saturating_sub(start);
        if gap > Duration::from_secs(6)
            || !Move::Liberation.cooling_down(sight.previous)
            || !Move::Liberation.cooling_down(sight.current)
        {
            return;
        }
        let pause = gap.saturating_sub(Duration::from_millis(100));
        for until in self.buff_until.iter_mut().chain([&mut self.shore_until]) {
            if *until > start {
                *until += pause;
            }
        }
    }

    fn shore_dodge(&mut self, id: &str, airborne: bool, now: Duration) -> bool {
        if !airborne {
            self.air_dodged = false;
            return false;
        }
        if self.air_dodged
            || self.shore_uses == 0
            || now >= self.shore_until
            || !matches!(
                id,
                "Augusta"
                    | "Xigelika"
                    | "Carlotta"
                    | "Qiuyuan"
                    | "Phrolova"
                    | "Phoebe"
                    | "Galbrena"
            )
        {
            return false;
        }
        self.air_dodged = true;
        self.shore_uses -= 1;
        true
    }

    pub(super) fn visit_report(&self, settings: &Settings) -> Option<String> {
        let index = self.slot.checked_sub(1)?;
        let name = settings.profiles[index]?.name;
        let [skill, echo, ult] = self.casts;
        let unresolved = self.pending.iter().flatten().count();
        Some(format!("{} 号位 {name} · 观察到技能冷却 {skill} 次、声骸 {echo} 次、解放 {ult} 次，离场时待确认 {unresolved} 项",self.slot))
    }

    pub(super) fn can_enter(
        &self,
        settings: &Settings,
        slot: u8,
        elapsed: Duration,
        intro: bool,
    ) -> bool {
        let i = usize::from(slot - 1);
        if settings.profiles[i].is_some_and(|p| p.entry.id == "Lily") {
            let at = self.slots[i].timers[0];
            let age = (elapsed.as_millis() as u64).saturating_sub(at);
            if at != 0 && age < if intro { 25000 } else { 50000 } {
                return false;
            }
        }
        true
    }

    pub(super) fn next_slot(&self, settings: &Settings, slot: u8, elapsed: Duration) -> u8 {
        let next = slot % 3 + 1;
        let other = next % 3 + 1;
        if !self.can_enter(settings, next, elapsed, self.outgoing) {
            return other;
        }
        if !self.can_enter(settings, other, elapsed, self.outgoing) {
            return next;
        }
        let role = |slot: u8| settings.profiles[usize::from(slot - 1)].map(Profile::role);
        // 双输出未满协奏时保留用户指定的接力顺序。
        if !self.outgoing && role(slot) == Some("main") && role(next) == Some("main") {
            return next;
        }
        if settings.profiles.iter().all(Option::is_some) {
            let rank = |candidate: u8| {
                let index = usize::from(candidate - 1);
                let remaining = self.buff_until[index].saturating_sub(elapsed);
                let priority = match role(candidate) {
                    Some("support") if self.outgoing && remaining.is_zero() => 0,
                    Some("sub") if self.outgoing && remaining.is_zero() => 1,
                    Some("main") if self.outgoing || self.support_chain => 2,
                    Some("main") => 4,
                    Some("support")
                        if !self.outgoing
                            && role(slot) == Some("support")
                            && [next, other].into_iter().any(|s| role(s) == Some("main")) =>
                    {
                        5
                    }
                    _ if remaining.is_zero() || role(slot) == Some("main") => 3,
                    _ => 5,
                };
                (
                    priority,
                    if priority == 3 || priority == 5 {
                        remaining
                    } else {
                        Duration::ZERO
                    },
                    self.last_entry[index],
                )
            };
            return if rank(other) < rank(next) {
                other
            } else {
                next
            };
        }
        if !self.outgoing
            && role(slot) == Some("support")
            && role(next) == Some("support")
            && role(other) == Some("main")
        {
            other
        } else {
            next
        }
    }

    pub(super) fn enter(&mut self, slot: u8, roster: &[Option<Profile>; 3], now: Duration) {
        let next = usize::from(slot - 1);
        self.previous = if self.slot > 0 && self.slot != next + 1 {
            roster[self.slot - 1].map_or("", |p| p.entry.id)
        } else {
            ""
        };
        let switched = self.slot > 0 && self.slot != next + 1;
        if switched {
            let old = self.slot - 1;
            self.support_chain = !self.outgoing
                && [old, next]
                    .iter()
                    .all(|&i| roster[i].is_some_and(|p| p.role() != "main"));
            if self.outgoing {
                if let Some(profile) = roster[old] {
                    self.buff_until[old] = now + Duration::from_secs(profile.buff_seconds());
                    if profile.entry.id == "ShoreKeeper" {
                        self.shore_uses = 5;
                        self.shore_until = now + Duration::from_secs(30);
                    }
                }
            }
        }
        self.last_entry[next] = Some(now);
        self.intro = self.outgoing && switched;
        self.outgoing = false;
        self.slot = next + 1;
        self.entered = now.as_millis() as u64;
        self.ready = self.entered;
        self.freeze_start = None;
        self.air_dodged = false;
        self.casts = [0; 3];
        self.pending = [None; 3];
        self.confirmed = None;
        let old = &mut self.slots[next];
        *old = Memory {
            timers: old.timers,
            stacks: old.stacks,
            ..Default::default()
        };
    }

    pub(super) fn step(
        &mut self,
        settings: &Settings,
        sight: &Sight<'_>,
        elapsed: Duration,
        healing: bool,
    ) -> Result<Decision, String> {
        use Action::*;
        let index = self.slot - 1;
        let profile = settings.profiles[index].ok_or("当前栏位缺少角色策略")?;
        let now = elapsed.as_millis() as u64;
        let mut available = [false; 3];
        // Brant E and Lucilla R have short retry windows. All other casts
        // retain the longer confirmation window for slow cooldown labels.
        let retry = match profile.entry.id {
            "Brant" => Some(Skill),
            "Lucilla" => Some(Ult),
            _ => None,
        };
        for (i, (action, key)) in [
            (Skill, Move::Resonance),
            (Echo, Move::Echo),
            (Ult, Move::Liberation),
        ]
        .into_iter()
        .enumerate()
        {
            if let Some(at) = self.pending[i] {
                if key.cooling_down(sight.previous) && key.cooling_down(sight.current) {
                    self.casts[i] = self.casts[i].saturating_add(1);
                    self.confirmed = Some(action);
                    self.pending[i] = None;
                } else if now.saturating_sub(at) >= if Some(action) == retry { 550 } else { 1500 } {
                    self.pending[i] = None;
                }
            }
            available[i] =
                settings.allows(key) && self.pending[i].is_none() && !sight.cooling_down(key);
        }
        if self.pending.iter().any(Option::is_some) || now < self.ready {
            return Ok(Decision::Wait);
        }
        let mut team = settings.profiles.map(|p| p.map_or("", |p| p.entry.id));
        team[index] = "";
        let element = if profile.element.is_empty() {
            sight.ring.map_or("", |(e, _)| e.name())
        } else {
            profile.element
        };
        let previous_labels: Vec<_> = sight
            .previous
            .iter()
            .filter(|line| (0.58..0.98).contains(&line.y))
            .map(compact)
            .collect();
        let labels = sight
            .current
            .iter()
            .filter(|line| (0.58..0.98).contains(&line.y))
            .map(compact)
            .filter(|s| !s.is_empty() && previous_labels.contains(s))
            .collect();
        let mut facts = Facts {
            now,
            elapsed: now.saturating_sub(self.entered),
            intro: self.intro,
            previous: self.previous,
            team,
            skill: available[0],
            echo: available[1],
            ult: available[2],
            heavy: !settings.heavy_attack.is_zero(),
            c6: profile.c6,
            dps: profile.dps,
            healing,
            element,
            ult_cooldown_ms: Move::Liberation
                .cooldown_ms(sight.previous)
                .and_then(|_| Move::Liberation.cooldown_ms(sight.current)),
            hp: stable_health(sight.previous, sight.current)
                .map_or(0, |(_, hp, max)| super::percent(hp, max).min(100) as u8),
            concerto: sight.concerto.is_some_and(|e| e.name() == element),
            concerto_percent: sight
                .ring
                .filter(|(e, _)| e.name() == element)
                .map(|(_, v)| v),
            forte: sight.forte,
            labels,
            cast: self.confirmed.take(),
            ..Default::default()
        };
        facts.forte_mouse = facts.has("强化重击") || facts.has("重击就绪");
        facts.airborne = facts.has("空中攻击") || facts.has("下落攻击");
        self.outgoing = facts.concerto;
        // Bound a single visit even if a unique character signal never appears.
        if facts.elapsed >= 30000 || (healing && facts.elapsed >= 6500) {
            return Ok(Decision::Leave);
        }
        if !healing
            && facts.cast.is_none()
            && self.shore_dodge(profile.entry.id, facts.airborne, elapsed)
        {
            self.ready = now + 350;
            return Ok(Decision::Send(Input::Key(0xA0)));
        }
        let action = decide(profile.entry, &mut self.slots[index], &facts)
            .ok_or_else(|| format!("没有找到{}的战斗策略", profile.name))?;
        let input = match action {
            SwapIntro => {
                self.outgoing = true;
                return Ok(Decision::Leave);
            }
            Swap => return Ok(Decision::Leave),
            Wait(ms) => {
                self.ready = now + ms.min(5000);
                return Ok(Decision::Wait);
            }
            Skill | HoldSkill(_) if facts.skill => {
                self.pending[0] = Some(
                    now + if let HoldSkill(t) = action {
                        t.clamp(80, 5000)
                    } else {
                        0
                    },
                );
                if let HoldSkill(ms) = action {
                    Input::HoldAbility(69, Duration::from_millis(ms.clamp(80, 5000)))
                } else {
                    Move::Resonance.input(Duration::ZERO)
                }
            }
            Echo if facts.echo => {
                self.pending[1] = Some(now);
                Move::Echo.input(Duration::ZERO)
            }
            HoldUlt(ms) if facts.ult => {
                let t = ms.clamp(80, 8000);
                self.pending[2] = Some(now + t);
                Input::HoldAbility(82, Duration::from_millis(t))
            }
            Ult if facts.ult && facts.heavy && profile.entry.id == "Sanhua" => {
                let duration = settings.heavy_attack.min(Duration::from_millis(950));
                self.pending[2] = Some(now + duration.as_millis() as u64);
                // The ice-breaking hold runs during liberation, not after confirmation.
                self.slots[index].flags |= 8;
                Input::HeavySkill(82, duration)
            }
            Ult if facts.ult => {
                self.pending[2] = Some(now);
                Move::Liberation.input(Duration::ZERO)
            }
            Heavy(ms) if facts.heavy => {
                Move::Heavy.input(Duration::from_millis(ms).min(settings.heavy_attack))
            }
            Jump => Move::Jump.input(Duration::ZERO),
            Dodge => Input::Key(0xA0),
            _ => Move::Attack.input(Duration::ZERO),
        };
        Ok(Decision::Send(input))
    }
}
