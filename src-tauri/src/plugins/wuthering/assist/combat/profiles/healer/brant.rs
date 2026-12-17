use super::*;

pub(super) fn decide(s: &mut Memory, f: &Facts) -> Action {
    if f.cast == Some(Ult) {
        s.timers[0] = f.now.max(1);
    }
    loop {
        match s.phase {
            0 if f.intro && f.elapsed < 1300 => return Attack,
            0 => {
                let phase = if f.intro && f.previous == "Lupa" {
                    20
                } else {
                    1
                };
                enter(s, f, phase);
            }
            1 => {
                if f.skill && f.forte {
                    enter(s, f, 2);
                    return Skill;
                }
                s.phase = 4;
            }
            2 => {
                if f.cast == Some(Skill) || !f.forte {
                    s.timers[0] = 0;
                } else if f.skill && phase_ms(s, f) < 1000 {
                    return Skill;
                }
                s.phase = 3;
            }
            3 => {
                s.phase = 4;
                if f.echo {
                    return Echo;
                }
            }
            4 => {
                if f.ult && !f.forte {
                    enter(s, f, 5);
                    return Ult;
                }
                enter(s, f, 6);
            }
            5 if phase_ms(s, f) < 800 => return Attack,
            5 => enter(s, f, 6),
            6 if phase_ms(s, f) < 1300 => {
                s.count += 1;
                return if s.count % 2 == 1 && !f.airborne {
                    Jump
                } else {
                    Attack
                };
            }
            6 if f.forte && f.skill => {
                enter(s, f, 7);
                return Skill;
            }
            6 => s.phase = 8,
            7 => {
                if f.cast == Some(Skill) || !f.forte {
                    s.timers[0] = 0;
                    return Swap;
                }
                if f.skill && phase_ms(s, f) < 1000 {
                    return Skill;
                }
                s.phase = 8;
            }
            8 => {
                s.phase = 9;
                if !active_since(s.timers[0], f.now, 12000) && f.echo {
                    return Echo;
                }
            }
            20 => {
                if f.forte && f.skill {
                    enter(s, f, 21);
                    return Skill;
                }
                if f.ult && s.flags & 1 == 0 {
                    s.flags |= 1;
                    enter(s, f, 20);
                    return Ult;
                }
                let duration = if active_since(s.timers[0], f.now, 12000) {
                    10000
                } else {
                    1500
                };
                if phase_ms(s, f) >= duration {
                    s.phase = 8;
                    continue;
                }
                s.count += 1;
                return if s.count % 2 == 1 && !f.airborne {
                    Jump
                } else {
                    Attack
                };
            }
            21 => {
                if f.cast != Some(Skill) && f.forte && f.skill && phase_ms(s, f) < 1000 {
                    return Skill;
                }
                if active_since(s.timers[0], f.now, 12000) {
                    s.flags |= 2;
                }
                if f.cast == Some(Skill) || !f.forte {
                    s.timers[0] = 0;
                }
                enter(s, f, 22);
            }
            22 if f.airborne && phase_ms(s, f) < 4000 => return Attack,
            22 => s.phase = if s.flags & 2 != 0 { 8 } else { 9 },
            _ => return Swap,
        }
    }
}
