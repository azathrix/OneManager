use super::*;
use Action::*;

mod brant;
mod cantarella;
mod chisa;
mod douling;
mod lily;
mod mornye;
mod suisui;

pub(super) fn decide(id: &str, s: &mut Memory, f: &Facts) -> Option<Action> {
    Some(match id {
        "Verina" => verina(s, f),
        "ShoreKeeper" => shorekeeper(s, f),
        "Suisui" => suisui::decide(s, f),
        "Taoqi" => taoqi(s, f),
        "Jianxin" => jianxin(s, f),
        "Baizhi" => baizhi(s, f),
        "Youhu" => youhu(s, f),
        "Brant" => brant::decide(s, f),
        "Cantarella" => cantarella::decide(s, f),
        "Chisa" => chisa::decide(s, f),
        "Douling" => douling::decide(s, f),
        "Mornye" => mornye::decide(s, f),
        "Lily" => lily::decide(s, f),
        _ => return None,
    })
}

fn enter(s: &mut Memory, f: &Facts, phase: usize) {
    s.phase = phase;
    s.mark = f.now;
}

fn phase_ms(s: &Memory, f: &Facts) -> u64 {
    f.now.saturating_sub(s.mark)
}

fn active_since(start: u64, now: u64, limit: u64) -> bool {
    start != 0 && now.saturating_sub(start) < limit
}

fn verina(s: &mut Memory, f: &Facts) -> Action {
    if !f.healing && (f.elapsed >= 6500 || (s.phase >= 1 && f.concerto)) {
        return Swap;
    }
    loop {
        match s.phase {
            0 if !f.healing && f.elapsed < 600 => return Attack,
            0 => s.phase = 1,
            1 => {
                s.phase = 2;
                if f.ult {
                    return Ult;
                }
            }
            2 => {
                s.phase = 3;
                if f.skill {
                    return Skill;
                }
            }
            3 => {
                enter(s, f, 4);
                if f.echo && !f.healing {
                    return Echo;
                }
            }
            4 => {
                s.phase = 5;
                if !f.healing {
                    return Wait(800);
                }
            }
            5 => {
                s.phase = 6;
                if f.forte_mouse && f.heavy && !active_since(s.timers[0], f.now, 8000) {
                    s.timers[0] = f.now.max(1);
                    return Heavy(700);
                }
            }
            6 => {
                enter(s, f, 7);
                return Jump;
            }
            7 if phase_ms(s, f) < 500 => return Attack,
            _ => return Swap,
        }
    }
}

fn shorekeeper(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 if f.intro && !f.healing && f.elapsed < 1200 => return Attack,
            0 => {
                s.phase = 1;
                if f.echo && !f.healing {
                    return Echo;
                }
            }
            1 => {
                s.phase = 2;
                if f.ult {
                    return Ult;
                }
            }
            2 => {
                enter(s, f, 3);
                if f.skill {
                    return Skill;
                }
            }
            3 => {
                if f.cast == Some(Skill) {
                    return Swap;
                }
                s.phase = 4;
                if f.forte_mouse && f.heavy && !f.concerto {
                    return Heavy(2000);
                }
            }
            4 => {
                s.phase = 5;
                if !f.concerto && !f.heavy {
                    return Attack;
                }
            }
            _ => return Swap,
        }
    }
}

fn taoqi(s: &mut Memory, f: &Facts) -> Action {
    if f.intro && !f.healing {
        if s.phase == 0 {
            if (f.airborne && f.elapsed < 2500) || f.elapsed < 900 {
                return Attack;
            }
            enter(s, f, 1);
        }
        return if phase_ms(s, f) < 2500 { Attack } else { Swap };
    }

    loop {
        match s.phase {
            0 if f.ult => {
                s.phase = 1;
                return Ult;
            }
            0 | 1 => {
                s.phase = 2;
                if f.skill {
                    return Skill;
                }
            }
            2 => {
                s.phase = 3;
                if f.echo {
                    return Echo;
                }
            }
            3 => {
                s.phase = 4;
                if !(f.ult || f.skill || f.echo || f.concerto) {
                    return Attack;
                }
            }
            _ => return Swap,
        }
    }
}

fn jianxin(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 if f.intro && f.elapsed < 1000 && !f.healing => return Attack,
            0 => {
                s.phase = 1;
                if f.ult {
                    return Ult;
                }
            }
            1 => {
                s.phase = 2;
                if f.skill {
                    return Skill;
                }
            }
            2 => {
                s.phase = 3;
                if f.echo {
                    return Echo;
                }
            }
            3 => {
                s.phase = 4;
                if !f.concerto {
                    return Attack;
                }
            }
            _ => return Swap,
        }
    }
}

fn baizhi(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 if f.intro && !f.healing && f.elapsed < 1200 => {
                if f.skill {
                    s.phase = 1;
                    return Skill;
                }
                return Attack;
            }
            0 | 1 => {
                s.phase = 2;
                if f.ult {
                    return Ult;
                }
            }
            2 => {
                s.phase = 3;
                if f.skill {
                    return Skill;
                }
            }
            3 => {
                s.phase = 4;
                if f.echo && !f.healing {
                    return Echo;
                }
            }
            4 => {
                s.phase = 5;
                if !f.concerto {
                    return Attack;
                }
            }
            _ => return Swap,
        }
    }
}

// Youhu inherits the base visit unchanged in the reference version.
fn youhu(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 if f.intro && f.elapsed < 1200 && !(f.skill || f.ult) => return Attack,
            0 => {
                s.phase = 1;
                if f.echo {
                    return Echo;
                }
            }
            1 => {
                s.phase = 2;
                if f.ult {
                    return Ult;
                }
            }
            2 => {
                s.phase = 3;
                if f.skill {
                    return Skill;
                }
            }
            3 => {
                if f.cast == Some(Skill) {
                    return Swap;
                }
                s.phase = 4;
                if f.forte_mouse && f.heavy {
                    return Heavy(2000);
                }
                if !f.concerto {
                    return Attack;
                }
            }
            _ => return Swap,
        }
    }
}

#[cfg(test)]
mod tests;
