use super::*;

pub(super) fn aemeath(s: &mut Memory, f: &Facts) -> Action {
    let outro = f.intro && matches!(f.previous, "Linnai" | "Denia" | "Suisui");
    if f.intro && s.phase == 0 && f.elapsed < 2100 {
        return Attack;
    }
    let second_ult = f.has("共鸣解放·终式");
    let enhanced_e = f.has("强化共鸣技能") || f.forte;
    if f.cast == Some(Ult) && s.phase == 5 {
        return Swap;
    }
    if f.cast == Some(Ult) && s.phase == 4 {
        enter(s, f, 6);
    }
    if f.cast == Some(Skill) && s.phase == 2 {
        s.flags |= 1;
        enter(s, f, 3);
        if f.echo {
            return Echo;
        }
    }
    let limit = if outro || f.intro { 14100 } else { 12000 };
    if f.elapsed >= limit {
        return Swap;
    }
    let wait_for_intro = !f.intro
        && (f.team.iter().filter(|name| !name.is_empty()).count() != 2
            || CATALOG
                .iter()
                .any(|entry| entry.role == "sub" && f.has_teammate(entry.id)));
    if f.forte_mouse && f.heavy && (s.phase != 1 || age(s, f) >= 1500) {
        enter(s, f, 1);
        return Heavy(1200);
    }
    if wait_for_intro && !f.forte_mouse {
        return leave(s);
    }
    if f.ult && second_ult && s.phase != 5 {
        enter(s, f, 5);
        return Ult;
    }
    if f.ult && s.flags & 2 == 0 {
        s.flags |= 2;
        enter(s, f, 4);
        return Ult;
    }
    if f.skill && enhanced_e && (s.phase != 2 || age(s, f) >= 1500) {
        enter(s, f, 2);
        return Skill;
    }
    if !outro && (!f.intro || s.flags & 1 != 0) && matches!(s.phase, 3 | 6) {
        return Swap;
    }
    Attack
}

pub(super) fn xigelika(s: &mut Memory, f: &Facts) -> Action {
    if f.intro && f.elapsed < 770 {
        return Attack;
    }
    if !f.intro && land(f, 2600) {
        return Wait(100);
    }
    if s.phase == 0 {
        enter(s, f, 1);
        if f.echo {
            return Echo;
        }
    }
    if s.phase == 2 && f.cast == Some(Ult) {
        enter(s, f, 3);
    }
    if s.phase == 4 {
        if !f.forte || age(s, f) >= 3000 {
            return Swap;
        }
        if age(s, f) < 1200 * s.count as u64 {
            return Attack;
        }
    }
    if f.forte {
        if s.phase != 4 {
            s.count = 0;
            enter(s, f, 4);
        }
        s.count += 1;
        if f.forte_mouse && f.heavy {
            return Heavy(1200);
        }
        if f.skill {
            return HoldSkill(1200);
        }
    }
    if f.airborne && s.flags & 1 == 0 {
        s.flags |= 1;
        return Dodge;
    }
    if !f.intro && f.ult && s.phase == 1 {
        enter(s, f, 2);
        return Ult;
    }
    let has_outro = sub_dps_intro(f);
    let limit = if has_outro || s.phase == 3 {
        15000
    } else {
        500
    };
    if s.phase != 4 && age(s, f) >= limit {
        return leave(s);
    }
    if f.skill {
        Skill
    } else {
        Attack
    }
}

pub(super) fn luhesi(s: &mut Memory, f: &Facts) -> Action {
    if f.elapsed < 1100 {
        return Attack;
    }
    if !sub_dps_intro(f) {
        if s.phase == 0 && f.skill {
            s.phase = 1;
            return Skill;
        }
        return Swap;
    }
    if s.phase == 0 {
        enter(s, f, 1);
        if !f.airborne {
            return Jump;
        }
    }
    if f.elapsed >= 13100 || s.phase == 6 {
        return Swap;
    }
    if f.has("肘击") && s.flags & 1 == 0 {
        s.flags |= 1;
        return Dodge;
    }
    if !f.has("肘击") {
        s.flags &= !1;
    }
    if s.phase == 2 && f.skill {
        enter(s, f, 3);
        return Skill;
    }
    if s.phase == 3 && (f.cast == Some(Skill) || f.has("飞踢")) {
        s.count += 1;
        enter(s, f, 4);
        return Attack;
    }
    if s.phase == 4 && age(s, f) < 300 && s.count < 3 {
        return Attack;
    }
    if s.count >= 3 || (s.phase == 3 && age(s, f) >= 1000) {
        if s.count == 2 && land(f, 10000) {
            return Wait(100);
        }
        s.phase = 6;
        return if f.ult { Ult } else { Attack };
    }
    if matches!(s.phase, 1 | 4) && f.skill {
        enter(s, f, 2);
        return Jump;
    }
    if s.phase == 2 && age(s, f) >= 1000 {
        s.phase = 4;
    }
    Attack
}

pub(super) fn hiyuki(s: &mut Memory, f: &Facts) -> Action {
    let limit = if f.intro && f.previous == "Linnai" {
        18000
    } else {
        16000
    };
    if f.intro && f.elapsed < 1000 {
        return Attack;
    }
    if s.phase == 0 {
        if !f.ult && f.ult_cooldown_ms.is_some_and(|remaining| remaining > 3500) {
            return leave(s);
        }
        enter(s, f, 1);
    }
    if s.phase == 2 && f.cast == Some(Ult) {
        enter(s, f, 3);
    }
    if s.phase == 7 {
        return if f.cast == Some(Ult) || age(s, f) >= 8000 {
            Swap
        } else {
            Attack
        };
    }
    let transformed = s.phase >= 3;
    if age(s, f) >= limit {
        return Swap;
    }
    if f.echo && s.flags & 1 == 0 {
        s.flags |= 1;
        return Echo;
    }
    if !transformed && f.ult && s.phase == 1 {
        s.phase = 2;
        return Ult;
    }
    if !transformed && f.forte_mouse && f.heavy && s.flags & 2 == 0 {
        if s.flags & 4 == 0 {
            s.flags |= 4;
            return Dodge;
        }
        s.flags |= 2;
        return Heavy(800);
    }
    let iaijutsu = f.has("居合") || (transformed && f.forte_mouse);
    if transformed && s.flags & 8 != 0 && !iaijutsu {
        s.flags &= !8;
        s.count += 1;
    }
    let required = 4;
    if transformed && f.ult && (s.count >= required || age(s, f) >= limit - 500) {
        enter(s, f, 7);
        return HoldUlt(8000);
    }
    if s.flags & 16 != 0 {
        if f.cast == Some(Skill) || s.flags & 32 != 0 && since(s.timers[0], f.now) < 300 {
            s.flags |= 32;
            return Attack;
        }
        s.flags &= !(16 | 32);
    }
    if f.skill {
        s.flags |= 16;
        s.timers[0] = record(f.now);
        return Skill;
    }
    if transformed && iaijutsu && f.heavy && s.flags & 8 == 0 {
        s.flags |= 8;
        return Heavy(900);
    }
    if transformed && f.has("闪避") && s.flags & 64 == 0 {
        s.flags |= 64;
        return Dodge;
    }
    if !f.has("闪避") {
        s.flags &= !64;
    }
    Attack
}

pub(super) fn lucy(s: &mut Memory, f: &Facts) -> Action {
    if s.phase < 3 && !f.forte && f.elapsed < 8500 {
        if f.skill && s.phase != 1 {
            s.phase = 1;
            return Skill;
        }
        if f.heavy {
            s.phase = 2;
            return Heavy(400);
        }
        s.phase = 2;
        return Attack;
    }
    if s.phase < 3 {
        enter(s, f, 3);
        if f.skill {
            return Skill;
        }
        return Attack;
    }
    if s.phase == 3 && f.forte_mouse && f.heavy && s.count < 2 {
        if s.count != 0 && since(s.timers[0], f.now) < 600 {
            return Wait(100);
        }
        s.count += 1;
        s.timers[0] = record(f.now);
        return Heavy(400);
    }
    if s.phase == 3 && f.forte_mouse && f.heavy {
        enter(s, f, 4);
        return Heavy(2500);
    }
    if s.phase == 3 && f.heavy && age(s, f) < 6000 {
        return Attack;
    }
    if s.phase == 4 && !f.ult && age(s, f) < 2000 {
        return Wait(100);
    }
    if s.phase < 5 {
        s.phase = 5;
        if f.echo {
            return Echo;
        }
    }
    if s.phase == 5 && f.ult {
        enter(s, f, 6);
        return Ult;
    }
    if s.phase == 6 && f.cast == Some(Ult) {
        s.count = 0;
        enter(s, f, 7);
    }
    if s.phase == 7 && s.count < 11 {
        s.count += 1;
        return Attack;
    }
    leave(s)
}

pub(super) fn qingxiao(s: &mut Memory, f: &Facts) -> Action {
    let enhanced_e = f.has("强化共鸣技能") || f.forte;
    let second_heavy = f.has("二段强化重击");
    let heavy_ready = f.forte_mouse || second_heavy;
    let enhanced_outro = f.intro && !f.previous.is_empty();
    if !enhanced_outro {
        if s.phase == 0 && f.skill && enhanced_e {
            s.phase = 1;
            return Skill;
        }
        return leave(s);
    }
    if s.phase == 5 {
        return Swap;
    }
    if s.phase == 3 {
        if f.ult {
            s.phase = 5;
            return Ult;
        }
        return if age(s, f) < 1500 { Wait(100) } else { Swap };
    }
    if matches!(s.phase, 1 | 2) {
        if heavy_ready && age(s, f) < 2000 {
            s.timers[0] = 0;
            return Wait(100);
        }
        if !heavy_ready {
            if s.timers[0] == 0 {
                s.timers[0] = record(f.now);
            }
            if since(s.timers[0], f.now) < 250 {
                return Wait(100);
            }
        }
        if !heavy_ready && s.phase == 2 {
            enter(s, f, 3);
            return Attack;
        }
        if !heavy_ready {
            s.flags |= 1;
        }
        s.phase = 0;
    }
    if f.elapsed >= 18000 {
        return Swap;
    }
    if heavy_ready && f.heavy {
        enter(
            s,
            f,
            if second_heavy || s.flags & 1 != 0 {
                2
            } else {
                1
            },
        );
        s.timers[0] = 0;
        return Heavy(1200);
    }
    if f.skill && enhanced_e {
        Skill
    } else {
        Attack
    }
}

pub(super) fn hsin(s: &mut Memory, f: &Facts) -> Action {
    if s.phase == 1 && f.cast == Some(Ult) {
        enter(s, f, 2);
    }
    if s.phase == 6 {
        if f.cast == Some(Ult) {
            return Swap;
        }
        if age(s, f) < 1500 {
            return Wait(100);
        }
        enter(s, f, 5);
    }
    let finishing = s.phase >= 2 || s.flags & 1 != 0;
    let deadline = if finishing {
        18000
    } else if f.intro {
        12000
    } else {
        6000
    };
    let duration = if finishing {
        since(s.timers[0], f.now)
    } else {
        f.elapsed
    };
    if s.phase == 2 && f.cast == Some(Ult) {
        s.timers[0] = record(f.now);
        s.flags |= 1;
    } else if duration >= deadline && s.phase != 4 {
        return Swap;
    }
    let h2 = f.has("二段强化重击") || (finishing && f.forte_mouse);
    let r2 = f.has("共鸣解放·终式");
    if s.phase == 4 {
        if h2 && age(s, f) < 1450 {
            return Wait(100);
        }
        if !h2 {
            enter(s, f, 5);
        } else {
            enter(s, f, 2);
        }
    }
    if s.phase == 5 || r2 {
        if f.ult {
            if !finishing {
                s.timers[0] = record(f.now);
            }
            enter(s, f, 6);
            return Ult;
        }
        return Wait(100);
    }
    if h2 && f.heavy {
        if !finishing {
            s.timers[0] = record(f.now);
        }
        enter(s, f, 4);
        return Heavy(1200);
    }
    if finishing {
        if f.skill
            && (f.forte || f.has("强化共鸣技能"))
            && (s.flags & 2 == 0 || since(s.timers[1], f.now) >= 250)
        {
            s.flags |= 2;
            s.timers[1] = record(f.now);
            return Skill;
        }
        return Attack;
    }
    if f.skill {
        return Skill;
    }
    if f.ult && s.phase == 0 {
        s.phase = 1;
        return Ult;
    }
    if f.forte_mouse && f.heavy && (s.flags & 4 == 0 || since(s.timers[2], f.now) >= 1200) {
        s.flags |= 4;
        s.timers[2] = record(f.now);
        return Heavy(1200);
    }
    if f.echo && s.flags & 8 == 0 {
        s.flags |= 8;
        Echo
    } else {
        Attack
    }
}
