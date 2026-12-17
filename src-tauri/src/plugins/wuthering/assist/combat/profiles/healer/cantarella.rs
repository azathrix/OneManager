use super::*;

pub(super) fn decide(s: &mut Memory, f: &Facts) -> Action {
    let supported = f.intro && matches!(f.previous, "Roccia" | "Sanhua");
    loop {
        match s.phase {
            0 if f.intro && f.elapsed < 1200 => return Attack,
            0 => {
                s.phase = 1;
                if f.ult {
                    return Ult;
                }
            }
            1 => {
                if f.forte && !f.forte_mouse {
                    enter(s, f, 4);
                    continue;
                }
                enter(s, f, 2);
                if f.skill {
                    return Skill;
                }
            }
            2 if supported && f.airborne && phase_ms(s, f) < 2500 => return Attack,
            2 => {
                if !f.airborne && f.forte_mouse && f.heavy {
                    enter(s, f, 3);
                    return Heavy(2000);
                }
                s.phase = 7;
                if f.echo {
                    return Echo;
                }
                return Attack;
            }
            3 => {
                if !f.forte_mouse {
                    s.timers[0] = f.now.max(1);
                }
                enter(s, f, 4);
            }
            4 => {
                if !active_since(s.timers[0], f.now, 8000) || f.forte_mouse {
                    s.phase = 6;
                    continue;
                }
                if f.skill {
                    enter(s, f, 5);
                    return Skill;
                }
                if f.forte {
                    s.mark = f.now;
                    if f.heavy && !f.airborne {
                        return Heavy(800);
                    }
                    return Attack;
                }
                if phase_ms(s, f) < 500 {
                    return Wait(100);
                }
                s.phase = 6;
            }
            5 => {
                if !supported && f.cast == Some(Skill) {
                    return Swap;
                }
                enter(s, f, 4);
                return Wait(200);
            }
            6 => {
                s.phase = 7;
                if f.echo {
                    return Echo;
                }
            }
            _ => return Swap,
        }
    }
}
