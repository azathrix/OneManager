use super::*;

const SAW_HEAVY_READY: u32 = 1;
const PREPARED_LIBERATION: u32 = 2;
const SKILL_LAST: u32 = 4;

pub(super) fn decide(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 if active_since(s.timers[0], f.now, 50000)
                && (!f.intro || active_since(s.timers[0], f.now, 25000)) =>
            {
                return Swap
            }
            0 if f.intro && !f.healing && f.elapsed < 800 => return Attack,
            0 => {
                s.timers[0] = 0;
                enter(s, f, 1);
                if f.echo {
                    return Echo;
                }
            }
            1 => {
                if f.heavy && (f.forte || f.forte_mouse) {
                    if f.forte_mouse {
                        s.flags |= SAW_HEAVY_READY;
                    }
                    s.phase = 2;
                    return Heavy(4600);
                }
                if phase_ms(s, f) >= 10000 || (!f.heavy && (f.forte || f.forte_mouse)) {
                    enter(s, f, 4);
                    if f.ult {
                        s.flags |= PREPARED_LIBERATION;
                    }
                    continue;
                }
                return build(s, f);
            }
            2 => {
                if s.flags & SAW_HEAVY_READY != 0 && f.forte_mouse {
                    s.phase = 3;
                    return Wait(300);
                }
                s.phase = 7;
            }
            3 => {
                s.phase = 7;
                if f.forte_mouse && f.heavy {
                    return Heavy(4600);
                }
            }
            4 => {
                let has_liberation = s.flags & PREPARED_LIBERATION != 0;
                let goal_reached = f.concerto
                    || (has_liberation && f.concerto_percent.is_some_and(|percent| percent >= 80));
                if !goal_reached && phase_ms(s, f) < 3000 {
                    return build(s, f);
                }
                if f.ult {
                    s.phase = 5;
                    return Ult;
                }
                if has_liberation {
                    enter(s, f, 6);
                } else {
                    return Swap;
                }
            }
            5 => {
                if f.cast == Some(Ult) {
                    s.timers[0] = f.now.max(1);
                    return Swap;
                }
                enter(s, f, 6);
            }
            6 if !f.concerto && phase_ms(s, f) < 3000 => return build(s, f),
            7 => {
                enter(s, f, 4);
                if f.ult {
                    s.flags |= PREPARED_LIBERATION;
                }
                return Wait(700);
            }
            _ => return Swap,
        }
    }
}

fn build(s: &mut Memory, f: &Facts) -> Action {
    if f.skill && s.flags & SKILL_LAST == 0 {
        s.flags |= SKILL_LAST;
        Skill
    } else {
        s.flags &= !SKILL_LAST;
        Attack
    }
}
