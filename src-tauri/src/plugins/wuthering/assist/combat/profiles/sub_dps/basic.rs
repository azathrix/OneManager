use super::*;

pub(super) fn aalto(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 if (f.intro && f.elapsed < 400) || (f.airborne && f.elapsed < 2500) => return Attack,
            0 => {
                enter(s, f, 1);
                if f.skill {
                    return Skill;
                }
            }
            1 => {
                s.flags |= u32::from(used(f, Skill));
                s.phase = 2;
                if f.echo {
                    return Echo;
                }
            }
            2 => {
                s.phase = 3;
                if f.ult {
                    return Ult;
                }
            }
            _ => {
                s.flags |= u32::from(used(f, Skill)) | (u32::from(used(f, Ult)) << 1);
                return if f.concerto || spent(s, f) >= 4500 {
                    Swap
                } else if f.skill && s.flags & 1 == 0 {
                    Skill
                } else if f.ult && s.flags & 2 == 0 {
                    Ult
                } else {
                    Attack
                };
            }
        }
    }
}

pub(super) fn yangyang(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 if (f.intro && f.elapsed < 600) || (f.airborne && f.elapsed < 2500) => return Attack,
            0 => {
                s.phase = 1;
                if f.skill {
                    return Skill;
                }
            }
            1 => {
                s.phase = 2;
                if f.forte_mouse && f.heavy {
                    return Heavy(800);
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
                if f.ult {
                    return Ult;
                }
            }
            4 => {
                s.flags = u32::from(used(f, Ult));
                enter(s, f, 5);
            }
            5 if s.flags == 0 && f.skill => {
                s.phase = 6;
                return Skill;
            }
            5 if spent(s, f) < if s.flags == 1 { 500 } else { 800 } => return Attack,
            _ => return Swap,
        }
    }
}

pub(super) fn yinlin(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 if f.intro && f.elapsed < 400 => return Wait(400 - f.elapsed),
            0 => {
                s.phase = 1;
                if f.ult {
                    return Ult;
                }
            }
            1 if f.forte_mouse => {
                s.phase = 3;
                if !f.intro && !used(f, Ult) {
                    return Attack;
                }
            }
            1 => {
                s.phase = 2;
                if f.skill {
                    return Skill;
                }
            }
            2 if used(f, Skill) => {
                s.phase = 5;
                return Wait(100);
            }
            2 if f.echo => {
                s.phase = 5;
                return Echo;
            }
            2 | 3 => {
                s.phase = 4;
                return heavy(f, 600);
            }
            4 => {
                s.phase = 5;
                return Wait(400);
            }
            _ => return Swap,
        }
    }
}

pub(super) fn sanhua(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 if f.airborne && f.elapsed < 2500 => return Wait(100),
            0 => {
                s.phase = 1;
                if f.ult {
                    return Ult;
                }
            }
            1 => {
                if used(f, Ult) {
                    if s.flags & 8 != 0 {
                        s.flags = 1;
                        s.phase = 4;
                        return Wait(800);
                    }
                    s.flags = 1;
                    s.phase = 3;
                    return heavy(f, 950);
                }
                s.phase = 2;
                if f.skill {
                    return Skill;
                }
            }
            2 => {
                s.phase = 3;
                if used(f, Skill) || f.forte {
                    return heavy(f, 850);
                }
                return Attack;
            }
            3 => {
                s.phase = 4;
                return Wait(800);
            }
            4 if s.flags == 1 && f.skill => {
                s.phase = 5;
                return Skill;
            }
            5 => {
                s.phase = 6;
                return Wait(300);
            }
            4 | 6 if f.concerto && f.echo => {
                s.phase = 7;
                return Echo;
            }
            _ => return Swap,
        }
    }
}

pub(super) fn yuanwu(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 => {
                s.phase = 1;
                if f.ult && !f.concerto {
                    return Ult;
                }
            }
            1 if used(f, Ult) => {
                s.phase = 4;
                return if f.skill { Skill } else { Attack };
            }
            1 if f.intro => enter(s, f, 3),
            1 => {
                s.phase = 2;
                if f.skill {
                    return Skill;
                }
            }
            2 => {
                s.phase = 4;
                return if f.echo { Echo } else { Attack };
            }
            3 if spent(s, f) < 1200 => return Attack,
            _ => return Swap,
        }
    }
}

pub(super) fn danjin(s: &mut Memory, f: &Facts) -> Action {
    // Do not chain HP-consuming skills at critical health without a healer.
    if (1..=15).contains(&f.hp) {
        return if f.forte && f.heavy && s.phase == 0 {
            s.phase = 8;
            Heavy(800)
        } else {
            Swap
        };
    }
    loop {
        match s.phase {
            0 => {
                s.phase = 1;
                if f.ult {
                    return Ult;
                }
            }
            1 if used(f, Ult) => {
                enter(s, f, 2);
                return Wait(1200);
            }
            2 if f.echo => {
                s.phase = 8;
                return Echo;
            }
            2 if spent(s, f) < 3200 => return Attack,
            2 => return Swap,
            1 if f.intro && f.forte && f.heavy => {
                s.phase = 3;
                return Heavy(800);
            }
            3 => {
                s.phase = 4;
                return Wait(200);
            }
            4 => {
                s.phase = 8;
                return Attack;
            }
            1 if !f.intro && f.airborne && f.elapsed < 2500 => return Attack,
            1 => enter(s, f, 5),
            5 if spent(s, f) < if f.intro { 1100 } else { 400 } => return Attack,
            5 => enter(s, f, 6),
            6 if spent(s, f) < 1100 => return if f.skill { Skill } else { Attack },
            _ => return Swap,
        }
    }
}

pub(super) fn mortefi(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 if (f.intro && f.elapsed < 500) || (f.airborne && f.elapsed < 2500) => return Attack,
            0 => {
                s.phase = 1;
                if f.ult {
                    return Ult;
                }
            }
            1 => {
                s.flags = u32::from(used(f, Ult));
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
            3 => enter(s, f, 4),
            4 if s.flags == 0 && spent(s, f) < 1000 && !f.concerto => {
                if f.ult {
                    s.phase = 5;
                    return Ult;
                }
                return Attack;
            }
            _ => return Swap,
        }
    }
}

pub(super) fn lumi(s: &mut Memory, f: &Facts) -> Action {
    loop {
        match s.phase {
            0 if (f.intro && f.elapsed < 500) || (f.airborne && f.elapsed < 2500) => return Attack,
            0 => {
                enter(s, f, 1);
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
            _ if spent(s, f) >= 5000 || (f.concerto && spent(s, f) >= 1500) => return Swap,
            3 if used(f, Skill) => {
                s.phase = 4;
                s.timers[0] = f.now.saturating_add(400);
            }
            4 if f.now < s.timers[0] => return Attack,
            _ if f.skill => {
                s.phase = 3;
                return Skill;
            }
            _ if f.forte_mouse && f.heavy => {
                s.phase = 2;
                return Heavy(650);
            }
            _ if f.ult => return Ult,
            _ => return Attack,
        }
    }
}
