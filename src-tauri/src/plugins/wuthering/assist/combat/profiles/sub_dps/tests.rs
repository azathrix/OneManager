use super::*;

fn facts_at(elapsed: u64) -> Facts {
    Facts {
        elapsed,
        now: 10_000 + elapsed,
        ..Facts::default()
    }
}

#[test]
fn registered_profiles_finish_without_skills_or_visual_prompts() {
    for id in [
        "Aalto", "Yangyang", "Yinlin", "Sanhua", "Yuanwu", "Danjin", "Mortefi", "Lumi", "Zhezhi",
        "Phoebe", "Ciaccona", "Lupa", "Linnai", "Roccia", "Iuno", "Qiuyuan", "Denia", "Lucilla",
        "Rebecca", "Suoming",
    ] {
        let mut memory = Memory::default();
        let mut actions = (0..30_000)
            .step_by(700)
            .map(|elapsed| decide(id, &mut memory, &facts_at(elapsed)));
        assert!(actions.any(|action| action == Some(Swap)), "{id}");
    }
    assert_eq!(
        decide("unknown", &mut Memory::default(), &Facts::default()),
        None
    );
}

#[test]
fn aalto_retries_skill_and_leaves_on_concerto() {
    let mut memory = Memory::default();
    let mut facts = facts_at(0);
    facts.echo = true;
    assert_eq!(decide("Aalto", &mut memory, &facts), Some(Echo));
    facts.elapsed = 700;
    facts.skill = true;
    assert_eq!(decide("Aalto", &mut memory, &facts), Some(Skill));
    facts.elapsed = 1400;
    facts.cast = Some(Skill);
    assert_eq!(decide("Aalto", &mut memory, &facts), Some(Attack));
    facts.concerto = true;
    assert_eq!(decide("Aalto", &mut memory, &facts), Some(Swap));
}

#[test]
fn sanhua_uses_the_skill_that_confirmed_ice() {
    for (ultimate, expected) in [(true, Heavy(950)), (false, Heavy(850))] {
        let mut memory = Memory::default();
        let mut facts = facts_at(0);
        facts.ult = ultimate;
        facts.skill = !ultimate;
        facts.heavy = true;
        let skill = if ultimate { Ult } else { Skill };
        assert_eq!(decide("Sanhua", &mut memory, &facts), Some(skill));
        facts.elapsed = 1400;
        facts.cast = Some(skill);
        assert_eq!(decide("Sanhua", &mut memory, &facts), Some(expected));
    }
}

#[test]
fn denia_uses_a_confirmed_first_liberation_to_remember_the_second() {
    let mut memory = Memory::default();
    let mut facts = facts_at(0);
    facts.ult = true;
    assert_eq!(decide("Denia", &mut memory, &facts), Some(Ult));
    facts = facts_at(1400);
    facts.cast = Some(Ult);
    assert_eq!(decide("Denia", &mut memory, &facts), Some(Attack));
    let mut next_visit = Memory {
        stacks: memory.stacks,
        timers: memory.timers,
        ..Memory::default()
    };
    facts = facts_at(0);
    facts.ult = true;
    assert_eq!(decide("Denia", &mut next_visit, &facts), Some(Attack));
    facts.elapsed = 1400;
    assert_eq!(decide("Denia", &mut next_visit, &facts), Some(Ult));
    facts = facts_at(2800);
    facts.cast = Some(Ult);
    facts.echo = true;
    assert_eq!(decide("Denia", &mut next_visit, &facts), Some(Echo));
    assert_eq!(next_visit.stacks[0], 0);
}

#[test]
fn roccia_spends_air_prompt_with_short_hold() {
    let mut memory = Memory::default();
    let mut facts = facts_at(0);
    facts.intro = true;
    facts.heavy = true;
    assert_eq!(decide("Roccia", &mut memory, &facts), Some(Heavy(1600)));
    facts = facts_at(1700);
    facts.intro = true;
    facts.heavy = true;
    facts.airborne = true;
    facts.forte_mouse = true;
    assert_eq!(decide("Roccia", &mut memory, &facts), Some(Heavy(400)));
}

#[test]
fn qiuyuan_keeps_liberation_opener_after_slow_echo_confirmation() {
    let mut memory = Memory::default();
    let mut facts = facts_at(0);
    facts.echo = true;
    facts.ult = true;
    assert_eq!(decide("Qiuyuan", &mut memory, &facts), Some(Echo));
    facts = facts_at(1400);
    facts.cast = Some(Echo);
    facts.ult = true;
    assert_eq!(decide("Qiuyuan", &mut memory, &facts), Some(Ult));
    facts = facts_at(2800);
    facts.cast = Some(Ult);
    assert_eq!(decide("Qiuyuan", &mut memory, &facts), Some(Attack));
}

#[test]
fn lucilla_charges_after_failed_liberation_and_pulses_after_confirmation() {
    let mut memory = Memory::default();
    let mut facts = facts_at(700);
    facts.ult = true;
    facts.skill = true;
    assert_eq!(decide("Lucilla", &mut memory, &facts), Some(Ult));
    facts = facts_at(2200);
    facts.ult = true;
    facts.skill = true;
    assert_eq!(
        decide("Lucilla", &mut memory, &facts),
        Some(HoldSkill(1400))
    );
    facts = facts_at(4200);
    facts.ult = true;
    assert_eq!(decide("Lucilla", &mut memory, &facts), Some(Ult));
    facts = facts_at(5600);
    facts.cast = Some(Ult);
    assert_eq!(decide("Lucilla", &mut memory, &facts), Some(Wait(3000)));
    facts = facts_at(8600);
    facts.heavy = true;
    facts.concerto_percent = Some(20);
    assert_eq!(decide("Lucilla", &mut memory, &facts), Some(Heavy(600)));
    facts.concerto_percent = Some(0);
    assert_eq!(decide("Lucilla", &mut memory, &facts), Some(Swap));

    let mut cooldown = facts_at(700);
    cooldown.skill = true;
    cooldown.ult_cooldown_ms = Some(1600);
    assert_eq!(
        decide("Lucilla", &mut Memory::default(), &cooldown),
        Some(Swap)
    );
}

#[test]
fn suoming_support_passes_intro_but_dps_enters_forte() {
    for dps in [false, true] {
        let mut memory = Memory::default();
        let mut facts = facts_at(0);
        facts.dps = dps;
        facts.ult = true;
        assert_eq!(decide("Suoming", &mut memory, &facts), Some(Ult));
        facts = facts_at(1400);
        facts.dps = dps;
        facts.cast = Some(Ult);
        facts.echo = true;
        facts.skill = true;
        facts.forte_mouse = true;
        assert_eq!(
            decide("Suoming", &mut memory, &facts),
            Some(if dps { Skill } else { Echo })
        );
        facts = facts_at(2800);
        facts.dps = dps;
        facts.skill = true;
        facts.forte_mouse = true;
        assert_eq!(
            decide("Suoming", &mut memory, &facts),
            Some(if dps { HoldSkill(2000) } else { SwapIntro })
        );
    }
}
