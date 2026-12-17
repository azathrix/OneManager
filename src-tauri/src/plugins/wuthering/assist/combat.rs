use super::{
    blocked, clear_center, compact, enemy_label, has, health_readings, play_hud, point, same,
    unique, validate_heavy_attack_ms, world, Control, Input, Line,
};
use std::time::Duration;

mod axis;
mod hud;
mod portraits;
pub(in crate::plugins::wuthering) use portraits::{recognize, unlocked};
mod profiles;
mod rotation;
pub(in crate::plugins::wuthering) use axis::RotationStep;
pub(in crate::plugins::wuthering) use hud::{read_hud, Element, Frame};
use rotation::{Character, Move, Visit, VisitAction};
use Move::{Attack, Echo, Liberation, Resonance};

const SWITCH_TIMEOUT: Duration = Duration::from_secs(6);
const HUD_TIMEOUT: Duration = Duration::from_secs(10);
const HEAL_INTERVAL: Duration = Duration::from_secs(15);

fn attack_input(hold: Duration) -> Input {
    if hold.is_zero() {
        Input::Click((0.5, 0.5))
    } else {
        Input::HoldLeft((0.5, 0.5), hold)
    }
}

pub(in crate::plugins::wuthering) struct Settings {
    skill: bool,
    liberation: bool,
    echo: bool,
    rotate: bool,
    auto_target: bool,
    profiles: [Option<profiles::Profile>; 3],
    roster: Option<[Character; 3]>,
    healer: Option<u8>,
    threshold: u8,
    heavy_attack: Duration,
    rotation: Vec<RotationStep>,
}

impl Settings {
    pub(in crate::plugins::wuthering) fn new(
        skill: bool,
        liberation: bool,
        echo: bool,
        rotate: bool,
        roster: &str,
        healer: u8,
        threshold: u8,
    ) -> Result<Self, String> {
        if healer > 3 || !(1..=99).contains(&threshold) {
            return Err("治疗位须为 0 至 3，触发血量须为 1% 至 99%".into());
        }
        if healer > 0 && !skill && !liberation {
            return Err("指定治疗位时须启用共鸣技能或共鸣解放".into());
        }
        let roster = if roster.contains(char::is_control) {
            return Err("队伍角色不能含控制字符".into());
        } else if roster.trim().is_empty() {
            None
        } else {
            let characters = roster.split([',', '，']).map(Character::from_name);
            Some(
                characters
                    .collect::<Result<Vec<_>, _>>()?
                    .try_into()
                    .map_err(|_| "队伍角色须按 1、2、3 号栏位填写三项，使用逗号分隔".to_owned())?,
            )
        };
        Ok(Self {
            skill,
            liberation,
            echo,
            rotate,
            auto_target: false,
            profiles: roster.map_or([None; 3], |items: [Character; 3]| {
                items.map(|item| match item {
                    Character::Profile(p) => Some(p),
                    _ => None,
                })
            }),
            roster,
            healer: (healer != 0).then_some(healer),
            threshold,
            heavy_attack: Duration::ZERO,
            rotation: Vec::new(),
        })
    }

    pub(in crate::plugins::wuthering) fn with_auto_target(mut self, value: bool) -> Self {
        self.auto_target = value;
        self
    }

    pub(in crate::plugins::wuthering) fn with_profiles(mut self, enabled: bool) -> Self {
        if enabled || self.profiles.iter().any(Option::is_some) {
            if let Some(roster) = self.roster {
                self.profiles = roster.map(|c| profiles::Profile::find(c.name()));
            }
        }
        self
    }

    pub(in crate::plugins::wuthering) fn with_rotation(
        mut self,
        rotation: &[RotationStep],
    ) -> Result<Self, String> {
        RotationStep::validate(rotation)?;
        self.rotation = rotation.to_vec();
        Ok(self)
    }

    pub(in crate::plugins::wuthering) fn with_heavy_attack(
        mut self,
        milliseconds: u64,
    ) -> Result<Self, String> {
        validate_heavy_attack_ms(milliseconds)?;
        self.heavy_attack = Duration::from_millis(milliseconds);
        Ok(self)
    }

    fn allows(&self, action: Move) -> bool {
        match action {
            Resonance => self.skill,
            Liberation => self.liberation,
            Echo => self.echo,
            Move::Heavy => !self.heavy_attack.is_zero(),
            Attack | Move::Jump => true,
        }
    }
}

pub(in crate::plugins::wuthering) fn known_character(name: &str) -> bool {
    profiles::Profile::find(name).is_some()
}

fn menu_or_tool(lines: &[Line]) -> bool {
    lines.iter().any(|line| {
        matches!(
            compact(line).as_str(),
            "队伍编组"
                | "编队设置"
                | "索拉指南"
                | "声骸强化"
                | "快捷轮盘"
                | "退出瞄准"
                | "放下控物"
                | "退出操控"
                | "共鸣者详情"
                | "系统设置"
        )
    })
}

fn enemy(lines: &[Line]) -> Option<&Line> {
    if menu_or_tool(lines) {
        return None;
    }
    if blocked(lines) || !play_hud(lines) || !clear_center(lines, &[]) || fault(lines).is_some() {
        return None;
    }
    unique(lines.iter().filter(|line| enemy_label(line)))
}

pub(super) fn enemy_confirmed(previous: &[Line], current: &[Line]) -> bool {
    match (enemy(previous), enemy(current)) {
        (Some(a), Some(b)) => compact(a) == compact(b) && same(point(a), point(b)),
        _ => false,
    }
}

fn fault(lines: &[Line]) -> Option<&'static str> {
    let center = |terms: &[&str]| {
        lines.iter().any(|line| {
            (0.27..0.73).contains(&line.x)
                && (0.22..0.77).contains(&line.y)
                && has(std::slice::from_ref(line), terms)
        })
    };
    if (world(lines) && unique(health_readings(lines)).is_some_and(|(hp, _)| hp == 0))
        || center(&[
            "角色已倒下",
            "角色阵亡",
            "全队阵亡",
            "复苏角色",
            "复活角色",
            "是否复苏",
            "复苏道具",
        ])
    {
        Some("识别到角色死亡或复苏界面，自动战斗已停止")
    } else if center(&["网络异常", "连接中断", "断开连接", "挑战失败", "任务失败"])
    {
        Some("识别到连接异常或挑战失败，自动战斗已停止")
    } else {
        None
    }
}

pub(in crate::plugins::wuthering) fn check_fault(
    previous: &[Line],
    current: &[Line],
) -> Result<(), String> {
    match fault(current).filter(|current| fault(previous) == Some(*current)) {
        Some(message) => Err(message.into()),
        None => Ok(()),
    }
}

pub(super) fn watch_hold(lines: &[Line]) -> Result<(), String> {
    if menu_or_tool(lines) || blocked(lines) {
        return Err("识别到菜单、交互或结算，已中断长按。".into());
    }
    fault(lines).map_or(Ok(()), |reason| Err(reason.into()))
}

pub(super) fn basic_input(
    previous: &[Line],
    current: &[Line],
    turn: usize,
    skill: bool,
    liberation: bool,
    echo: bool,
    heavy_attack: Duration,
) -> Input {
    let action = if liberation && turn % 12 == 7 {
        Liberation
    } else if skill && turn % 4 == 2 {
        Resonance
    } else if echo && turn % 8 == 4 {
        Echo
    } else {
        Attack
    };
    if action.cooling_down(previous) || action.cooling_down(current) {
        Attack.input(Duration::ZERO)
    } else if matches!(action, Attack) && turn % 6 == 3 {
        // 从第 4 拍起每 6 拍最多替换一个计划普攻，保留技能及冷却时的补位。
        attack_input(heavy_attack)
    } else {
        action.input(Duration::ZERO)
    }
}

struct Sight<'a> {
    previous: &'a [Line],
    current: &'a [Line],
    concerto: Option<Element>,
    ring: Option<(Element, u8)>,
    forte: bool,
}

impl Sight<'_> {
    fn cooling_down(&self, action: Move) -> bool {
        action.cooling_down(self.previous) || action.cooling_down(self.current)
    }
}

fn verify_visible_party(
    roster: [Character; 3],
    previous: &[Line],
    current: &[Line],
) -> Result<(), String> {
    for (i, y) in [0.206_f32, 0.328, 0.450].into_iter().enumerate() {
        let Some(configured) = profiles::Profile::find(roster[i].name()) else {
            continue;
        };
        let read = |lines: &[Line]| {
            unique(
                lines
                    .iter()
                    .filter(|l| {
                        (0.76..0.995).contains(&l.x) && (l.y - y).abs() < 0.033 && l.height < 0.055
                    })
                    .filter_map(|l| profiles::Profile::find(&compact(l))),
            )
        };
        if let (Some(a), Some(b)) = (read(previous), read(current)) {
            if a.same_character(b) && !configured.same_character(b) {
                return Err(format!(
                    "{} 号位识别为{}，与配置的{}不符，已停止战斗。",
                    i + 1,
                    b.name,
                    configured.name
                ));
            }
        }
    }
    Ok(())
}

fn active_slot(lines: &[Line]) -> Option<u8> {
    // OK-WW char_1/2/3_text boxes center near (0.909, 0.206/0.328/0.450) at 16:9.
    // The active slot omits its number. Require both other indicators, including their positions.
    let mut visible = [false; 3];
    for line in lines.iter().filter(|line| (0.895..0.926).contains(&line.x)) {
        let Some(index) = [0.206_f32, 0.328, 0.450]
            .iter()
            .position(|y| (line.y - y).abs() < 0.026)
        else {
            continue;
        };
        let text = compact(line);
        if let Ok(slot) = text.parse::<usize>() {
            if slot != index + 1 || text.len() != 1 || line.width > 0.025 || line.height > 0.055 {
                return None;
            }
            visible[index] = true;
        }
    }
    unique(
        visible
            .iter()
            .enumerate()
            .filter(|(_, is_visible)| !**is_visible),
    )
    .map(|(index, _)| index as u8 + 1)
}

fn stable_health(previous: &[Line], current: &[Line]) -> Option<(u32, u32, u32)> {
    let (before, max_before) = unique(health_readings(previous))?;
    let (now, max_now) = unique(health_readings(current))?;
    (max_before == max_now && before > 0 && now > 0).then_some((before, now, max_now))
}

fn percent(hp: u32, max: u32) -> u64 {
    u64::from(hp) * 100 / u64::from(max)
}

struct Switch {
    from: u8,
    to: u8,
    sent_at: Duration,
}

struct Healing {
    wounded_slot: u8,
    hp: u32,
    max_hp: u32,
}

#[derive(Default)]
struct Party {
    slot: Option<u8>,
    pending: Option<Switch>,
    missing_since: Option<Duration>,
    healing: Option<Healing>,
    last_heal: Option<Duration>,
}

impl Party {
    fn check_switch(&self) -> Result<(), String> {
        if self.pending.is_some() || self.healing.is_some() {
            return Err("战斗辅助已停止，尚未核实队伍切换或切回，请手动核对当前队伍栏位".into());
        }
        Ok(())
    }

    fn switch_to(&mut self, from: u8, to: u8, elapsed: Duration) -> Input {
        self.pending = Some(Switch {
            from,
            to,
            sent_at: elapsed,
        });
        Input::Key((b'0' + to).into())
    }

    fn check_timeout(&self, elapsed: Duration) -> Result<(), String> {
        if let Some(swap) = &self.pending {
            if elapsed.saturating_sub(swap.sent_at) >= SWITCH_TIMEOUT {
                return Err(format!(
                    "未能核实已切至 {} 号队伍栏位，自动战斗已停止",
                    swap.to
                ));
            }
        }
        Ok(())
    }

    fn confirm_slot(
        &mut self,
        io: &impl Control,
        previous: &[Line],
        current: &[Line],
        elapsed: Duration,
    ) -> Result<Option<(u8, bool)>, String> {
        let Some(slot) = active_slot(current).filter(|slot| active_slot(previous) == Some(*slot))
        else {
            let since = *self.missing_since.get_or_insert(elapsed);
            if elapsed.saturating_sub(since) >= HUD_TIMEOUT {
                return Err("未能识别队伍栏和当前角色，自动战斗已停止".into());
            }
            return Ok(None);
        };
        self.missing_since = None;
        if let Some(swap) = &self.pending {
            if slot == swap.from {
                return Ok(None);
            }
            if slot != swap.to {
                return Err("队伍栏位变化与切换请求不符，自动战斗已停止".into());
            }
            io.progress(&format!("已核实队伍栏位 {} → {slot}", swap.from));
            self.pending = None;
            if let Some(heal) = self.healing.take_if(|heal| heal.wounded_slot == slot) {
                self.last_heal = Some(elapsed);
                let health = stable_health(previous, current);
                if let Some((_, hp, max)) = health.filter(|&(_, _, max)| max == heal.max_hp) {
                    io.progress(&format!(
                        "已切回 {slot} 号位，血量 {}% → {}%",
                        percent(heal.hp, max),
                        percent(hp, max)
                    ));
                } else {
                    io.progress(&format!("已切回 {slot} 号位，未能核实治疗后血量"));
                }
            }
        } else if self.healing.is_some() && self.slot != Some(slot) {
            return Err("治疗途中队伍栏位意外变化，自动战斗已停止".into());
        }
        let changed = self.slot.replace(slot) != Some(slot);
        Ok(Some((slot, changed)))
    }
}

pub(in crate::plugins::wuthering) struct State {
    settings: Settings,
    turn: usize,
    rotation_attacks: u8,
    engaged: bool,
    lost_since: Option<Duration>,
    party: Party,
    visit: Visit,
    axis: axis::Cursor,
    engine: profiles::Engine,
    identifying: Option<Duration>,
    lock_sent: bool,
}

impl State {
    pub(in crate::plugins::wuthering) fn new(settings: Settings) -> Self {
        Self {
            settings,
            turn: 0,
            rotation_attacks: 0,
            engaged: false,
            lost_since: None,
            party: Party::default(),
            visit: Visit::default(),
            axis: axis::Cursor::default(),
            engine: profiles::Engine::default(),
            identifying: None,
            lock_sent: false,
        }
    }

    pub(in crate::plugins::wuthering) fn profile_engaged(&self) -> bool {
        self.engaged
            && (!self.settings.rotation.is_empty()
                || self.settings.profiles.iter().any(Option::is_some))
    }

    pub(in crate::plugins::wuthering) fn uses_team(&self) -> bool {
        !self.settings.rotation.is_empty()
            || self.settings.rotate
            || self.settings.healer.is_some()
            || self.settings.roster.is_some()
    }

    pub(in crate::plugins::wuthering) fn rotation_engaged(&self) -> bool {
        self.engaged && !self.settings.rotation.is_empty()
    }

    pub(super) fn engaged(&self) -> bool {
        self.engaged
    }

    pub(in crate::plugins::wuthering) fn confirm_exit(&self) -> Result<(), String> {
        self.party.check_switch()
    }

    pub(in crate::plugins::wuthering) fn finish(&self) -> Result<(), String> {
        self.confirm_exit()?;
        if self.party.missing_since.is_some() {
            Err("战斗辅助结束，未能核实队伍栏和当前角色".into())
        } else if self.lost_since.is_some() {
            Err("战斗辅助结束，未能核实后续战斗画面".into())
        } else {
            Ok(())
        }
    }

    #[cfg(test)]
    pub(in crate::plugins::wuthering) fn next(
        &mut self,
        io: &impl Control,
        previous: &[Line],
        current: &[Line],
        elapsed: Duration,
    ) -> Result<Option<Input>, String> {
        self.observe(
            io,
            Sight {
                previous,
                current,
                concerto: None,
                ring: None,
                forte: false,
            },
            enemy_confirmed(previous, current),
            elapsed,
        )
    }

    pub(in crate::plugins::wuthering) fn next_frame(
        &mut self,
        io: &impl Control,
        previous: &Frame,
        current: &Frame,
        elapsed: Duration,
    ) -> Result<Option<Input>, String> {
        self.observe_frame(
            io,
            previous,
            current,
            enemy_confirmed(previous, current),
            elapsed,
        )
    }

    pub(in crate::plugins::wuthering) fn next_confirmed_arena(
        &mut self,
        io: &impl Control,
        previous: &Frame,
        current: &Frame,
        elapsed: Duration,
    ) -> Result<Option<Input>, String> {
        // The caller verifies live stage markers in both frames before reaching this method.
        let live_hud = |lines: &[Line]| {
            !blocked(lines) && unique(health_readings(lines)).is_some_and(|(hp, _)| hp > 0)
        };
        self.observe_frame(
            io,
            previous,
            current,
            live_hud(previous) && live_hud(current),
            elapsed,
        )
    }

    fn identify_party(
        &mut self,
        io: &impl Control,
        previous: &Frame,
        current: &Frame,
        elapsed: Duration,
    ) -> Result<bool, String> {
        let Some(team) = self.settings.roster else {
            return Ok(true);
        };
        let mut resolved = self.settings.profiles;
        let mut waiting = false;
        for (i, member) in team.iter().enumerate() {
            let auto = matches!(member, Character::Auto);
            let expected = if auto {
                resolved[i]
            } else {
                profiles::Profile::find(member.name())
            };
            let seen = current.portraits[i]
                .filter(|&n| previous.portraits[i] == Some(n))
                .and_then(profiles::Profile::find);
            if let Some(observed) = seen {
                if let Some(configured) = expected {
                    if !observed.same_character(configured) {
                        return Err(format!(
                            "{} 号位头像为{}，与{}不符，已停止战斗。",
                            i + 1,
                            observed.name,
                            configured.name
                        ));
                    }
                } else if auto {
                    if observed.name == "漂泊者" {
                        return Err("请手动指定漂泊者属性，头像不能区分属性。".into());
                    }
                    resolved[i] = Some(observed);
                }
            } else if auto && expected.is_none() {
                waiting = true;
            }
        }
        if waiting {
            if elapsed.saturating_sub(*self.identifying.get_or_insert(elapsed)) >= HUD_TIMEOUT {
                return Err("头像不明确，未执行战斗动作。请在队伍管理手动选择角色。".into());
            }
            return Ok(false);
        }
        self.identifying = None;
        for (i, member) in team.iter().enumerate() {
            if !matches!(member, Character::Auto) {
                continue;
            }
            let Some(p) = resolved[i] else {
                return Ok(false);
            };
            if resolved
                .iter()
                .enumerate()
                .any(|(j, r)| j != i && r.is_some_and(|q| p.same_character(q)))
            {
                return Err("多个栏位识别为同一角色，请手动核对队伍。".into());
            }
            if self.settings.profiles[i].is_none() {
                io.progress(&format!("{} 号位头像识别为{}", i + 1, p.name));
            }
        }
        self.settings.profiles = resolved;
        Ok(true)
    }

    fn observe_frame(
        &mut self,
        io: &impl Control,
        previous: &Frame,
        current: &Frame,
        confirmed: bool,
        elapsed: Duration,
    ) -> Result<Option<Input>, String> {
        if confirmed && !menu_or_tool(current) && !menu_or_tool(previous) {
            check_fault(previous, current)?;
            if !self.identify_party(io, previous, current, elapsed)? {
                return Ok(None);
            }
            if self.settings.auto_target
                && self.settings.rotation.is_empty()
                && !self.lock_sent
                && previous.unlocked
                && current.unlocked
                && enemy_confirmed(previous, current)
            {
                self.party.check_timeout(elapsed)?;
                self.lock_sent = true;
                self.engaged = true;
                self.lost_since = None;
                io.progress("检测到未锁敌，本次交战尝试一次中键锁定");
                return Ok(Some(Input::LockTarget));
            }
        } else {
            self.identifying = None;
        }
        self.observe(
            io,
            Sight {
                previous,
                current,
                forte: previous.forte && current.forte,
                ring: current.ring.filter(|(el, v)| {
                    previous
                        .ring
                        .is_some_and(|(p, n)| p == *el && n.abs_diff(*v) <= 15)
                }),
                concerto: current
                    .concerto
                    .filter(|found| previous.concerto == Some(*found)),
            },
            confirmed,
            elapsed,
        )
    }

    fn observe(
        &mut self,
        io: &impl Control,
        sight: Sight<'_>,
        confirmed: bool,
        elapsed: Duration,
    ) -> Result<Option<Input>, String> {
        let (previous, current) = (sight.previous, sight.current);
        check_fault(previous, current)?;
        if menu_or_tool(current) || menu_or_tool(previous) {
            self.observe_end(io, previous, current, elapsed)?;
            return Ok(None);
        }
        self.party.check_timeout(elapsed)?;
        self.engine.animation(confirmed, elapsed, &sight);
        if !confirmed {
            self.observe_end(io, previous, current, elapsed)?;
            return Ok(None);
        }
        if let Some(roster) = self.settings.roster {
            let roster = std::array::from_fn(|i| match roster[i] {
                Character::Auto => {
                    self.settings.profiles[i].map_or(Character::Auto, Character::Profile)
                }
                member => member,
            });
            verify_visible_party(roster, previous, current)?;
        }
        self.engaged = true;
        self.lost_since = None;
        if self.rotation_engaged() {
            self.rotation_input(io, &sight, elapsed)
        } else if self.uses_team() {
            self.team_input(io, &sight, elapsed)
        } else {
            let input = basic_input(
                previous,
                current,
                self.turn,
                self.settings.skill,
                self.settings.liberation,
                self.settings.echo,
                self.settings.heavy_attack,
            );
            self.turn += 1;
            Ok(Some(input))
        }
    }

    fn observe_end(
        &mut self,
        io: &impl Control,
        previous: &[Line],
        current: &[Line],
        elapsed: Duration,
    ) -> Result<(), String> {
        if !self.engaged {
            return Ok(());
        }
        let disengaged = |lines: &[Line]| {
            (!blocked(lines)
                && play_hud(lines)
                && fault(lines).is_none()
                && clear_center(lines, &[])
                && !lines.iter().any(enemy_label))
                || has(lines, &["挑战成功", "挑战完成", "挑战通关"])
        };
        if disengaged(previous) && disengaged(current) {
            self.party.check_switch()?;
            self.engaged = false;
            self.lock_sent = false;
            self.turn = 0;
            self.rotation_attacks = 0;
            self.party = Party::default();
            self.visit = Visit::default();
            self.axis = axis::Cursor::default();
            if let Some(report) = self.engine.visit_report(&self.settings) {
                io.progress(&report)
            }
            self.engine = profiles::Engine::default();
            if let Some(roster) = self.settings.roster {
                for (i, c) in roster.iter().enumerate() {
                    if matches!(c, Character::Auto) {
                        self.settings.profiles[i] = None;
                    }
                }
            }
            self.lost_since = None;
        } else if elapsed.saturating_sub(*self.lost_since.get_or_insert(elapsed)) >= HUD_TIMEOUT {
            return Err("战斗画面持续不明确，自动战斗已停止".into());
        }
        Ok(())
    }

    fn rotation_input(
        &mut self,
        io: &impl Control,
        sight: &Sight<'_>,
        elapsed: Duration,
    ) -> Result<Option<Input>, String> {
        let Some((slot, changed)) =
            self.party
                .confirm_slot(io, sight.previous, sight.current, elapsed)?
        else {
            return Ok(None);
        };
        if changed {
            io.progress(&format!("已识别 {slot} 号位，按自定义战斗轴执行"));
        }
        let rotation = &self.settings.rotation;
        let Some(step) = self.axis.ready(rotation, elapsed) else {
            return Ok(None);
        };
        if slot != step.slot {
            return Ok(Some(self.party.switch_to(slot, step.slot, elapsed)));
        }
        Ok(self.axis.run_step(step, rotation.len(), sight, elapsed))
    }

    fn team_input(
        &mut self,
        io: &impl Control,
        sight: &Sight<'_>,
        elapsed: Duration,
    ) -> Result<Option<Input>, String> {
        let (previous, current) = (sight.previous, sight.current);
        let Some((slot, changed)) = self.party.confirm_slot(io, previous, current, elapsed)? else {
            return Ok(None);
        };
        let character = self
            .settings
            .roster
            .map_or(Character::Generic, |team| team[slot as usize - 1]);
        let character = match character {
            Character::Auto => Character::Profile(
                self.settings.profiles[usize::from(slot - 1)].ok_or("未识别当前头像。")?,
            ),
            c => c,
        };
        if changed {
            if let Some(report) = self.engine.visit_report(&self.settings) {
                io.progress(&report)
            }
            self.visit = Visit::new(slot, character, elapsed);
            self.engine.enter(slot, &self.settings.profiles, elapsed);
            io.progress(&format!("已识别 {slot} 号位，使用{}策略", character.name()));
        }
        if let Some(input) = self.start_heal(io, previous, current, slot, elapsed) {
            return Ok(Some(input));
        }
        let healing = self.party.healing.is_some();
        let decision = if self.settings.profiles[slot as usize - 1].is_some() {
            match self.engine.step(&self.settings, sight, elapsed, healing)? {
                profiles::Decision::Send(input) => {
                    if healing && matches!(input, Input::Key(69 | 82) | Input::HoldAbility(..)) {
                        self.visit.heal_attempted = true
                    }
                    return Ok(Some(input));
                }
                profiles::Decision::Wait => return Ok(None),
                profiles::Decision::Leave => VisitAction::Complete("角色策略结束"),
            }
        } else {
            self.visit.next(io, &self.settings, sight, elapsed, healing)
        };
        match decision {
            VisitAction::Wait => Ok(None),
            VisitAction::Send(action) => {
                if matches!(action, Attack) && !healing && character.uses_periodic_heavy() {
                    self.rotation_attacks = (self.rotation_attacks + 1) % 3;
                    if self.rotation_attacks == 0 {
                        return Ok(Some(attack_input(self.settings.heavy_attack)));
                    }
                }
                Ok(Some(action.input(self.settings.heavy_attack)))
            }
            VisitAction::Complete(reason) => {
                if let Some(healing) = &self.party.healing {
                    let wounded = healing.wounded_slot;
                    let detail = if self.visit.heal_attempted {
                        "治疗动作结束"
                    } else {
                        "没有可尝试的治疗技能"
                    };
                    io.progress(&format!("{slot} 号位{detail}，尝试切回 {wounded} 号位"));
                    Ok(Some(self.party.switch_to(slot, wounded, elapsed)))
                } else if self.settings.rotate {
                    let target = self.engine.next_slot(&self.settings, slot, elapsed);
                    io.progress(&format!("{slot} 号位{reason}，尝试切至 {target} 号位"));
                    Ok(Some(self.party.switch_to(slot, target, elapsed)))
                } else {
                    if let Some(report) = self.engine.visit_report(&self.settings) {
                        io.progress(&report)
                    }
                    self.visit = Visit::new(slot, character, elapsed);
                    self.engine.enter(slot, &self.settings.profiles, elapsed);
                    Ok(Some(Attack.input(Duration::ZERO)))
                }
            }
        }
    }

    fn start_heal(
        &mut self,
        io: &impl Control,
        previous: &[Line],
        current: &[Line],
        slot: u8,
        elapsed: Duration,
    ) -> Option<Input> {
        let healer = self.settings.healer.filter(|&healer| healer != slot)?;
        if !self
            .engine
            .can_enter(&self.settings, healer, elapsed, false)
            || self.party.healing.is_some()
            || self
                .party
                .last_heal
                .is_some_and(|last| elapsed.saturating_sub(last) < HEAL_INTERVAL)
        {
            return None;
        }
        let (before, hp, max_hp) = stable_health(previous, current)?;
        let threshold = u64::from(self.settings.threshold);
        if percent(before.max(hp), max_hp) >= threshold {
            return None;
        }
        io.progress(&format!(
            "{slot} 号位血量低于 {threshold}%，尝试切至治疗位 {healer}"
        ));
        self.party.healing = Some(Healing {
            wounded_slot: slot,
            hp,
            max_hp,
        });
        Some(self.party.switch_to(slot, healer, elapsed))
    }
}
