use super::{
    blocked, clear_center, compact, enemy_label, has, health_readings, play_hud, point, same,
    unique, validate_heavy_attack_ms, world, Control, Input, Line,
};
use std::time::Duration;

const SWITCH_TIMEOUT: Duration = Duration::from_secs(6);
const HUD_TIMEOUT: Duration = Duration::from_secs(10);
const HEAL_INTERVAL: Duration = Duration::from_secs(15);

#[derive(Clone, Copy)]
enum Move {
    Attack,
    Echo,
    Liberation,
    Resonance,
    Jump,
}

use Move::{Attack, Echo, Jump, Liberation, Resonance};

impl Move {
    fn input(self) -> Input {
        match self {
            Attack => Input::Click((0.5, 0.5)),
            Echo => Input::Key(b'Q'.into()),
            Liberation => Input::Key(b'R'.into()),
            Resonance => Input::Key(b'E'.into()),
            Jump => Input::Key(0x20),
        }
    }

    fn cooling_down(self, lines: &[Line]) -> bool {
        // 16:9 skill cooldown cells measured by OK-WW's BaseCombatTask.
        let cell = match self {
            Resonance => 0.82..0.86,
            Echo => 0.86..0.91,
            Liberation => 0.91..0.97,
            Attack | Jump => return false,
        };
        lines.iter().any(|line| {
            if !(0.86..0.93).contains(&line.y)
                || line.x + line.width / 2.0 <= cell.start
                || line.x - line.width / 2.0 >= cell.end
            {
                return false;
            }
            let text = compact(line).replace('．', ".");
            let number = text.trim_end_matches(['s', '秒']);
            number.contains('.')
                && number
                    .parse::<f32>()
                    .is_ok_and(|n| (0.0..=180.0).contains(&n) && n > 0.0)
        })
    }
}

fn attack_input(hold: Duration) -> Input {
    if hold.is_zero() {
        Attack.input()
    } else {
        Input::HoldLeft((0.5, 0.5), hold)
    }
}

#[derive(Clone, Copy)]
enum Character {
    Generic,
    Verina,
    Shorekeeper,
    Baizhi,
}

impl Character {
    fn sequence(self, healing: bool) -> &'static [Move] {
        // Tap sequences based on OK-WW character scripts. Gauge-dependent holds are omitted.
        match self {
            Self::Generic if healing => &[Resonance, Liberation],
            Self::Generic => &[Attack, Resonance, Attack, Echo, Attack, Liberation],
            Self::Verina => &[
                Attack, Attack, Attack, Liberation, Resonance, Echo, Jump, Attack, Attack,
            ],
            Self::Shorekeeper => &[Echo, Liberation, Resonance, Attack],
            Self::Baizhi => &[Liberation, Resonance, Echo, Attack],
        }
    }
}

pub(in crate::plugins::wuthering) struct Settings {
    skill: bool,
    liberation: bool,
    echo: bool,
    rotate: bool,
    roster: Option<[Character; 3]>,
    healer: Option<u8>,
    threshold: u8,
    heavy_attack: Duration,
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
            let characters = roster.split([',', '，']).map(|name| match name.trim() {
                "通用" => Ok(Character::Generic),
                "维里奈" => Ok(Character::Verina),
                "守岸人" => Ok(Character::Shorekeeper),
                "白芷" => Ok(Character::Baizhi),
                _ => Err("队伍角色仅支持通用、维里奈、守岸人和白芷".to_owned()),
            });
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
            roster,
            healer: (healer != 0).then_some(healer),
            threshold,
            heavy_attack: Duration::ZERO,
        })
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
            Attack | Jump => true,
        }
    }
}

fn enemy(lines: &[Line]) -> Option<&Line> {
    if blocked(lines) || !play_hud(lines) || !clear_center(lines, &[]) {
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
        Attack.input()
    } else if matches!(action, Attack) && turn % 6 == 3 {
        // 从第 4 拍起每 6 拍最多替换一个计划普攻，保留技能及冷却时的补位。
        attack_input(heavy_attack)
    } else {
        action.input()
    }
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

    fn confirm_slot(
        &mut self,
        io: &impl Control,
        previous: &[Line],
        current: &[Line],
        elapsed: Duration,
    ) -> Result<Option<(u8, bool)>, String> {
        if let Some(swap) = &self.pending {
            if elapsed.saturating_sub(swap.sent_at) >= SWITCH_TIMEOUT {
                return Err(format!(
                    "未能核实已切至 {} 号队伍栏位，自动战斗已停止",
                    swap.to
                ));
            }
        }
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
        }
    }

    pub(in crate::plugins::wuthering) fn uses_team(&self) -> bool {
        self.settings.rotate || self.settings.healer.is_some() || self.settings.roster.is_some()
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

    pub(in crate::plugins::wuthering) fn next(
        &mut self,
        io: &impl Control,
        previous: &[Line],
        current: &[Line],
        elapsed: Duration,
    ) -> Result<Option<Input>, String> {
        check_fault(previous, current)?;
        if !enemy_confirmed(previous, current) {
            self.observe_end(previous, current, elapsed)?;
            return Ok(None);
        }
        self.engaged = true;
        self.lost_since = None;
        if self.uses_team() {
            self.team_input(io, previous, current, elapsed)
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
        previous: &[Line],
        current: &[Line],
        elapsed: Duration,
    ) -> Result<(), String> {
        if !self.engaged {
            return Ok(());
        }
        let disengaged = |lines: &[Line]| {
            (!blocked(lines) && play_hud(lines) && !lines.iter().any(enemy_label))
                || has(lines, &["挑战成功", "挑战完成", "挑战通关"])
        };
        if disengaged(previous) && disengaged(current) {
            self.party.check_switch()?;
            self.engaged = false;
            self.turn = 0;
            self.rotation_attacks = 0;
            self.party = Party::default();
            self.lost_since = None;
        } else if elapsed.saturating_sub(*self.lost_since.get_or_insert(elapsed)) >= HUD_TIMEOUT {
            return Err("战斗画面持续不明确，自动战斗已停止".into());
        }
        Ok(())
    }

    fn team_input(
        &mut self,
        io: &impl Control,
        previous: &[Line],
        current: &[Line],
        elapsed: Duration,
    ) -> Result<Option<Input>, String> {
        let Some((slot, changed)) = self.party.confirm_slot(io, previous, current, elapsed)? else {
            return Ok(None);
        };
        if changed {
            self.turn = 0;
        }
        if let Some(input) = self.start_heal(io, previous, current, slot, elapsed) {
            return Ok(Some(input));
        }
        let character = self
            .settings
            .roster
            .map_or(Character::Generic, |team| team[slot as usize - 1]);
        let healing = self.party.healing.is_some();
        let sequence = character.sequence(healing);
        while let Some(&action) = sequence.get(self.turn) {
            self.turn += 1;
            if self.settings.allows(action)
                && !action.cooling_down(previous)
                && !action.cooling_down(current)
            {
                if matches!(action, Attack) && !healing {
                    // 轮换中第三个计划普攻可换成重击，治疗和换人照常。
                    self.rotation_attacks = (self.rotation_attacks + 1) % 3;
                    if self.rotation_attacks == 0 {
                        return Ok(Some(attack_input(self.settings.heavy_attack)));
                    }
                }
                return Ok(Some(action.input()));
            }
        }
        if let Some(healing) = &self.party.healing {
            return Ok(Some(self.party.switch_to(
                slot,
                healing.wounded_slot,
                elapsed,
            )));
        }
        if self.settings.rotate {
            return Ok(Some(self.party.switch_to(slot, slot % 3 + 1, elapsed)));
        }
        self.turn = 0;
        Ok(Some(Attack.input()))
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
        if self.party.healing.is_some()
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
