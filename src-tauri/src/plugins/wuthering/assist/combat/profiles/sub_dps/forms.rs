use super::*;

pub(super) fn roccia(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 if f.intro => {
                enter(s, f, 1);
                return heavy(f, 1600);
            }
            0 => s.phase = 2,
            1 | 4 if spent(s, f) < 8000 => {
                if f.forte_mouse && f.heavy {
                    s.count += 1;
                    let hold = if f.airborne { 400 } else { 1600 };
                    s.timers[0] = f.now.saturating_add(hold);
                    return Heavy(hold);
                }
                if spent(s, f) < 450 || recent(f, s.timers[0], 450) {
                    return if f.heavy { Wait(80) } else { Attack };
                }
                s.phase = if s.phase == 1 { 2 } else { 6 };
            }
            1 => s.phase = 2,
            2 => {
                if f.intro && s.count > 0 && !f.ult && !f.skill {
                    return Swap;
                }
                s.phase = 3;
                if f.ult {
                    return Ult;
                }
            }
            3 => {
                s.flags = u32::from(used(f, Ult));
                enter(s, f, 4);
                s.timers[0] = 0;
                if f.skill {
                    return Skill;
                }
                if s.flags == 1 {
                    s.phase = 5;
                }
            }
            4 => return Swap,
            5 => {
                s.phase = 6;
                return if f.echo { Echo } else { Attack };
            }
            _ => return Swap,
        }
    }
}

pub(super) fn iuno(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 if f.airborne && f.elapsed < 2500 => return Attack,
            0 => {
                enter(s, f, 1);
                s.timers[2] = if f.intro { 5500 } else { 1500 };
                if f.echo {
                    return Echo;
                }
            }
            2 => {
                if used(f, Ult) {
                    s.timers[0] = f.now;
                    s.mark = f.elapsed;
                    s.timers[2] = 3000;
                }
                s.phase = 1;
            }
            3 => {
                if f.forte_mouse && f.heavy && spent(s, f) < s.timers[2] {
                    return Heavy(600);
                }
                s.timers[1] = f.now;
                if !f.c6 || s.flags & 4 != 0 {
                    return Swap;
                }
                s.flags |= 4;
                s.mark = f.elapsed;
                s.timers[2] = 5000;
                s.phase = 1;
            }
            4 if !f.intro => return Swap,
            4 => s.phase = 1,
            _ if spent(s, f) >= s.timers[2] => return Swap,
            _ if f.forte_mouse && f.heavy && !recent(f, s.timers[1], 20000) => {
                s.phase = 3;
                return Heavy(600);
            }
            _ if f.forte && !f.forte_mouse && !f.airborne && s.flags & 2 == 0 => {
                s.flags |= 2;
                s.phase = 4;
                s.timers[2] += 3000;
                return Jump;
            }
            _ if f.ult && s.flags & 8 == 0 && !recent(f, s.timers[0], 20000) => {
                s.flags |= 8;
                s.phase = 2;
                return Ult;
            }
            _ => {
                s.count += 1;
                return if s.count % 2 == 1 && f.skill {
                    Skill
                } else {
                    Attack
                };
            }
        }
    }
}

pub(super) fn qiuyuan(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 if (f.intro && f.elapsed < 1170) || (f.airborne && f.elapsed < 2500) => {
                return Attack
            }
            0 => enter(s, f, 1),
            1 if used(f, Ult) => {
                s.mark = f.elapsed;
                return Attack;
            }
            1 if f.echo && s.flags & 1 == 0 => {
                s.flags |= 1;
                return Echo;
            }
            1 if f.ult && s.flags & 2 == 0 => {
                s.flags |= 2;
                return Ult;
            }
            1 if spent(s, f) >= if f.intro { 4000 } else { 1200 } => {
                s.phase = 3;
                return if f.skill { Skill } else { Attack };
            }
            1 if f.forte_mouse && f.heavy => {
                enter(s, f, 2);
                return Heavy(800);
            }
            1 if f.airborne && f.has_teammate("ShoreKeeper") && !recent(f, s.timers[0], 500) => {
                s.timers[0] = f.now;
                return Dodge;
            }
            1 => {
                if spent(s, f) >= 500 {
                    s.flags |= 2;
                }
                return Attack;
            }
            2 if f.forte_mouse && spent(s, f) < 2000 => return heavy(f, 600),
            2 if f.forte_mouse && f.skill => {
                s.phase = 3;
                return Skill;
            }
            _ => return Swap,
        }
    }
}

pub(super) fn denia(s: &mut Memory, f: &Facts) -> Action {
    let second = s.stacks[0] == 1;
    loop {
        match s.phase {
            0 if f.elapsed
                < if f.intro {
                    2000
                } else if second {
                    1300
                } else {
                    0
                } =>
            {
                return Attack
            }
            0 => enter(s, f, 1),
            1 if f.concerto && recent(f, s.timers[0], 10000) => return Swap,
            1 if spent(s, f) >= if second { 4400 } else { 1200 } => return Swap,
            1 if f.skill && s.flags & 1 == 0 => {
                s.flags |= 1;
                return Skill;
            }
            1 if f.ult && s.flags & 2 == 0 => {
                s.flags |= 2;
                s.phase = 2;
                return Ult;
            }
            1 => {
                s.flags &= !1;
                return Attack;
            }
            2 if !used(f, Ult) => s.phase = 1,
            2 if second => {
                s.timers[0] = f.now;
                s.stacks[0] = 0;
                s.phase = 4;
                return if f.echo { Echo } else { Attack };
            }
            2 => {
                s.stacks[0] = 1;
                enter(s, f, 3);
                return Attack;
            }
            3 if spent(s, f) < 1900 => return Attack,
            _ => return Swap,
        }
    }
}

pub(super) fn lucilla(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 if f.elapsed < 500 => return Wait(500 - f.elapsed),
            0 if f.ult_cooldown_ms.is_some_and(|cooldown| cooldown > 1500) => return Swap,
            0 if f.ult && s.flags & 2 == 0 => {
                s.phase = 1;
                if f.echo {
                    return Echo;
                }
            }
            0 if f.forte && !f.ult => return Swap,
            0 if f.elapsed < 7200 && f.skill => {
                s.flags &= !2;
                return HoldSkill(1400);
            }
            0 if f.elapsed < 7200 && f.heavy => {
                s.flags &= !2;
                return Heavy(1400);
            }
            0 => return if f.elapsed < 1000 { Attack } else { Swap },
            1 if f.ult => {
                enter(s, f, 2);
                return Ult;
            }
            1 => s.phase = 0,
            2 if used(f, Ult) => {
                enter(s, f, 3);
                return Wait(3000);
            }
            2 if f.ult && spent(s, f) < 1500 => return Ult,
            2 => {
                s.flags |= 2;
                s.phase = 0;
            }
            3 if spent(s, f) >= 18000 => return Swap,
            3 => {
                if let Some(value) = f.concerto_percent {
                    if value > 10 {
                        s.flags |= 1;
                    } else if value < 5 && s.flags & 1 != 0 {
                        return Swap;
                    }
                }
                return heavy(f, 600);
            }
            _ => return Swap,
        }
    }
}

pub(super) fn rebecca(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 if recent(f, s.timers[0], 17000) => {
                enter(s, f, 8);
                if f.skill {
                    return Skill;
                }
            }
            0 if f.elapsed < if f.intro { 1300 } else { 1800 } => return Attack,
            0 => enter(s, f, 1),
            1 if s.count < if f.intro { 2 } else { 3 } => {
                if f.skill {
                    s.count += 1;
                    enter(s, f, 2);
                    return Skill;
                }
                if spent(s, f) < 2000 {
                    return Attack;
                }
                s.phase = 3;
            }
            1 => {
                enter(s, f, 3);
                if f.skill {
                    return Skill;
                }
            }
            2 if spent(s, f) < if !f.intro && s.count == 3 { 1000 } else { 1500 } => {
                return Wait(100)
            }
            2 => enter(s, f, 1),
            3 if f.forte_mouse && f.heavy => {
                s.phase = 4;
                return Heavy(1500);
            }
            3 if spent(s, f) < 4000 => return Attack,
            3 => s.phase = 4,
            4 => {
                s.phase = 5;
                if f.echo {
                    return Echo;
                }
            }
            5 => enter(s, f, 6),
            6 if used(f, Ult) => {
                enter(s, f, 7);
                s.timers[1] = f.now;
                return Attack;
            }
            6 if spent(s, f) < 800 => return if f.ult { Ult } else { Attack },
            6 => return Swap,
            7 if spent(s, f) < 5200 => {
                if f.ult && !recent(f, s.timers[1], 900) {
                    s.timers[1] = f.now;
                    return Ult;
                }
                return Attack;
            }
            7 => {
                s.timers[0] = f.now;
                enter(s, f, 8);
            }
            8 if spent(s, f) < 500 || (!f.concerto && spent(s, f) < 2700) => return Attack,
            _ => return Swap,
        }
    }
}

pub(super) fn suoming(s: &mut Memory, f: &Facts) -> Action {
    let cleaver = f.has("裂隙") || f.forte_mouse;
    loop {
        match s.phase {
            0 if f.intro && f.elapsed < 1600 => return Attack,
            0 => enter(s, f, 1),
            1 if spent(s, f) < 1000 && !f.ult => return Attack,
            1 => {
                s.phase = 2;
                if f.ult {
                    return Ult;
                }
            }
            2 if used(f, Ult) && !f.dps => {
                s.phase = 8;
                if f.echo {
                    return Echo;
                }
                return SwapIntro;
            }
            2 if used(f, Ult) || f.intro => {
                enter(s, f, 3);
                if !used(f, Ult) && f.echo {
                    return Echo;
                }
            }
            2 => enter(s, f, 7),
            3 if f.dps && f.skill && s.flags == 0 => {
                s.flags = 1;
                return Skill;
            }
            3 if cleaver && f.skill => enter(s, f, 4),
            3 if spent(s, f) < 15000 => return Attack,
            3 => return Swap,
            4 if cleaver && f.skill && spent(s, f) < 6000 => return HoldSkill(2000),
            4 => {
                enter(s, f, 5);
                return Wait(3000);
            }
            5 if !f.skill && spent(s, f) < 11000 => return Attack,
            5 => {
                s.phase = 9;
                return if f.echo { Echo } else { Attack };
            }
            7 if spent(s, f) < 1100 => return Attack,
            8 => return SwapIntro,
            _ => return Swap,
        }
    }
}
