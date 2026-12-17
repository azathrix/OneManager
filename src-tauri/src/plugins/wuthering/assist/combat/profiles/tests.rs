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
