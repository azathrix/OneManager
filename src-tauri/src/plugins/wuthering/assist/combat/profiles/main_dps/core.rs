use super::*;

pub(super) fn base_rotation(s: &mut Memory, f: &Facts, intro: u64) -> Action {
    if f.intro && f.elapsed < intro {
        return Wait(100);
    }
    if land(f, intro + 1000) {
        return Wait(100);
    }
    if s.phase == 3 && f.cast == Some(Skill) {
        return Swap;
    }
    // Chixia inherits this routine. Calcharo waits an additional second on intro.
    for (phase, available, action) in [
        (1, f.echo, Echo),
        (2, f.ult, Ult),
        (3, f.skill, Skill),
        (4, f.forte_mouse && f.heavy, Heavy(750)),
    ] {
        if s.phase < phase && available {
            enter(s, f, phase);
            return action;
        }
    }
    leave(s)
}

pub(super) fn yangyang_sp(s: &mut Memory, f: &Facts) -> Action {
    if f.cast == Some(Ult) && s.count < 2 {
        s.count += 1;
    }
    let limit = if f.intro { 8000 } else { 3200 } + s.count as u64 * 2000;
    if f.elapsed >= limit {
        if s.flags & 4 == 0 {
            s.flags |= 4;
            return Wait(100);
        }
        return Swap;
    }
    if f.ult && s.flags & 1 == 0 {
        s.flags |= 1;
        return Ult;
    }
    if f.skill {
        if s.phase == 0 {
            enter(s, f, 1);
        } else if age(s, f) >= 200 {
            enter(s, f, 0);
            return Skill;
        }
    } else {
        s.phase = 0;
        if f.echo && s.flags & 2 == 0 {
            s.flags |= 2;
            return Echo;
        }
    }
    if f.heavy {
        Heavy((limit - f.elapsed).min(750))
    } else {
        Attack
    }
}

pub(super) fn rover(s: &mut Memory, f: &Facts) -> Action {
    if land(f, 2500) && f.element != "Aero" {
        return Wait(100);
    }
    match f.element {
        "Electro" => rover_electro(s, f),
        "Spectro" => {
            if f.intro && f.elapsed < 1000 {
                return Attack;
            }
            match s.phase {
                0 => {
                    enter(s, f, 1);
                    if f.heavy {
                        Heavy(400)
                    } else {
                        Attack
                    }
                }
                1 if age(s, f) < 1100 => {
                    if age(s, f) < 400 {
                        Wait(100)
                    } else {
                        Attack
                    }
                }
                1 if f.echo => {
                    s.phase = 2;
                    Echo
                }
                1 | 2 if f.forte && f.skill => {
                    enter(s, f, 3);
                    Skill
                }
                3 if age(s, f) < 1400 => Attack,
                1..=3 if f.ult || f.skill => {
                    s.phase = 4;
                    if f.ult {
                        Ult
                    } else {
                        Skill
                    }
                }
                _ => leave(s),
            }
        }
        "Havoc" => {
            if f.forte_mouse && f.heavy && s.phase == 0 {
                s.phase = 1;
                return Heavy(750);
            }
            if f.ult && s.phase < 2 {
                s.phase = 2;
                return Ult;
            }
            if f.skill && s.phase < 3 {
                enter(s, f, 3);
                return Skill;
            }
            if s.phase == 3 && f.cast == Some(Skill) {
                return Swap;
            }
            if f.echo && s.phase < 4 {
                s.phase = 4;
                return Echo;
            }
            if f.elapsed < 1100 {
                Attack
            } else {
                leave(s)
            }
        }
        "Aero" => {
            if f.airborne && s.phase < 3 && f.elapsed < 4000 {
                return Attack;
            }
            let skyfall = f.has_teammate("Cartethyia") && f.has_teammate("Phoebe");
            if !f.forte && f.skill && s.phase < 2 {
                if f.echo && s.phase == 0 {
                    s.phase = 1;
                    return Echo;
                }
                s.phase = 2;
                return Skill;
            }
            if skyfall && f.skill && s.phase == 2 && f.elapsed < 5000 {
                s.phase = 3;
                return Skill;
            }
            if f.ult && s.phase < 4 {
                s.phase = 4;
                return Ult;
            }
            if f.airborne && f.elapsed < 6500 {
                return Attack;
            }
            if f.forte && f.skill && s.phase < 5 {
                s.phase = 5;
                return Skill;
            }
            leave(s)
        }
        _ => {
            if f.intro && f.elapsed < 1100 {
                Attack
            } else if f.echo && s.phase < 1 {
                s.phase = 1;
                Echo
            } else if f.ult && s.phase < 2 {
                s.phase = 2;
                Ult
            } else if f.skill && s.phase < 3 {
                s.phase = 3;
                Skill
            } else if s.phase == 0 && f.elapsed < 2100 {
                Attack
            } else {
                leave(s)
            }
        }
    }
}

fn rover_electro(s: &mut Memory, f: &Facts) -> Action {
    if f.echo && s.phase == 0 {
        s.phase = 1;
        return Echo;
    }
    if f.ult && s.phase < 2 {
        s.phase = 2;
        return Ult;
    }
    match s.phase {
        4 if age(s, f) < 1500 => Wait(100),
        4 if !f.forte => {
            enter(s, f, 5);
            if !f.concerto && f.ult {
                Ult
            } else {
                Attack
            }
        }
        4 if age(s, f) < 2600 => Wait(100),
        4 if f.skill && s.count < 2 => {
            s.count += 1;
            enter(s, f, 4);
            Skill
        }
        4 => Swap,
        5 if !f.concerto && age(s, f) < 2000 => Attack,
        5 => Swap,
        _ if f.forte && f.skill => {
            s.count = 1;
            enter(s, f, 4);
            Skill
        }
        _ if !f.forte && f.skill && s.phase < 3 => {
            s.phase = 3;
            Skill
        }
        _ if f.elapsed < if f.intro { 8000 } else { 12000 } => Attack,
        _ => Swap,
    }
}

pub(super) fn encore(s: &mut Memory, f: &Facts) -> Action {
    if s.phase == 3 && f.cast == Some(Ult) {
        s.timers[0] = record(f.now);
        enter(s, f, 4);
    }
    let burst = since(s.timers[0], f.now);
    // The burst and the delayed exit after a charged attack survive swapping.
    if f.heavy
        && f.forte_mouse
        && f.intro
        && (6000..10000).contains(&burst)
        && since(s.timers[1], f.now) >= 4600
    {
        s.timers[1] = record(f.now);
        s.phase = 9;
        return Heavy(1200);
    }
    if s.phase == 9 {
        return Swap;
    }
    if burst < 9500 {
        if s.phase < 4 {
            enter(s, f, 4);
        }
        if f.skill && s.flags & 1 == 0 {
            s.flags |= 1;
            return Skill;
        }
        if burst >= 6000 {
            if f.forte_mouse && f.heavy && since(s.timers[1], f.now) >= 4600 {
                s.timers[1] = record(f.now);
                s.phase = 9;
                return Heavy(750);
            }
            return leave(s);
        }
        let chain = if s.flags & 1 == 0 { 2400 } else { 2700 };
        return if age(s, f) < chain { Attack } else { Swap };
    }
    if land(f, 2300) {
        return Wait(100);
    }
    if f.skill && s.phase == 0 {
        enter(s, f, 1);
        return Skill;
    }
    if s.phase == 1 && f.cast == Some(Skill) {
        let first = since(s.timers[2], f.now) >= 4000;
        s.timers[2] = if first { record(f.now) } else { 0 };
        s.phase = 2;
        if first {
            return Swap;
        }
    }
    if f.ult && s.phase < 3 {
        enter(s, f, 3);
        return Ult;
    }
    if f.echo && s.phase < 5 {
        s.phase = 5;
        return Echo;
    }
    leave(s)
}

pub(super) fn jinhsi(s: &mut Memory, f: &Facts) -> Action {
    if s.phase == 0 {
        s.phase = match (s.stacks[0], f.intro) {
            (2, _) => 4,
            (1, _) | (_, true) => 1,
            _ => 7,
        };
    }
    match s.phase {
        1 if f.skill => {
            enter(s, f, 2);
            Skill
        }
        1 if f.elapsed < 1500 => Attack,
        1 => {
            s.stacks[0] = 1;
            s.phase = 7;
            jinhsi(s, f)
        }
        2 if f.cast == Some(Skill) => {
            enter(s, f, 3);
            if f.ult {
                s.flags |= 1;
                Ult
            } else {
                Attack
            }
        }
        2 if age(s, f) < 1500 => Attack,
        2 => {
            s.stacks[0] = 1;
            s.phase = 7;
            jinhsi(s, f)
        }
        3 if age(s, f) < if s.flags & 1 == 0 { 1400 } else { 300 } => Attack,
        3 => {
            s.stacks[0] = 2;
            Swap
        }
        4 if f.skill => {
            s.phase = 5;
            Skill
        }
        4 if f.elapsed < 6000 => Attack,
        4 | 5 => {
            s.stacks[0] = 0;
            s.phase = 7;
            jinhsi(s, f)
        }
        7 if f.echo => {
            s.phase = 8;
            Echo
        }
        _ => leave(s),
    }
}

pub(super) fn changli(s: &mut Memory, f: &Facts) -> Action {
    let brant_outro = f.intro && f.previous == "Brant";
    if s.phase == 0 && ((f.intro && f.elapsed < 700) || s.stacks[0] > 0) {
        s.stacks[0] = 0;
        enter(s, f, 1);
        return Attack;
    }
    if s.phase == 1 && age(s, f) < 500 {
        return Attack;
    }
    if s.phase == 4 && f.cast == Some(Skill) {
        if brant_outro && s.flags & 2 != 0 {
            enter(s, f, 9);
            return Attack;
        }
        s.stacks[0] = 1;
        return Swap;
    }
    if s.phase == 9 {
        if f.forte_mouse && f.heavy {
            s.phase = 5;
            return Heavy(950);
        }
        if age(s, f) < 5000 {
            return Attack;
        }
        s.phase = 5;
    }
    if s.phase == 2 && f.cast == Some(Ult) {
        enter(s, f, 3);
    }
    if s.phase == 3 && !f.forte && age(s, f) < 1200 {
        return Wait(100);
    }
    if s.phase < 5 && f.forte_mouse && f.heavy {
        s.phase = if brant_outro && s.phase != 3 { 5 } else { 8 };
        return Heavy(950);
    }
    if s.phase == 8 || (s.phase == 3 && !brant_outro) {
        return Swap;
    }
    let three_stacks = f.has("离火三层");
    if (s.phase < 2 || s.phase == 5) && f.ult && !(three_stacks && f.skill) {
        enter(s, f, 2);
        return Ult;
    }
    if s.phase < 6 && s.phase != 4 && f.skill {
        if brant_outro && three_stacks {
            s.flags |= 2;
        }
        enter(s, f, 4);
        return Skill;
    }
    if s.phase < 7 && f.echo {
        s.phase = 7;
        return Echo;
    }
    leave(s)
}

pub(super) fn jiyan(s: &mut Memory, f: &Facts) -> Action {
    if f.intro && f.elapsed < 2000 {
        return Attack;
    }
    if s.phase == 0 && f.ult {
        enter(s, f, 1);
        return Ult;
    }
    if s.phase == 1 && f.cast == Some(Ult) {
        enter(s, f, 2);
    }
    if s.phase == 2 {
        return if age(s, f) >= 12000 {
            Swap
        } else if f.skill {
            Skill
        } else {
            Attack
        };
    }
    if !f.forte && !f.concerto && f.elapsed < 5500 {
        if s.count.is_multiple_of(5) && f.heavy {
            s.count += 1;
            return Heavy(450);
        }
        if !f.skill && !f.echo {
            s.count += 1;
            return Attack;
        }
    }
    if !f.forte && f.skill && s.phase < 3 {
        enter(s, f, 3);
        return Skill;
    }
    if s.phase == 3 && age(s, f) < 1000 {
        return Wait(100);
    }
    if f.echo && s.phase < 4 {
        s.phase = 4;
        return Echo;
    }
    leave(s)
}

pub(super) fn lingyang(s: &mut Memory, f: &Facts) -> Action {
    if f.intro && f.elapsed < 800 {
        return Attack;
    }
    if s.phase < 2 && land(f, 2800) {
        return Wait(100);
    }
    if s.phase == 0 && f.echo {
        s.phase = 1;
        return Echo;
    }
    if s.phase < 2 && f.ult {
        enter(s, f, 2);
        return Ult;
    }
    if s.phase == 2 && f.cast == Some(Ult) {
        enter(s, f, 3);
    }
    if s.phase == 3 && age(s, f) < 1000 {
        return Attack;
    }
    let limit = if f.intro { 8800 } else { 8000 };
    if f.elapsed >= limit || (f.concerto && f.elapsed > 2000) {
        return Swap;
    }
    if s.phase == 4 && age(s, f) < 400 {
        return Attack;
    }
    if f.forte_mouse && f.heavy {
        enter(s, f, 4);
        Heavy(750)
    } else if f.skill {
        enter(s, f, 4);
        Skill
    } else if f.ult && s.phase != 2 {
        enter(s, f, 2);
        Ult
    } else {
        Attack
    }
}

pub(super) fn xiangliyao(s: &mut Memory, f: &Facts) -> Action {
    if land(f, 2400) {
        return Wait(100);
    }
    if s.phase == 0 && f.ult {
        enter(s, f, 1);
        return Ult;
    }
    if s.phase == 1 && f.cast == Some(Ult) {
        s.timers[0] = record(f.now);
    }
    if since(s.timers[0], f.now) < 25000 && f.elapsed < 7000 {
        if s.phase >= 2 && f.cast == Some(Skill) {
            return Swap;
        }
        if f.skill {
            enter(s, f, 2);
            return Skill;
        }
        return Attack;
    }
    if f.echo && s.phase < 3 {
        s.phase = 3;
        return Echo;
    }
    if f.skill && s.phase < 3 {
        s.phase = 3;
        return Skill;
    }
    leave(s)
}

pub(super) fn jingran(s: &mut Memory, f: &Facts) -> Action {
    let intro = if f.intro { 1200 } else { 0 };
    if f.elapsed < intro {
        return Wait(100);
    }
    if s.phase == 0 {
        s.phase = 1;
        if f.echo {
            return Echo;
        }
    }
    if s.flags & 1 == 0 && f.cast == Some(Ult) {
        s.flags |= 1;
        s.timers[0] = record(f.now);
        enter(s, f, 2);
    }
    let finished = if s.flags & 1 == 0 {
        f.elapsed >= intro + 8000
    } else {
        since(s.timers[0], f.now) >= 15000
    };
    if finished {
        return Swap;
    }
    if s.phase == 3 && age(s, f) < 800 {
        return Attack;
    }
    if f.forte && f.heavy {
        Heavy(750)
    } else if s.flags & 3 == 0 && f.ult {
        s.flags |= 2;
        Ult
    } else if f.skill {
        enter(s, f, 3);
        Skill
    } else {
        Attack
    }
}
