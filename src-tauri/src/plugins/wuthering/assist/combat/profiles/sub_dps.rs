use super::*;
use Action::*;

mod basic;
mod forms;
mod paired;
#[cfg(test)]
mod tests;

pub(super) fn decide(id: &str, s: &mut Memory, f: &Facts) -> Option<Action> {
    let action = match id {
        "Aalto" => basic::aalto(s, f),
        "Yangyang" => basic::yangyang(s, f),
        "Yinlin" => basic::yinlin(s, f),
        "Sanhua" => basic::sanhua(s, f),
        "Yuanwu" => basic::yuanwu(s, f),
        "Danjin" => basic::danjin(s, f),
        "Mortefi" => basic::mortefi(s, f),
        "Lumi" => basic::lumi(s, f),
        "Zhezhi" => paired::zhezhi(s, f),
        "Phoebe" => paired::phoebe(s, f),
        "Ciaccona" => paired::ciaccona(s, f),
        "Lupa" => paired::lupa(s, f),
        "Linnai" => paired::linnai(s, f),
        "Roccia" => forms::roccia(s, f),
        "Iuno" => forms::iuno(s, f),
        "Qiuyuan" => forms::qiuyuan(s, f),
        "Denia" => forms::denia(s, f),
        "Lucilla" => forms::lucilla(s, f),
        "Rebecca" => forms::rebecca(s, f),
        "Suoming" => forms::suoming(s, f),
        _ => return None,
    };
    Some(action)
}

fn enter(s: &mut Memory, f: &Facts, phase: usize) {
    s.phase = phase;
    s.mark = f.elapsed;
}

fn spent(s: &Memory, f: &Facts) -> u64 {
    f.elapsed.saturating_sub(s.mark)
}

fn recent(f: &Facts, timestamp: u64, duration: u64) -> bool {
    timestamp != 0 && f.now.saturating_sub(timestamp) < duration
}

fn used(f: &Facts, action: Action) -> bool {
    f.cast == Some(action)
}

fn heavy(f: &Facts, duration: u64) -> Action {
    if f.heavy {
        Heavy(duration)
    } else {
        Attack
    }
}
