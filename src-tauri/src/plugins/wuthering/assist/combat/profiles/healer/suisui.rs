use super::*;

const LIBERATION_ATTEMPTED: u32 = 1;
const SKILL_ATTEMPTED: u32 = 2;

pub(super) fn decide(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 => {
                s.phase = 1;
                if f.intro && f.heavy {
                    return Heavy(1500);
                }
            }
            1 => {
                s.phase = 2;
                if f.intro && f.skill {
                    s.flags |= SKILL_ATTEMPTED;
                    return Skill;
                }
            }
            2 if f.elapsed >= 26000 => return Swap,
            2 if f.forte_mouse => enter(s, f, 4),
            2 if f.forte => {
                s.count = 0;
                enter(s, f, 3);
            }
            2 => {
                if !f.intro && f.skill && s.flags & SKILL_ATTEMPTED == 0 {
                    s.flags |= SKILL_ATTEMPTED;
                    return Skill;
                }
                return Attack;
            }
            3 if f.forte_mouse || s.count >= 7 => enter(s, f, 4),
            3 => {
                s.count += 1;
                return Attack;
            }
            4 => {
                if f.ult && s.flags & LIBERATION_ATTEMPTED == 0 {
                    s.flags |= LIBERATION_ATTEMPTED;
                    return Ult;
                }
                if (f.concerto && (f.forte_mouse || f.forte)) || phase_ms(s, f) >= 12000 {
                    return Swap;
                }
                return Attack;
            }
            _ => return Swap,
        }
    }
}
