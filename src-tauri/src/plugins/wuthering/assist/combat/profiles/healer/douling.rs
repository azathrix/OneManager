use super::*;

pub(super) fn decide(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 if s.stacks[0] == 1 => {
                enter(s, f, 10);
                return Jump;
            }
            0 if f.elapsed < 1200 && !f.airborne => return Attack,
            0 => enter(s, f, 1),
            1 if f.airborne && phase_ms(s, f) < 2500 => return Attack,
            1 => {
                enter(s, f, 2);
                if f.skill {
                    return Skill;
                }
                s.phase = 20;
            }
            2 if f.cast == Some(Skill) => {
                enter(s, f, 3);
                return Wait(200);
            }
            2 if phase_ms(s, f) < 500 => return Wait(100),
            2 => s.phase = 20,
            3 if f.airborne && phase_ms(s, f) < 2500 => return Attack,
            3 => enter(s, f, 4),
            4 if phase_ms(s, f) < 1000 && !f.airborne => return Attack,
            4 => {
                s.stacks[0] = 1;
                return Swap;
            }
            10 => {
                enter(s, f, 11);
                if f.airborne {
                    return Attack;
                }
            }
            11 => {
                // A single hexagram changes the hold into a self-damaging cast.
                if f.heavy && has_pair(f) {
                    s.count += 1;
                    s.phase = 12;
                    return Heavy(2500);
                }
                s.phase = 20;
            }
            12 if f.airborne && s.count < 3 => enter(s, f, 13),
            12 => s.phase = 20,
            13 if f.airborne && phase_ms(s, f) < 2500 => return Attack,
            13 => s.phase = 11,
            20 => {
                s.stacks[0] = 0;
                s.phase = 21;
                if f.echo {
                    return Echo;
                }
            }
            21 => {
                s.phase = 22;
                if f.ult {
                    return Ult;
                }
            }
            _ => return Swap,
        }
    }
}

fn has_pair(f: &Facts) -> bool {
    ["艮艮", "艮震", "震艮", "震震"]
        .iter()
        .any(|pair| f.has(pair))
}
