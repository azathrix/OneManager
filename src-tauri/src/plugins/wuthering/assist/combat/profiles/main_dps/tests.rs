use super::*;

fn choose(id: &str, state: &mut Memory, facts: &Facts) -> Action {
    decide(id, state, facts).expect("main DPS profile")
}

#[test]
fn every_main_dps_is_registered_and_can_finish_with_skills_disabled() {
    let mut count = 0;
    for entry in super::super::CATALOG
        .iter()
        .filter(|entry| entry.role == "main")
    {
        let mut state = Memory::default();
        let mut finished = false;
        for tick in 0..300 {
            let facts = Facts {
                now: tick * 100,
                elapsed: tick * 100,
                ..Facts::default()
            };
            let action = choose(entry.id, &mut state, &facts);
            assert!(
                matches!(action, Attack | Jump | Dodge | Wait(_) | Swap),
                "{}",
                entry.id
            );
            if action == Swap {
                finished = true;
                break;
            }
        }
        assert!(finished, "{}", entry.id);
        count += 1;
    }
    assert_eq!(count, 25);
    assert_eq!(
        decide("unknown", &mut Memory::default(), &Facts::default()),
        None
    );
}

#[test]
fn inherited_rotation_waits_for_e_and_calcharo_protects_intro() {
    let mut facts = Facts {
        intro: true,
        elapsed: 1200,
        echo: true,
        ..Facts::default()
    };
    assert_eq!(choose("Chixia", &mut Memory::default(), &facts), Echo);
    assert_eq!(
        choose("Calcharo", &mut Memory::default(), &facts),
        Wait(100)
    );
    let mut state = Memory::default();
    facts.elapsed = 2200;
    facts.echo = false;
    facts.skill = true;
    facts.forte_mouse = true;
    facts.heavy = true;
    assert_eq!(choose("Calcharo", &mut state, &facts), Skill);
    facts.skill = false;
    facts.cast = Some(Skill);
    assert_eq!(choose("Calcharo", &mut state, &facts), Swap);
}

#[test]
fn encore_enters_burst_only_after_confirmation_and_carries_it_across_swaps() {
    let mut state = Memory::default();
    let mut facts = Facts {
        now: 2000,
        ult: true,
        ..Facts::default()
    };
    assert_eq!(choose("Encore", &mut state, &facts), Ult);
    assert_eq!(state.timers[0], 0);
    facts.cast = Some(Ult);
    facts.elapsed = 500;
    facts.now += 500;
    facts.ult = false;
    facts.skill = true;
    assert_eq!(choose("Encore", &mut state, &facts), Skill);
    let mut returning = Memory {
        timers: state.timers,
        ..Memory::default()
    };
    facts.cast = None;
    facts.now += 6500;
    facts.elapsed = 100;
    facts.intro = true;
    facts.forte_mouse = true;
    facts.heavy = true;
    assert_eq!(choose("Encore", &mut returning, &facts), Heavy(1200));
}

#[test]
fn jinhsi_spends_incarnation_on_a_following_visit() {
    let mut state = Memory::default();
    let mut facts = Facts {
        intro: true,
        skill: true,
        ..Facts::default()
    };
    assert_eq!(choose("Jinhsi", &mut state, &facts), Skill);
    facts.skill = false;
    facts.elapsed = 1000;
    facts.cast = Some(Skill);
    assert_eq!(choose("Jinhsi", &mut state, &facts), Attack);
    facts.elapsed = 2400;
    facts.cast = None;
    assert_eq!(choose("Jinhsi", &mut state, &facts), Swap);
    let mut returning = Memory {
        stacks: state.stacks,
        ..Memory::default()
    };
    facts.intro = false;
    facts.elapsed = 0;
    facts.skill = true;
    assert_eq!(choose("Jinhsi", &mut returning, &facts), Skill);
}

#[test]
fn rover_uses_form_specific_spending_and_electro_waits_for_consumption() {
    let mut facts = Facts {
        element: "Havoc",
        heavy: true,
        forte_mouse: true,
        ult: true,
        ..Facts::default()
    };
    assert_eq!(choose("Rover", &mut Memory::default(), &facts), Heavy(750));
    facts.element = "Electro";
    facts.ult = false;
    facts.forte = true;
    facts.skill = true;
    let mut state = Memory::default();
    assert_eq!(choose("Rover", &mut state, &facts), Skill);
    facts.forte = false;
    facts.skill = false;
    facts.elapsed = 1000;
    assert_eq!(choose("Rover", &mut state, &facts), Wait(100));
    facts.elapsed = 1500;
    assert_eq!(choose("Rover", &mut state, &facts), Attack);
    assert_eq!(state.phase, 5);
}

#[test]
fn jingran_spends_forte_before_r_and_times_burst_from_confirmation() {
    let mut state = Memory::default();
    let mut facts = Facts {
        now: 100,
        forte: true,
        heavy: true,
        ult: true,
        ..Facts::default()
    };
    assert_eq!(choose("JingRan", &mut state, &facts), Heavy(750));
    facts.forte = false;
    assert_eq!(choose("JingRan", &mut state, &facts), Ult);
    facts.cast = Some(Ult);
    facts.ult = false;
    facts.now = 1000;
    facts.elapsed = 1000;
    assert_eq!(choose("JingRan", &mut state, &facts), Attack);
    facts.cast = None;
    facts.now = 15999;
    facts.elapsed = 15999;
    assert_eq!(choose("JingRan", &mut state, &facts), Attack);
    facts.now = 16000;
    assert_eq!(choose("JingRan", &mut state, &facts), Swap);
}

#[test]
fn zani_prioritizes_full_blaze_and_reserves_the_second_liberation() {
    let mut facts = Facts {
        now: 1000,
        ult: true,
        echo: true,
        labels: vec!["焰光已满".into()],
        ..Facts::default()
    };
    let mut state = Memory::default();
    assert_eq!(choose("Zani", &mut state, &facts), Echo);
    facts.echo = false;
    assert_eq!(choose("Zani", &mut state, &facts), Ult);
    facts.now = 2000;
    facts.elapsed = 1000;
    facts.cast = Some(Ult);
    facts.ult = false;
    assert_eq!(choose("Zani", &mut state, &facts), Dodge);
    let mut returning = Memory {
        timers: state.timers,
        ..Memory::default()
    };
    facts.now += 18300;
    facts.elapsed = 0;
    facts.ult = true;
    facts.cast = None;
    assert_eq!(choose("Zani", &mut returning, &facts), Ult);
}

#[test]
fn staged_key_holds_run_only_when_their_prompt_is_ready() {
    let mut facts = Facts {
        ult: true,
        labels: vec!["王权".into()],
        ..Facts::default()
    };
    assert_eq!(
        choose("Augusta", &mut Memory::default(), &facts),
        HoldUlt(600)
    );
    let mut state = Memory::default();
    facts.labels.clear();
    assert_eq!(choose("Hiyuki", &mut state, &facts), Ult);
    facts.cast = Some(Ult);
    facts.ult = false;
    facts.heavy = true;
    facts.forte_mouse = true;
    assert_eq!(choose("Hiyuki", &mut state, &facts), Heavy(900));
    state.count = 3;
    facts.cast = None;
    facts.forte_mouse = false;
    facts.ult = true;
    assert_eq!(choose("Hiyuki", &mut state, &facts), HoldUlt(8000));
    let mut state = Memory::default();
    facts = Facts {
        forte: true,
        skill: true,
        ..Facts::default()
    };
    assert_eq!(choose("Xigelika", &mut state, &facts), HoldSkill(1200));
}

#[test]
fn qingxiao_rechecks_second_heavy_prompt_before_liberation() {
    let mut state = Memory::default();
    let mut facts = Facts {
        now: 1000,
        elapsed: 1000,
        intro: true,
        previous: "Iuno",
        heavy: true,
        labels: vec!["二段强化重击".into()],
        ..Facts::default()
    };
    assert_eq!(choose("Qingxiao", &mut state, &facts), Heavy(1200));
    facts.now = 2200;
    facts.elapsed = 2200;
    facts.ult = true;
    facts.labels.clear();
    assert_eq!(choose("Qingxiao", &mut state, &facts), Wait(100));
    facts.now = 2450;
    facts.elapsed = 2450;
    assert_eq!(choose("Qingxiao", &mut state, &facts), Attack);
    assert_eq!(choose("Qingxiao", &mut state, &facts), Ult);
}

#[test]
fn hsin_waits_for_r2_after_h2_without_restarting_e_or_echo() {
    let mut state = Memory::default();
    let mut facts = Facts {
        now: 1000,
        ult: true,
        ..Facts::default()
    };
    assert_eq!(choose("Hsin", &mut state, &facts), Ult);
    facts.now = 2000;
    facts.elapsed = 1000;
    facts.cast = Some(Ult);
    facts.ult = false;
    facts.forte_mouse = true;
    facts.heavy = true;
    assert_eq!(choose("Hsin", &mut state, &facts), Heavy(1200));
    facts.now = 3200;
    facts.elapsed = 2200;
    facts.cast = None;
    facts.forte_mouse = false;
    facts.echo = true;
    facts.skill = true;
    assert_eq!(choose("Hsin", &mut state, &facts), Wait(100));
    facts.ult = true;
    assert_eq!(choose("Hsin", &mut state, &facts), Ult);
}
