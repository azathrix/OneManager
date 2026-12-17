use super::*;

const ECHO_WAS_LIT: u32 = 1;
const GROUNDED_DODGE: u32 = 2;
const AIR_ULT_ATTEMPTED: u32 = 4;
const AIR_SKILL_SENT: u32 = 8;

pub(super) fn decide(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 if f.intro && !f.healing && f.elapsed < 1330 => return Attack,
            0 if f.airborne => enter(s, f, 10),
            0 if f.healing || active_since(s.timers[0], f.now, 23000) => {
                s.phase = 20;
                return if f.echo && !f.healing {
                    Echo
                } else if f.skill {
                    Skill
                } else {
                    Attack
                };
            }
            0 => enter(s, f, 1),
            1 if f.airborne => enter(s, f, 10),
            1 if phase_ms(s, f) >= 10000 => return Swap,
            1 if f.forte_mouse && f.heavy => {
                s.phase = 2;
                if s.flags & GROUNDED_DODGE == 0 {
                    s.flags |= GROUNDED_DODGE;
                    return Dodge;
                }
            }
            1 => {
                s.count += 1;
                return if f.skill && s.count.is_multiple_of(2) {
                    Skill
                } else {
                    Attack
                };
            }
            2 => {
                s.phase = 1;
                if f.airborne {
                    enter(s, f, 10);
                    continue;
                }
                if f.forte_mouse && f.heavy {
                    return Heavy(600);
                }
            }
            10 if !f.airborne || phase_ms(s, f) >= 10000 => return Swap,
            10 => {
                if f.echo {
                    s.flags |= ECHO_WAS_LIT;
                } else if s.flags & ECHO_WAS_LIT != 0 {
                    s.flags &= !ECHO_WAS_LIT;
                    return Dodge;
                }
                if f.ult && s.flags & AIR_ULT_ATTEMPTED == 0 {
                    s.flags |= AIR_ULT_ATTEMPTED;
                    return Ult;
                }
                if f.forte_mouse && f.heavy {
                    s.phase = 11;
                    return Heavy(2000);
                }
                if f.skill && s.flags & AIR_SKILL_SENT == 0 {
                    s.flags |= AIR_SKILL_SENT;
                    return Skill;
                }
                s.flags &= !AIR_SKILL_SENT;
                return Attack;
            }
            11 if f.forte_mouse && f.airborne => {
                s.phase = 10;
                return Attack;
            }
            11 => {
                if f.forte_mouse {
                    return Swap;
                }
                s.timers[0] = f.now.max(1);
                enter(s, f, 12);
            }
            12 if f.concerto => return Swap,
            12 if phase_ms(s, f) < 1500 => return Wait(150),
            12 if f.airborne && phase_ms(s, f) < 3500 => return Attack,
            12 => {
                s.phase = 20;
                if f.echo {
                    return Echo;
                }
            }
            _ => return Swap,
        }
    }
}
