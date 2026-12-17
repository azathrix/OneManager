use super::*;

pub(super) fn zhezhi(s: &mut Memory, f: &Facts) -> Action {
    let linked = f.has_teammate("Carlotta");
    let enhanced = f.has("神来之笔") || f.has("极意·神来之笔");
    let reserve = linked && !f.concerto && f.concerto_percent.is_some_and(|value| value >= 60);
    loop {
        match s.phase {
            0 if f.intro && f.elapsed < if linked { 1300 } else { 1500 } => return Attack,
            0 if linked && f.airborne && f.elapsed < 2500 => return Attack,
            0 => enter(s, f, 1),
            1 if linked && !enhanced && !f.forte && !f.concerto && spent(s, f) < 1400 => {
                return Attack;
            }
            1 => {
                s.phase = 2;
                if !reserve && f.ult {
                    return Ult;
                }
            }
            2 if !reserve && (enhanced || s.stacks[0] > 0) => {
                s.stacks[0] = 0;
                s.count = 0;
                enter(s, f, 4);
            }
            2 if f.skill && f.forte && !(linked && f.concerto) => {
                s.phase = 3;
                return Skill;
            }
            2 => s.phase = 5,
            3 => {
                if used(f, Skill) || enhanced {
                    s.stacks[0] = 1;
                    if linked && !reserve {
                        s.count = 0;
                        s.stacks[0] = 0;
                        enter(s, f, 4);
                        return Wait(800);
                    }
                }
                s.phase = 7;
                return Attack;
            }
            7 => {
                s.phase = 8;
                return Wait(800);
            }
            4 if !reserve && !f.concerto && spent(s, f) < 4000 => {
                if f.skill && (enhanced || s.count < 3) {
                    s.count += 1;
                    return Skill;
                }
                if enhanced {
                    return Jump;
                }
                s.phase = 5;
            }
            4 => s.phase = 5,
            5 => {
                s.phase = 6;
                if linked && !reserve && f.ult {
                    return Ult;
                }
            }
            6 => {
                s.phase = 8;
                return if f.echo { Echo } else { Attack };
            }
            _ => return Swap,
        }
    }
}

pub(super) fn phoebe(s: &mut Memory, f: &Facts) -> Action {
    let support =
        f.has_teammate("Zani") || (f.has_teammate("Cartethyia") && f.has_teammate("Rover"));
    let confession = f.has("告解");
    let absolution = f.has("赦罪");
    let aligned = if support { confession } else { absolution };
    let wrong_stance = if support { absolution } else { confession };
    let star_ready = aligned || (s.stacks[0] > 0 && !wrong_stance);
    loop {
        match s.phase {
            0 if f.intro && f.elapsed < 1500 => return Attack,
            0 => {
                s.phase = 1;
                if star_ready && !f.airborne && f.ult {
                    return Ult;
                }
            }
            1 => {
                s.flags |= u32::from(used(f, Ult));
                s.phase = 2;
                if !support && f.echo {
                    return Echo;
                }
            }
            2 if f.airborne => {
                s.phase = 6;
                return Attack;
            }
            2 if wrong_stance
                && f.forte_mouse
                && f.heavy
                && s.count < if support { 4 } else { 2 } =>
            {
                s.count += 1;
                return Heavy(500);
            }
            2 => {
                s.count = 0;
                s.phase = 3;
                if !star_ready && (f.forte || f.forte_mouse) {
                    if support && f.skill {
                        return HoldSkill(800);
                    }
                    if !support && f.heavy {
                        return Heavy(800);
                    }
                }
            }
            3 => {
                if aligned || used(f, Skill) || (f.forte_mouse && !wrong_stance) {
                    s.stacks[0] = 1;
                }
                enter(s, f, 4);
            }
            4 if !f.airborne && (star_ready || s.stacks[0] > 0) && f.ult && s.flags & 1 == 0 => {
                s.flags |= 1;
                return Ult;
            }
            4 if (star_ready || s.stacks[0] > 0) && s.count < if support { 2 } else { 1 } => {
                if f.forte_mouse && f.heavy && !f.airborne {
                    s.count += 1;
                    return Heavy(500);
                }
                if spent(s, f) < 5000 {
                    return Attack;
                }
                s.phase = 5;
            }
            4 => s.phase = 5,
            5 => {
                enter(s, f, 6);
                if f.skill && (!support || (s.stacks[1] > 0 && !confession)) {
                    return Skill;
                }
                return Attack;
            }
            6 if s.stacks[1] == 0 && !f.concerto && spent(s, f) < 5000 => return Attack,
            6 => {
                s.stacks[1] = 1;
                s.phase = 7;
                if support && f.concerto && f.echo {
                    return Echo;
                }
            }
            _ => return Swap,
        }
    }
}

pub(super) fn ciaccona(s: &mut Memory, f: &Facts) -> Action {
    let wind_team = f.has_teammate("Cartethyia");
    let spectro = !wind_team && (f.has_teammate("Phoebe") || f.has_teammate("Zani"));
    let fast = wind_team && recent(f, s.timers[0], 8000);
    loop {
        match s.phase {
            0 if f.intro && f.elapsed < if fast { 800 } else { 1500 } => return Attack,
            0 => {
                s.phase = 1;
                if f.echo {
                    return Echo;
                }
            }
            1 if !f.intro && !fast && !f.forte_mouse => {
                enter(s, f, 2);
                return Jump;
            }
            1 => s.phase = 3,
            2 if (f.airborne || spent(s, f) < 400) && spent(s, f) < 1600 => return Attack,
            2 => s.phase = 3,
            3 => {
                s.phase = 4;
                if f.skill {
                    return Skill;
                }
            }
            4 => {
                s.flags = u32::from(used(f, Skill));
                s.phase = 5;
                if f.forte_mouse && f.heavy && !f.airborne && s.flags == 0 {
                    return Jump;
                }
            }
            5 => {
                s.phase = 6;
                if f.forte_mouse && f.heavy {
                    s.flags = 1;
                    return Heavy(800);
                }
            }
            6 => {
                s.phase = 7;
                if s.flags == 1 && f.ult {
                    return Wait(400);
                }
            }
            7 => {
                s.phase = 8;
                if f.ult {
                    return Ult;
                }
            }
            8 if used(f, Ult) => {
                s.timers[0] = f.now;
                s.phase = 9;
                return if spectro { Wait(600) } else { Swap };
            }
            8 => {
                s.phase = 9;
                return if f.echo { Echo } else { Attack };
            }
            _ => return Swap,
        }
    }
}

pub(super) fn lupa(s: &mut Memory, f: &Facts) -> Action {
    let changli = f.intro && f.previous == "Changli";
    let wolf_ready = f.has("狼焰") || f.has("狼之战技");
    let transformed = recent(f, s.timers[0], 12000);
    loop {
        match s.phase {
            0 if f.intro && f.elapsed < 1000 => return Attack,
            0 => {
                s.phase = 1;
                if f.echo {
                    return Echo;
                }
            }
            1 if (wolf_ready || s.stacks[0] > 0) && f.skill => {
                s.stacks[0] = 0;
                s.phase = 2;
                return Skill;
            }
            2 if used(f, Skill) => {
                s.timers[0] = 0;
                s.phase = if changli { 3 } else { 11 };
                return Wait(1200);
            }
            1 | 2 if f.forte && !wolf_ready && f.heavy => {
                enter(s, f, 8);
                if !f.airborne {
                    return Heavy(600);
                }
            }
            1 | 2 => s.phase = 3,
            3 => {
                s.phase = 4;
                if f.skill {
                    return Skill;
                }
            }
            4 if used(f, Skill) => {
                s.timers[0] = 0;
                if !f.ult {
                    return Swap;
                }
                if f.airborne {
                    return Attack;
                }
                s.phase = 5;
                return Ult;
            }
            4 if f.airborne && f.elapsed < 2500 => return Attack,
            4 => {
                s.phase = 5;
                if f.ult {
                    return Ult;
                }
            }
            5 if used(f, Ult) => {
                s.timers[0] = f.now;
                enter(s, f, 6);
            }
            5 if transformed => enter(s, f, 7),
            5 => {
                s.phase = 11;
                return Attack;
            }
            6 if spent(s, f) < if changli { 1300 } else { 300 } => return Attack,
            6 if !changli => return Swap,
            6 => enter(s, f, 7),
            7 if f.forte && f.heavy => {
                enter(s, f, 8);
                if !f.airborne {
                    return Heavy(600);
                }
            }
            7 if spent(s, f) < 4000 => {
                s.count += 1;
                return if s.count % 2 == 1 { Jump } else { Attack };
            }
            7 => return Swap,
            8 if f.forte && spent(s, f) < if f.airborne { 2000 } else { 1400 } => return Attack,
            8 => {
                if !f.forte {
                    s.stacks[0] = 1;
                }
                if !changli {
                    return Swap;
                }
                enter(s, f, 9);
            }
            9 if (wolf_ready || s.stacks[0] > 0) && f.skill => {
                s.stacks[0] = 0;
                s.phase = 10;
                return Skill;
            }
            9 if spent(s, f) < 500 => return Wait(100),
            9 => return Swap,
            10 => {
                if used(f, Skill) {
                    s.timers[0] = 0;
                }
                s.phase = 11;
                return Wait(1200);
            }
            _ => return Swap,
        }
    }
}

pub(super) fn linnai(s: &mut Memory, f: &Facts) -> Action {
    let accelerated = f.has("加速") || f.has("流光") || f.has("急速");
    loop {
        match s.phase {
            0 if f.intro && accelerated => enter(s, f, 12),
            0 if f.elapsed < 1000 => return Attack,
            0 => {
                s.phase = 1;
                if f.echo {
                    return Echo;
                }
            }
            1 => {
                s.phase = 2;
                if !f.concerto && f.ult {
                    return Ult;
                }
            }
            2 => {
                enter(s, f, 3);
                if !f.forte_mouse && f.skill {
                    return Skill;
                }
            }
            3 if f.forte_mouse && f.heavy => {
                enter(s, f, 4);
                return Heavy(1300);
            }
            3 if spent(s, f) < 2000 => return Attack,
            3 => s.phase = 11,
            4 if f.forte_mouse && f.heavy && spent(s, f) < 5000 => return Heavy(850),
            4 if f.forte_mouse => s.phase = 11,
            4 => {
                enter(s, f, 5);
                return Wait(400);
            }
            5 if accelerated => enter(s, f, 6),
            5 if spent(s, f) < if f.previous == "Aemeath" { 1600 } else { 1000 } => return Attack,
            5 => s.phase = 11,
            6 if !f.forte && !f.concerto && spent(s, f) < 1000 => return Attack,
            6 => enter(s, f, 7),
            7 if f.forte && spent(s, f) < 3000 => return Jump,
            7 if f.forte => s.phase = 11,
            7 => enter(s, f, 8),
            8 if f.skill => {
                s.phase = 9;
                return Skill;
            }
            8 if spent(s, f) < 2000 => return Attack,
            8 => s.phase = 11,
            9 if used(f, Skill) => {
                enter(s, f, 10);
                return Wait(300);
            }
            9 => s.phase = 11,
            10 if f.concerto => s.phase = 11,
            10 if f.skill && !f.airborne => {
                s.phase = 11;
                return Skill;
            }
            10 if spent(s, f) < 3000 => return Attack,
            10 => s.phase = 11,
            11 => {
                enter(s, f, 13);
                if f.ult {
                    return Ult;
                }
            }
            12 if spent(s, f) < 1330 => return Attack,
            12 => s.phase = 11,
            13 if used(f, Ult) && !f.concerto => {
                enter(s, f, 14);
                return Attack;
            }
            14 if !f.concerto && spent(s, f) < 1200 => return Attack,
            _ => return Swap,
        }
    }
}
