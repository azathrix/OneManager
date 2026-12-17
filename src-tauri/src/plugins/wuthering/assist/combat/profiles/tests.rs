use super::*;
use std::collections::HashSet;

#[test]
fn short_retries_require_no_observed_cooldown_and_preserve_hold_limits() {
    let sight = Sight {
        previous: &[],
        current: &[],
        ring: None,
        concerto: None,
        forte: true,
    };
    for (name, expected) in [("布兰特", 69), ("洛瑟菈", 82)] {
        let config = Settings::new(
            true,
            true,
            false,
            true,
            &format!("{name}，通用，通用"),
            0,
            40,
        )
        .unwrap()
        .with_profiles(true);
        let mut run = Engine::default();
        run.enter(1, &config.profiles, Duration::ZERO);
        for ms in [500, 800, 1100] {
            let issued = run
                .step(&config, &sight, Duration::from_millis(ms), false)
                .unwrap();
            if ms == 800 {
                assert!(matches!(issued, Decision::Wait));
            } else {
                assert!(
                    matches!(issued,Decision::Send(Input::Key(k)) if k==expected),
                    "{name} at {ms}"
                );
            }
        }
    }
    let config = Settings::new(true, true, false, true, "绯雪，莉莉，通用", 0, 40)
        .unwrap()
        .with_profiles(true)
        .with_heavy_attack(850)
        .unwrap();
    let mut run = Engine::default();
    run.enter(1, &config.profiles, Duration::ZERO);
    run.slots[0].phase = 3;
    run.slots[0].count = 4;
    assert!(
        matches!(run.step(&config,&sight,Duration::from_secs(2),false).unwrap(),Decision::Send(Input::HoldAbility(82,t)) if t==Duration::from_secs(8))
    );
    run.enter(2, &config.profiles, Duration::from_secs(12));
    assert!(
        matches!(run.step(&config,&sight,Duration::from_secs(13),false).unwrap(),Decision::Send(Input::HoldLeft(_,t)) if t==Duration::from_millis(850))
    );
}

#[test]
fn sanhua_channels_during_ultimate_without_repeating_heavy() {
    let config = Settings::new(true, true, false, true, "散华，通用，通用", 0, 40)
        .unwrap()
        .with_profiles(true)
        .with_heavy_attack(650)
        .unwrap();
    let mut run = Engine::default();
    run.enter(1, &config.profiles, Duration::ZERO);
    let sight = Sight {
        previous: &[],
        current: &[],
        concerto: None,
        ring: None,
        forte: false,
    };
    assert!(
        matches!(run.step(&config,&sight,Duration::ZERO,false).unwrap(),Decision::Send(Input::HeavySkill(82,t)) if t==Duration::from_millis(650))
    );
    let lines = [crate::plugins::wuthering::tests::line("12.0", 0.94, 0.9)];
    let sight = Sight {
        previous: &lines,
        current: &lines,
        ..sight
    };
    assert!(matches!(
        run.step(&config, &sight, Duration::from_millis(850), false)
            .unwrap(),
        Decision::Wait
    ));
    assert!(matches!(
        run.step(&config, &sight, Duration::from_millis(1700), false)
            .unwrap(),
        Decision::Send(Input::Key(69))
    ));
}

#[test]
fn shorekeeper_dodge_requires_full_outro_and_distinct_air_events() {
    let cfg = Settings::new(true, true, true, true, "守岸人，珂莱塔，仇远", 0, 40)
        .unwrap()
        .with_profiles(true);
    let mut run = Engine::default();
    let t = Duration::from_secs;
    run.enter(1, &cfg.profiles, t(0));
    run.enter(2, &cfg.profiles, t(1));
    assert!(!run.shore_dodge("Carlotta", true, t(2)));
    run.enter(1, &cfg.profiles, t(3));
    run.outgoing = true;
    run.enter(3, &cfg.profiles, t(4));
    assert!(!run.shore_dodge("Lily", true, t(5)));
    for n in 0..5 {
        assert!(run.shore_dodge("Qiuyuan", true, t(n + 6)));
        assert!(!run.shore_dodge("Qiuyuan", true, t(n + 6)));
        assert!(!run.shore_dodge("Qiuyuan", false, t(n + 6)));
    }
    assert!(!run.shore_dodge("Qiuyuan", true, t(12)));
    run.shore_uses = 1;
    assert!(!run.shore_dodge("Qiuyuan", true, t(34)));
}

#[test]
fn animation_only_extends_active_buffs_on_verified_liberation() {
    let mut run = Engine::default();
    let ms = Duration::from_millis;
    run.buff_until = [ms(500), ms(10000), ms(0)];
    let cd = [super::super::Line {
        text: "14.0".into(),
        x: 0.94,
        y: 0.90,
        width: 0.03,
        height: 0.03,
    }];
    let sight = Sight {
        previous: &cd,
        current: &cd,
        concerto: None,
        ring: None,
        forte: false,
    };
    run.animation(false, ms(1000), &sight);
    run.animation(true, ms(2000), &sight);
    assert_eq!(run.buff_until[1], ms(10000));
    run.pending[2] = Some(2100);
    run.animation(false, ms(2300), &sight);
    run.animation(true, ms(4000), &sight);
    run.animation(true, ms(4100), &sight);
    assert_eq!(run.buff_until, [ms(500), ms(11600), ms(0)]);
}

#[test]
fn intro_prioritizes_missing_buffs_and_avoids_support_loops() {
    let cfg = Settings::new(true, true, true, true, "今汐，锁冥，千咲", 0, 40)
        .unwrap()
        .with_profiles(true);
    let mut engine = Engine::default();
    let t = Duration::from_secs;
    engine.enter(1, &cfg.profiles, t(0));
    engine.outgoing = true;
    assert_eq!(engine.next_slot(&cfg, 1, t(1)), 3);
    engine.enter(3, &cfg.profiles, t(1));
    engine.outgoing = true;
    assert_eq!(engine.next_slot(&cfg, 3, t(3)), 2);
    engine.enter(2, &cfg.profiles, t(3));
    assert_eq!(engine.buff_until[2], t(23));
    engine.outgoing = true;
    assert_eq!(engine.next_slot(&cfg, 2, t(4)), 1);
    engine.enter(1, &cfg.profiles, t(4));
    assert_eq!(engine.buff_until[1], t(12));
    assert_eq!(engine.next_slot(&cfg, 1, t(6)), 2);
    engine.enter(2, &cfg.profiles, t(24));
    assert_eq!(engine.next_slot(&cfg, 2, t(25)), 3);
    engine.enter(3, &cfg.profiles, t(25));
    assert_eq!(engine.next_slot(&cfg, 3, t(26)), 1);
    assert_eq!(engine.buff_until[1], t(12));
}

#[test]
fn full_rosters_confirm_casts_and_handoff_in_all_three_slots() {
    let variants = [
        "漂泊者·衍射",
        "漂泊者·湮灭",
        "漂泊者·气动",
        "漂泊者·导电",
        "千咲·主输出",
        "锁冥·主输出",
        "洛可可·6链",
        "尤诺·6链",
    ];
    for name in CATALOG.iter().map(|p| p.name).chain(variants) {
        let peers: Vec<_> = ["守岸人", "忌炎", "散华"]
            .into_iter()
            .filter(|&n| n != name)
            .take(2)
            .collect();
        for slot in 1u8..=3 {
            let mut team = [name, peers[0], peers[1]];
            team.rotate_right(usize::from(slot - 1));
            let settings = Settings::new(true, true, true, true, &team.join("，"), 0, 40)
                .unwrap()
                .with_profiles(true)
                .with_heavy_attack(600)
                .unwrap();
            let mut engine = Engine::default();
            engine.enter(slot, &settings.profiles, Duration::ZERO);
            let mut cd = Vec::new();
            let mut handoff = false;
            for frame in 0..=151 {
                let t = Duration::from_millis(frame * 200);
                let sight = Sight {
                    previous: &cd,
                    current: &cd,
                    ring: None,
                    concerto: None,
                    forte: frame > 3,
                };
                let decision = engine.step(&settings, &sight, t, false).unwrap();
                match decision {
                    Decision::Leave => {
                        let next = engine.next_slot(&settings, slot, t);
                        assert_ne!(slot, next);
                        engine.enter(next, &settings.profiles, t);
                        assert_eq!(
                            engine.previous,
                            settings.profiles[usize::from(slot - 1)].unwrap().entry.id
                        );
                        assert_eq!(engine.pending, [None; 3]);
                        handoff = true;
                        break;
                    }
                    Decision::Send(
                        Input::Key(k) | Input::HoldAbility(k, _) | Input::HeavySkill(k, _),
                    ) if matches!(k, 69 | 81 | 82) => {
                        let x = match k {
                            69 => 0.84,
                            81 => 0.9,
                            _ => 0.94,
                        };
                        if !cd.iter().any(|l| l.x == x) {
                            cd.push(super::super::Line {
                                text: "9.0".into(),
                                x,
                                y: 0.90,
                                width: 0.03,
                                height: 0.03,
                            })
                        }
                    }
                    Decision::Send(Input::HoldLeft(_, t)) => {
                        assert!(t <= Duration::from_millis(600))
                    }
                    _ => {}
                }
            }
            assert!(handoff, "{name} {slot}");
        }
    }
}

#[test]
fn six_chain_damage_roles_change_rotation() {
    for (name, expected) in [("洛可可", 2), ("洛可可·6链", 3), ("尤诺·6链", 3)] {
        let config = Settings::new(
            true,
            true,
            true,
            true,
            &format!("布兰特，莫宁，{name}"),
            0,
            40,
        )
        .unwrap()
        .with_profiles(true);
        assert_eq!(
            Engine::default().next_slot(&config, 1, Duration::ZERO),
            expected
        );
    }
}

#[test]
fn every_catalog_entry_reaches_the_engine_with_ability_toggles_enforced() {
    let mut names = HashSet::new();
    let mut ids = HashSet::new();
    let sight = Sight {
        previous: &[],
        current: &[],
        ring: None,
        concerto: None,
        forte: false,
    };
    for entry in CATALOG.iter() {
        assert!(names.insert(entry.name));
        assert!(ids.insert(entry.id));
        for enabled in [true, false] {
            let config = Settings::new(
                enabled,
                enabled,
                enabled,
                true,
                &format!("{}，通用，通用", entry.name),
                0,
                40,
            )
            .unwrap()
            .with_profiles(true)
            .with_heavy_attack(if enabled { 900 } else { 0 })
            .unwrap();
            let mut run = Engine::default();
            run.enter(1, &config.profiles, Duration::ZERO);
            assert_eq!(config.profiles[0].unwrap().entry.id, entry.id);
            let mut done = false;
            for i in 0..=150 {
                let outcome = run
                    .step(&config, &sight, Duration::from_millis(i * 200), false)
                    .unwrap();
                match outcome {
                    Decision::Leave => {
                        done = true;
                        break;
                    }
                    Decision::Send(
                        Input::Key(69 | 81 | 82)
                        | Input::HoldAbility(..)
                        | Input::HoldLeft(..)
                        | Input::HeavySkill(..),
                    ) => assert!(enabled, "{}", entry.id),
                    _ => {}
                }
            }
            assert!(done, "{}", entry.id);
        }
    }
    assert_eq!(ids.len(), 58);
}

#[test]
fn special_builds_are_explicit_and_shared_state_resets_on_reentry() {
    for id in ["千咲·主输出", "锁冥·主输出"] {
        assert!(Profile::find(id).unwrap().dps);
    }
    for id in ["尤诺·6链", "洛可可·6链"] {
        assert!(Profile::find(id).unwrap().c6);
    }
    assert!(Profile::find("忌炎·6链").is_none());
    let config = Settings::new(true, true, true, true, "今汐，莉莉，莫宁", 0, 40)
        .unwrap()
        .with_profiles(true);
    let mut engine = Engine::default();
    engine.enter(1, &config.profiles, Duration::ZERO);
    engine.slots[0].phase = 3;
    engine.slots[0].stacks[1] = 2;
    engine.slots[1].timers[0] = 1000;
    assert_eq!(engine.next_slot(&config, 1, Duration::from_secs(28)), 3);
    engine.outgoing = true;
    assert_eq!(engine.next_slot(&config, 1, Duration::from_secs(28)), 2);
    engine.enter(2, &config.profiles, Duration::from_secs(28));
    assert!(engine.intro);
    assert_eq!(engine.previous, "Jinhsi");
    engine.enter(1, &config.profiles, Duration::from_secs(30));
    assert_eq!(engine.slots[0].stacks[1], 2);
    assert_eq!(engine.slots[0].phase, 0);
    assert!(!engine.intro);
}
