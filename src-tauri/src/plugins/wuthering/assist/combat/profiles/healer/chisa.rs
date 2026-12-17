use super::*;

const BUFF_TIME: u64 = 20000;
const LONG_SUPPORT: u32 = 1;
const LIBERATION_ATTEMPTED: u32 = 2;
const LIBERATION_ACTIVE: u32 = 4;
const SKILL_ATTEMPTED: u32 = 8;

pub(super) fn decide(s: &mut Memory, f: &Facts) -> Action {
    let intro_time = if f.dps { 800 } else { 2000 };
    let initial_dps_time = if f.intro { 2300 } else { 2500 };
    loop {
        match s.phase {
            0 if f.intro && f.elapsed < intro_time => return Attack,
            0 => {
                if f.intro && !active_since(s.timers[0], f.now, BUFF_TIME) {
                    s.flags |= LONG_SUPPORT;
                }
                enter(s, f, 1);
            }
            1 if f.airborne && !(f.skill || f.ult) && phase_ms(s, f) < 2500 => return Attack,
            1 => {
                enter(s, f, 2);
                if f.echo {
                    return Echo;
                }
            }
            2 => {
                if !f.dps && f.concerto {
                    s.timers[0] = f.now.max(1);
                    return Swap;
                }
                let window = if f.dps {
                    if s.flags & LIBERATION_ACTIVE != 0 {
                        10000
                    } else if s.flags & SKILL_ATTEMPTED != 0 {
                        1700
                    } else {
                        initial_dps_time
                    }
                } else if s.flags & LONG_SUPPORT != 0 {
                    10000
                } else {
                    1200
                };
                let elapsed = phase_ms(s, f);
                if elapsed >= window {
                    return Swap;
                }
                if f.ult && (!f.dps || elapsed < 500) && s.flags & LIBERATION_ATTEMPTED == 0 {
                    s.flags |= LIBERATION_ATTEMPTED;
                    s.phase = 3;
                    return Ult;
                }
                if f.forte && f.skill && s.count < 2 {
                    if f.airborne {
                        return Attack;
                    }
                    s.count += 1;
                    s.phase = 4;
                    return HoldSkill(1200);
                }
                if f.skill
                    && !f.forte
                    && (!f.dps || elapsed < 500 && s.flags & SKILL_ATTEMPTED == 0)
                {
                    s.phase = 5;
                    return Skill;
                }
                return Attack;
            }
            3 => {
                s.phase = 2;
                if f.dps && f.cast == Some(Ult) {
                    s.flags |= LIBERATION_ACTIVE;
                    s.mark = f.now;
                }
            }
            4 => {
                if !f.forte {
                    s.phase = 6;
                    if f.heavy {
                        return Heavy(3500);
                    }
                } else {
                    s.phase = 2;
                    return Attack;
                }
            }
            5 => {
                s.phase = 2;
                if f.dps {
                    s.flags |= SKILL_ATTEMPTED;
                    if f.cast == Some(Skill) {
                        s.mark = f.now;
                    }
                }
                return Attack;
            }
            _ => {
                if !f.dps && f.concerto {
                    s.timers[0] = f.now.max(1);
                }
                return Swap;
            }
        }
    }
}
