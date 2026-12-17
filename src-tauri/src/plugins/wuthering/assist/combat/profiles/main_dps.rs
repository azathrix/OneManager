use super::*;
use Action::*;

mod core;
mod finishers;
mod variants;

pub(super) fn decide(id: &str, s: &mut Memory, f: &Facts) -> Option<Action> {
    let action = match id {
        "YangYangSp" => core::yangyang_sp(s, f),
        "Rover" => core::rover(s, f),
        "Encore" => core::encore(s, f),
        "Jinhsi" => core::jinhsi(s, f),
        "Changli" => core::changli(s, f),
        "Chixia" => core::base_rotation(s, f, 1200),
        "Calcharo" => core::base_rotation(s, f, 2200),
        "Jiyan" => core::jiyan(s, f),
        "Lingyang" => core::lingyang(s, f),
        "Xiangliyao" => core::xiangliyao(s, f),
        "JingRan" => core::jingran(s, f),
        "Camellya" => variants::camellya(s, f),
        "Carlotta" => variants::carlotta(s, f),
        "Zani" => variants::zani(s, f),
        "Cartethyia" => variants::cartethyia(s, f),
        "Phrolova" => variants::phrolova(s, f),
        "Augusta" => variants::augusta(s, f),
        "Galbrena" => variants::galbrena(s, f),
        "Aemeath" => finishers::aemeath(s, f),
        "Xigelika" => finishers::xigelika(s, f),
        "Luhesi" => finishers::luhesi(s, f),
        "Hiyuki" => finishers::hiyuki(s, f),
        "Lucy" => finishers::lucy(s, f),
        "Qingxiao" => finishers::qingxiao(s, f),
        "Hsin" => finishers::hsin(s, f),
        _ => return None,
    };
    Some(action)
}

fn enter(s: &mut Memory, f: &Facts, phase: usize) {
    s.phase = phase;
    s.mark = f.elapsed;
}

fn age(s: &Memory, f: &Facts) -> u64 {
    f.elapsed.saturating_sub(s.mark)
}

fn record(now: u64) -> u64 {
    now.saturating_add(1)
}

fn since(timestamp: u64, now: u64) -> u64 {
    if timestamp == 0 {
        u64::MAX
    } else {
        record(now).saturating_sub(timestamp)
    }
}

fn land(f: &Facts, timeout: u64) -> bool {
    f.airborne && f.elapsed < timeout
}

fn sub_dps_intro(f: &Facts) -> bool {
    f.intro
        && CATALOG
            .iter()
            .any(|entry| entry.role == "sub" && entry.id == f.previous)
}

fn leave(s: &mut Memory) -> Action {
    // Some visits have no usable skills or heavy attack at entry.
    if s.flags & (1 << 31) == 0 {
        s.flags |= 1 << 31;
        Attack
    } else {
        Swap
    }
}

#[cfg(test)]
mod tests;
