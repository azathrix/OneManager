use super::*;

fn visit(elapsed: u64) -> Facts {
    Facts {
        now: 10000 + elapsed,
        elapsed,
        ..Facts::default()
    }
}

#[test]
fn all_healers_finish_a_bounded_visit_with_skills_disabled() {
    for id in [
        "Verina",
        "ShoreKeeper",
        "Suisui",
        "Taoqi",
        "Jianxin",
        "Baizhi",
        "Youhu",
        "Brant",
        "Cantarella",
        "Chisa",
        "Douling",
        "Mornye",
        "Lily",
    ] {
        let mut memory = Memory::default();
        let mut attacked = false;
        let mut finished = false;
        for elapsed in (0..45000).step_by(100) {
            match decide(id, &mut memory, &visit(elapsed)) {
                Some(Swap) => {
                    finished = true;
                    break;
                }
                Some(Attack) => attacked = true,
                Some(Wait(_) | Jump) => {}
                action => panic!("{id} returned {action:?} with all skills disabled"),
            }
        }
        assert!(attacked && finished, "{id} failed to attack and finish");
    }
    assert_eq!(decide("Unknown", &mut Memory::default(), &visit(0)), None);
}

#[test]
fn intro_changes_taoqi_and_baizhi_openers() {
    let mut facts = visit(0);
    facts.ult = true;
    facts.skill = true;
    assert_eq!(decide("Taoqi", &mut Memory::default(), &facts), Some(Ult));
    assert_eq!(decide("Baizhi", &mut Memory::default(), &facts), Some(Ult));

    facts.intro = true;
    assert_eq!(
        decide("Taoqi", &mut Memory::default(), &facts),
        Some(Attack)
    );
    assert_eq!(
        decide("Baizhi", &mut Memory::default(), &facts),
        Some(Skill)
    );
}

#[test]
fn verina_cancels_after_opening_attacks_when_concerto_fills() {
    let mut memory = Memory::default();
    assert_eq!(decide("Verina", &mut memory, &visit(0)), Some(Attack));
    let mut facts = visit(600);
    facts.ult = true;
    assert_eq!(decide("Verina", &mut memory, &facts), Some(Ult));
    facts.concerto = true;
    facts.skill = true;
    assert_eq!(decide("Verina", &mut memory, &facts), Some(Swap));
}

#[test]
fn brant_spends_forte_before_starting_liberation() {
    let mut memory = Memory::default();
    let mut facts = visit(0);
    facts.forte = true;
    facts.skill = true;
    facts.ult = true;
    assert_eq!(decide("Brant", &mut memory, &facts), Some(Skill));
    facts.forte = false;
    facts.skill = false;
    facts.cast = Some(Skill);
    facts.echo = true;
    assert_eq!(decide("Brant", &mut memory, &facts), Some(Echo));
    assert_eq!(decide("Brant", &mut memory, &facts), Some(Ult));
}

#[test]
fn cantarella_waits_for_ground_when_supported_by_sanhua() {
    let mut memory = Memory::default();
    let mut facts = visit(1200);
    facts.intro = true;
    facts.previous = "Sanhua";
    facts.airborne = true;
    facts.forte_mouse = true;
    facts.heavy = true;
    assert_eq!(decide("Cantarella", &mut memory, &facts), Some(Attack));
    facts.airborne = false;
    assert_eq!(decide("Cantarella", &mut memory, &facts), Some(Heavy(2000)));
}

#[test]
fn chisa_only_follows_held_skill_with_heavy_after_forte_consumption() {
    let mut memory = Memory::default();
    let mut facts = visit(0);
    facts.skill = true;
    facts.forte = true;
    facts.heavy = true;
    assert_eq!(decide("Chisa", &mut memory, &facts), Some(HoldSkill(1200)));
    assert_eq!(decide("Chisa", &mut memory, &facts), Some(Attack));

    let mut memory = Memory::default();
    assert_eq!(decide("Chisa", &mut memory, &facts), Some(HoldSkill(1200)));
    facts.forte = false;
    assert_eq!(decide("Chisa", &mut memory, &facts), Some(Heavy(3500)));
}

#[test]
fn douling_needs_skill_confirmation_before_arming_next_visit() {
    let mut memory = Memory::default();
    let mut facts = visit(1200);
    facts.skill = true;
    assert_eq!(decide("Douling", &mut memory, &facts), Some(Skill));
    facts.cast = Some(Skill);
    assert_eq!(decide("Douling", &mut memory, &facts), Some(Wait(200)));
    assert_eq!(decide("Douling", &mut memory, &visit(1400)), Some(Attack));
    assert_eq!(decide("Douling", &mut memory, &visit(2400)), Some(Swap));

    let mut memory = Memory {
        stacks: memory.stacks,
        ..Memory::default()
    };
    let mut facts = visit(0);
    facts.heavy = true;
    facts.ult = true;
    assert_eq!(decide("Douling", &mut memory, &facts), Some(Jump));
    assert_eq!(decide("Douling", &mut memory, &facts), Some(Ult));
}

#[test]
fn douling_holds_heavy_only_with_evidence_of_two_hexagrams() {
    let mut facts = visit(0);
    facts.heavy = true;
    for (readout, action) in [("艮", Swap), ("震艮", Heavy(2500))] {
        let mut memory = Memory {
            stacks: [1, 0, 0, 0],
            ..Memory::default()
        };
        facts.labels = vec![readout.to_owned()];
        assert_eq!(decide("Douling", &mut memory, &facts), Some(Jump));
        assert_eq!(decide("Douling", &mut memory, &facts), Some(action));
    }
}

#[test]
fn suisui_builds_forte_before_liberation_and_needs_concerto_to_leave() {
    let mut memory = Memory::default();
    let mut facts = visit(0);
    facts.ult = true;
    assert_eq!(decide("Suisui", &mut memory, &facts), Some(Attack));

    facts.forte = true;
    for _ in 0..7 {
        assert_eq!(decide("Suisui", &mut memory, &facts), Some(Attack));
    }
    assert_eq!(decide("Suisui", &mut memory, &facts), Some(Ult));
    assert_eq!(decide("Suisui", &mut memory, &facts), Some(Attack));
    facts.concerto = true;
    assert_eq!(decide("Suisui", &mut memory, &facts), Some(Swap));
}

#[test]
fn mornye_uses_quick_actions_within_the_previous_heavy_window() {
    let mut memory = Memory {
        timers: [9000, 0, 0, 0],
        ..Memory::default()
    };
    let mut facts = visit(0);
    facts.echo = true;
    assert_eq!(decide("Mornye", &mut memory, &facts), Some(Echo));
    assert_eq!(decide("Mornye", &mut memory, &facts), Some(Swap));
}

#[test]
fn lily_channels_before_topping_up_and_entering_slumberland() {
    let mut memory = Memory::default();
    let mut facts = visit(0);
    facts.ult = true;
    facts.heavy = true;
    facts.forte_mouse = true;
    assert_eq!(decide("Lily", &mut memory, &facts), Some(Heavy(4600)));
    facts.now += 4600;
    facts.forte_mouse = false;
    assert_eq!(decide("Lily", &mut memory, &facts), Some(Wait(700)));
    facts.now += 700;
    facts.concerto_percent = Some(80);
    assert_eq!(decide("Lily", &mut memory, &facts), Some(Ult));
    facts.cast = Some(Ult);
    assert_eq!(decide("Lily", &mut memory, &facts), Some(Swap));

    let mut memory = Memory {
        timers: memory.timers,
        ..Memory::default()
    };
    facts.cast = None;
    facts.intro = true;
    facts.now += 10000;
    assert_eq!(decide("Lily", &mut memory, &facts), Some(Swap));
}
