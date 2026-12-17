use super::*;

pub(super) fn camellya(s: &mut Memory, f: &Facts) -> Action {
    let concerto = f
        .concerto_percent
        .unwrap_or(if f.concerto { 100 } else { 0 });
    if s.phase == 0 {
        if f.intro && f.elapsed < 1200 {
            return Attack;
        }
        enter(s, f, 1);
    }
    if s.phase == 1 {
        if f.intro && f.heavy && !f.concerto && !f.has("回路耗尽") && age(s, f) < 4600 {
            return Heavy(4600_u64.saturating_sub(age(s, f)).min(750));
        }
        enter(s, f, 2);
        if f.ult && concerto < 82 {
            return Ult;
        }
    }
    let ephemeral = f.has("一日花");
    if s.phase == 2 {
        if f.concerto && ephemeral && f.skill {
            enter(s, f, 3);
            return Skill;
        }
        if concerto < 82 && f.skill && s.flags & 1 == 0 {
            s.flags |= 1;
            return Skill;
        }
        let build_time = if concerto < 82 { 1100 } else { 4600 };
        if age(s, f) < build_time {
            return Attack;
        }
        s.phase = 5;
    }
    if s.phase == 3 {
        if f.cast == Some(Skill) || f.has("含苞") {
            enter(s, f, 4);
            return Wait(1100);
        }
        if age(s, f) < 1600 {
            return Attack;
        }
        s.phase = 5;
    }
    if s.phase == 4 {
        if f.ult && age(s, f) < 1500 && s.flags & 2 == 0 {
            s.flags |= 2;
            return Ult;
        }
        if age(s, f) < 5100 && !f.has("回路耗尽") {
            return if f.heavy { Heavy(750) } else { Attack };
        }
        s.phase = 5;
        if f.skill {
            return Skill;
        }
    }
    if f.echo && s.phase == 5 {
        s.phase = 6;
        return Echo;
    }
    leave(s)
}

pub(super) fn carlotta(s: &mut Memory, f: &Facts) -> Action {
    let interlock = f.has_teammate("Zhezhi");
    let outro = f.intro && f.previous == "Zhezhi";
    if f.intro && f.elapsed < 1300 {
        return Attack;
    }
    if s.phase == 3 && f.cast == Some(Ult) {
        s.stacks[0] = 0;
        s.stacks[1] = 0;
        enter(s, f, 4);
    }
    if s.phase == 4 && age(s, f) < 5500 && s.count < 5 {
        if f.airborne && s.flags & 1 == 0 {
            s.flags |= 1;
            return Dodge;
        }
        if f.ult {
            s.count += 1;
            return Ult;
        }
        return Attack;
    }
    if s.phase < 2 && f.forte_mouse && f.heavy {
        s.stacks[0] = 1;
        s.stacks[1] = 0;
        s.phase = 2;
        return Heavy(850);
    }
    if s.phase == 2 && !outro {
        return Swap;
    }
    if s.phase < 3 && (!interlock || s.stacks[0] > 0 || s.stacks[1] > 0) && f.ult {
        s.phase = 3;
        return Ult;
    }
    if s.phase < 2 && !f.forte_mouse && f.skill && s.stacks[0] == 0 {
        if !f.intro && f.heavy && s.phase == 0 {
            s.phase = 1;
            return Heavy(400);
        }
        s.phase = 5;
        return Skill;
    }
    if s.phase == 5 && f.cast == Some(Skill) {
        s.stacks[1] = s.stacks[1].saturating_add(1);
        return Swap;
    }
    if outro && s.phase < 3 && f.elapsed < 6000 {
        return Attack;
    }
    if outro && s.phase == 4 && f.skill {
        enter(s, f, 6);
        return Skill;
    }
    if s.phase == 6 && age(s, f) < 800 {
        return Attack;
    }
    if f.echo && s.phase != 7 {
        s.phase = 7;
        return Echo;
    }
    leave(s)
}

pub(super) fn zani(s: &mut Memory, f: &Facts) -> Action {
    if land(f, 2500) {
        return Wait(100);
    }
    let enhanced_e = f.has("危机应对协议");
    let blaze_full = f.has("焰光已满");
    let blaze_ready = blaze_full || f.has("焰光充足");
    let nightfall = f.has("夜幕降临");
    if s.phase == 4 && f.cast == Some(Ult) {
        s.timers[0] = record(f.now);
        enter(s, f, 5);
        return Dodge;
    }
    let burst = since(s.timers[0], f.now);
    if burst < 20000 && s.phase != 8 {
        if s.phase < 5 {
            enter(s, f, 5);
        }
        if (burst >= 18300 || (age(s, f) >= 3500 && !nightfall && !f.forte_mouse)) && f.ult {
            s.phase = 8;
            s.timers[0] = 0;
            return Ult;
        }
        if (nightfall || f.forte_mouse) && f.skill && s.flags & 1 == 0 {
            s.flags |= 1;
            return Skill;
        }
        if age(s, f) >= 3100 && s.flags & 2 == 0 {
            s.flags |= 2;
            return Dodge;
        }
        return if age(s, f) < 4200 { Attack } else { Swap };
    }
    if s.phase == 8 {
        return Swap;
    }
    if s.phase < 4 && ((s.phase == 2 && !enhanced_e && blaze_ready) || blaze_full) && f.ult {
        if f.echo && s.flags & 4 == 0 {
            s.flags |= 4;
            return Echo;
        }
        s.phase = 4;
        return Ult;
    }
    if s.phase < 2 && enhanced_e && f.skill {
        enter(s, f, 2);
        return Skill;
    }
    if s.phase == 2 {
        return if age(s, f) < 1000 { Attack } else { Swap };
    }
    if s.phase == 0 && f.skill {
        enter(s, f, 1);
        return Skill;
    }
    if s.phase == 1 && age(s, f) >= 1600 && f.heavy && s.flags & 8 == 0 {
        s.flags |= 8;
        return Heavy(600);
    }
    if !f.concerto && f.elapsed < 4200 {
        Attack
    } else {
        leave(s)
    }
}

pub(super) fn cartethyia(s: &mut Memory, f: &Facts) -> Action {
    if s.phase == 0 {
        if f.intro && f.elapsed < 1200 {
            return Attack;
        }
        s.phase = 1;
        if !f.intro && f.echo {
            return Echo;
        }
    }
    if f.has("芙露德莉斯") || (s.phase == 5 && f.cast == Some(Ult)) {
        s.stacks[0] = 1;
    }
    if f.has("卡提希娅") {
        s.stacks[0] = 0;
    }
    if s.stacks[0] == 0 && (1..5).contains(&s.phase) {
        if land(f, 3000) && s.phase == 1 {
            return Wait(100);
        }
        if s.phase == 1 && !f.forte && !f.has("异权之剑") && f.elapsed < 3500 {
            return Attack;
        }
        if s.phase == 1 {
            s.phase = 2;
            if !f.forte && f.skill && !f.has("神权之剑") {
                return Skill;
            }
        }
        if s.phase == 2 {
            s.phase = 3;
            if f.ult && !f.forte && f.heavy && !f.has("人权之剑") {
                return Heavy(1500);
            }
        }
        if s.phase == 3 && (f.ult || f.forte) {
            s.phase = 4;
            return Jump;
        }
        if s.phase == 4 {
            s.phase = 5;
            return Attack;
        }
    }
    if s.stacks[0] == 0 && s.phase <= 5 {
        if f.ult && s.flags & 1 == 0 {
            enter(s, f, 5);
            s.flags |= 1;
            return Ult;
        }
        return leave(s);
    }
    if s.phase < 7 {
        enter(s, f, 7);
    }
    if s.phase == 7 && f.ult && (f.forte || f.has("剑之所向")) {
        s.phase = 8;
        return Ult;
    }
    if s.phase == 8 {
        if f.cast == Some(Ult) {
            s.stacks[0] = 0;
        }
        s.phase = 9;
        return if f.skill { Skill } else { Attack };
    }
    if s.phase == 9 {
        return Swap;
    }
    if f.skill && s.count == 0 {
        s.count = 1;
        return Skill;
    }
    let chain_time = if s.flags & 1 != 0 {
        3250
    } else if f.intro {
        2700
    } else {
        1900
    };
    if age(s, f) < chain_time {
        Attack
    } else {
        Swap
    }
}

pub(super) fn phrolova(s: &mut Memory, f: &Facts) -> Action {
    let cantarella = f.intro && f.previous == "Cantarella";
    let summoned = since(s.timers[0], f.now);
    if summoned < 24000 && !(cantarella && summoned > 14000) {
        return Swap;
    }
    if f.intro && f.elapsed < 1700 {
        return Attack;
    }
    if f.intro && s.flags & 1 == 0 {
        s.flags |= 1;
        return Dodge;
    }
    if land(f, 3200) {
        return Wait(100);
    }
    if f.cast == Some(Ult) {
        s.timers[0] = record(f.now);
        return Swap;
    }
    if f.ult && s.flags & 2 == 0 {
        s.flags |= 2;
        return Ult;
    }
    if f.forte_mouse && f.heavy && s.phase != 3 {
        enter(s, f, 3);
        return Heavy(950);
    }
    if s.phase == 3 {
        return if age(s, f) < 3000 { Attack } else { Swap };
    }
    if s.phase == 0 {
        enter(s, f, 1);
        if f.skill {
            return Attack;
        }
    }
    if s.phase == 1 && f.skill {
        enter(s, f, 2);
        return Skill;
    }
    if s.phase == 2 {
        if age(s, f) < 300 {
            return Attack;
        }
        if s.flags & 4 == 0 {
            s.flags |= 4;
            return if f.echo { Echo } else { Dodge };
        }
        if cantarella && age(s, f) >= 1000 && f.skill {
            enter(s, f, 2);
            s.flags &= !4;
            return Skill;
        }
        if !cantarella && age(s, f) >= 1000 && f.skill {
            return Swap;
        }
    }
    if f.elapsed
        < if cantarella {
            16000
        } else if f.intro {
            5800
        } else {
            4000
        }
    {
        Attack
    } else {
        Swap
    }
}

pub(super) fn augusta(s: &mut Memory, f: &Facts) -> Action {
    let iuno = f.intro && f.previous == "Iuno";
    if f.intro && f.elapsed < 1130 {
        return Attack;
    }
    if land(f, 3200) {
        return Wait(100);
    }
    if s.phase == 3 || (s.phase == 2 && f.cast == Some(Ult) && !iuno) {
        if s.phase == 3 && f.echo {
            s.phase = 4;
            return Echo;
        }
        return Swap;
    }
    if s.phase == 4 {
        return Swap;
    }
    let majesty = f.has("王权") || f.has("至高王权");
    if f.ult && majesty {
        s.phase = 3;
        return HoldUlt(600);
    }
    if f.heavy && f.forte_mouse && (s.phase != 1 || age(s, f) >= 900) {
        enter(s, f, 1);
        return Heavy(850);
    }
    if s.phase == 1 && age(s, f) < 300 {
        return Attack;
    }
    let intro = if f.intro { 1130 } else { 0 };
    if f.elapsed >= intro + if iuno { 17000 } else { 6000 } {
        s.phase = 4;
        return if f.echo { Echo } else { leave(s) };
    }
    if s.phase == 1 && f.elapsed >= intro + if iuno { 14000 } else { 3000 } {
        return Swap;
    }
    if f.airborne && s.flags & 1 == 0 {
        s.flags |= 1;
        return Dodge;
    }
    if f.skill {
        Skill
    } else if f.ult && s.phase != 2 {
        s.phase = 2;
        Ult
    } else {
        Attack
    }
}

pub(super) fn galbrena(s: &mut Memory, f: &Facts) -> Action {
    if s.phase == 0 {
        s.phase = 1;
        if f.intro {
            return if f.heavy { Heavy(1440) } else { Attack };
        }
    }
    if s.phase == 1 {
        if f.intro {
            s.phase = 2;
            return Dodge;
        }
        if land(f, 2000) {
            return Wait(100);
        }
        s.phase = 2;
    }
    if s.phase == 2 {
        enter(s, f, 3);
        if f.echo {
            return Echo;
        }
    }
    if s.phase == 3 && f.forte {
        s.phase = 4;
        if f.skill {
            return Skill;
        }
    }
    if (s.phase == 4 || f.has("焚身")) && f.ult && s.phase < 5 {
        enter(s, f, 5);
        return Ult;
    }
    if s.phase == 5 && f.cast == Some(Ult) {
        enter(s, f, 6);
    }
    if s.phase == 6 && age(s, f) < 10000 && (age(s, f) < 1000 || f.has("焚身")) {
        if f.airborne && s.flags & 1 == 0 {
            s.flags |= 1;
            return Dodge;
        }
        return Attack;
    }
    if age(s, f) < 1000 {
        return Attack;
    }
    if s.phase < 7 && f.skill {
        s.phase = 7;
        return Skill;
    }
    leave(s)
}
