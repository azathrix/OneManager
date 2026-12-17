use super::{
    accounts::{self, Menu},
    assist, benefits,
    benefits::Benefits,
    daily::{self, ReadyPage},
    farm::Farm,
    Check, Control, StepStatus,
};

const HANDOFF_TIMEOUT_SECONDS: u64 = 20;
const HANDOFF_SAMPLE_MS: u64 = 350;

fn automatic_entry(check: &Check) -> bool {
    match check {
        Check::ClaimDaily { auto_navigate, .. } => *auto_navigate,
        Check::Benefits(Benefits::ClaimMonthlyCard { .. }) => false,
        Check::Benefits(_) => true,
        Check::Farm(Farm::Boss { travel_mode, .. }) => travel_mode != "当前位置",
        Check::Farm(_) => true,
        _ => false,
    }
}

fn coordinated_exit(check: &Check) -> bool {
    matches!(check, Check::ClaimDaily { .. } | Check::Benefits(_)) || automatic_entry(check)
}

fn needs_activity_page(check: &Check) -> bool {
    matches!(
        check,
        Check::ClaimDaily { .. }
            | Check::Benefits(Benefits::UseDailyEchoBox { .. })
            | Check::Farm(
                Farm::Tacet {
                    until_daily: true,
                    ..
                } | Farm::Forgery {
                    until_daily: true,
                    ..
                } | Farm::Simulation {
                    until_daily: true,
                    ..
                } | Farm::Cultivation {
                    preview_only: false,
                    until_daily: true,
                    ..
                }
            )
    )
}

fn prepare(io: &impl Control, check: &Check) -> Result<(), (StepStatus, String)> {
    let failed = |e| (StepStatus::Failed, e);
    let first = io.read(true).map_err(failed)?;
    io.wait(HANDOFF_SAMPLE_MS).map_err(failed)?;
    let second = io.read(true).map_err(failed)?;
    let screens = [first, second];
    let [a, b] = &screens;
    if screens.iter().any(|lines| benefits::reward_overlay(lines)) {
        return Err(failed("当前有尚待核对的奖励画面，任务未开始。".into()));
    }
    if screens.iter().any(|lines| assist::play_hud(lines))
        && (daily::confirmed_ready(a, b) != Some(ReadyPage::World)
            || screens
                .iter()
                .any(|lines| accounts::flow_challenge_hud(lines)))
    {
        return Err(failed("未连续核实可导航的大世界画面，任务未开始。".into()));
    }
    if matches!(check, Check::Benefits(task) if task.can_start_from(&screens)) {
        return Ok(());
    }
    let back_to_world = match accounts::flow_menu(a, b) {
        Some(Menu::Terminal | Menu::Benefit) => true,
        Some(Menu::Guide) if needs_activity_page(check) => !daily::can_navigate_guide(a, b),
        Some(Menu::Guide) if matches!(check, Check::Benefits(_)) => {
            daily::confirmed_ready(a, b) != Some(ReadyPage::Guide)
        }
        _ => false,
    };
    if back_to_world {
        io.progress("正在核对当前页面并准备进入任务");
        accounts::restore_flow_world(io, HANDOFF_TIMEOUT_SECONDS)
            .map_err(|e| (StepStatus::Unknown, format!("未核实任务入口，{e}")))?;
    }
    Ok(())
}

pub(super) fn execute_step(
    io: &impl Control,
    check: &Check,
    next: Option<&Check>,
) -> (StepStatus, String) {
    if automatic_entry(check) {
        if let Err(outcome) = prepare(io, check) {
            return outcome;
        }
    }
    let (status, mut detail) = super::execute_step(io, check);
    if !matches!(status, StepStatus::Success | StepStatus::Skipped)
        || !coordinated_exit(check)
        || matches!(
            (check, next),
            (Check::ClaimDaily { .. }, Some(Check::ClaimDaily { .. }))
        )
        || next.is_some_and(|next| !automatic_entry(next))
    {
        return (status, detail);
    }

    io.progress("正在核对返回大世界");
    match accounts::restore_flow_world(io, HANDOFF_TIMEOUT_SECONDS) {
        Ok(()) => {
            detail.push_str(" · 已核实返回大世界");
            (status, detail)
        }
        Err(error) => {
            detail.push_str(&format!(" · 后续任务已停止：{error}"));
            (StepStatus::Unknown, detail)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{fixtures::Screens, tests::line, tests::live_layout};
    use super::*;
    use serde_json::json;

    fn daily_fixture() -> Screens {
        let screen = Screens::default();
        screen.twice(live_layout(), true);
        screen.twice(live_layout(), true);
        screen
    }

    fn daily_task() -> Check {
        Check::ClaimDaily {
            sample_interval_ms: 700,
            auto_navigate: true,
            claim_goals: true,
            claim_milestones: true,
        }
    }

    fn world_frame() -> Vec<super::super::Line> {
        vec![
            line("UID 123456789", 0.91, 0.97),
            line("12000/12000", 0.50, 0.92),
        ]
    }

    fn terminal_frame() -> Vec<super::super::Line> {
        vec![
            line("终端", 0.12, 0.09),
            line("设置", 0.89, 0.91),
            line("邮件", 0.74, 0.39),
        ]
    }

    fn mail_frame(caption: &str) -> Vec<super::super::Line> {
        vec![
            line("邮件", 0.13, 0.08),
            line("邮件列表", 0.18, 0.18),
            line(caption, 0.78, 0.9),
        ]
    }

    fn mail_task() -> Check {
        Check::Benefits(Benefits::ClaimAllMail {
            sample_interval_ms: 700,
        })
    }

    fn material_task(id: &str, budget: u16, until_daily: bool) -> Check {
        Check::parse(
            id,
            &json!({
                "guideIndex": 1, "runs": 1, "waveplateLimit": budget, "untilDaily": until_daily
            }),
        )
        .unwrap()
    }

    fn no_material_rounds(page: &str) -> Vec<super::super::Line> {
        vec![
            line("索拉指南", 0.12, 0.07),
            line(page, 0.32, 0.16),
            line("材料目标", 0.44, 0.51),
            line("本周剩余领取次数0/3", 0.68, 0.51),
            line("前往", 0.91, 0.51),
        ]
    }

    #[test]
    fn handoff_verifies_world_and_yields_to_explicit_navigation_or_review() {
        let io = daily_fixture();
        io.twice(live_layout(), true);
        io.twice(world_frame(), false);
        let (status, detail) = execute_step(&io, &daily_task(), None);
        assert_eq!(status, StepStatus::Skipped, "{detail}");
        assert!(detail.contains("已核实返回大世界"));
        assert_eq!(&*io.actions.borrow(), &["key 27"]);

        for next in [
            Check::ReturnWorld { timeout_seconds: 8 },
            Check::InspectDaily {
                sample_interval_ms: 700,
                minimum_score: 0,
            },
            Check::ReviewRewards {
                sample_interval_ms: 700,
                require_explicit_status: true,
            },
            Check::ClaimDaily {
                sample_interval_ms: 700,
                auto_navigate: false,
                claim_goals: false,
                claim_milestones: true,
            },
            Check::WhimperingWastes {
                max_minutes: 5,
                first_combat: Default::default(),
                second_combat: Default::default(),
            },
        ] {
            let io = daily_fixture();
            let (status, detail) = execute_step(&io, &daily_task(), Some(&next));
            assert_eq!(status, StepStatus::Skipped, "{detail}");
            assert!(io.actions.borrow().is_empty());
        }
    }

    #[test]
    fn handoff_keeps_claim_receipt_if_return_cannot_be_verified() {
        let io = daily_fixture();
        io.twice(vec![line("是否退出挑战", 0.50, 0.52)], false);
        let (status, detail) = execute_step(&io, &daily_task(), None);
        assert_eq!(status, StepStatus::Unknown, "{detail}");
        assert!(detail.contains("均已领取"));
        assert!(io.actions.borrow().is_empty());
    }

    #[test]
    fn mail_materials_and_daily_run_in_order_with_verified_handoffs() {
        let io = Screens::default();
        for frame in [
            world_frame(), // Mail entry guard.
            world_frame(),
            terminal_frame(),
            mail_frame("一键领取"),
            mail_frame("附件已全部领取"),
            world_frame(), // Mail's verified close.
            world_frame(), // Mail's handoff.
            world_frame(), // Tacet entry guard.
            world_frame(),
            no_material_rounds("无音区"),
            no_material_rounds("无音区"),
            world_frame(),
            world_frame(), // Forgery entry guard.
            world_frame(),
            no_material_rounds("凝素领域"),
            no_material_rounds("凝素领域"),
            world_frame(),
        ] {
            io.twice(frame, false);
        }
        io.twice(world_frame(), false);
        io.twice(world_frame(), false);
        io.twice(live_layout(), true);
        io.twice(live_layout(), true);
        io.twice(world_frame(), false);

        let mail = mail_task();
        let tacet = material_task("tacet", 60, false);
        let forgery = material_task("forgery", 40, false);
        let daily = daily_task();
        for (check, next, expected) in [
            (&mail, Some(&tacet), StepStatus::Success),
            (&tacet, Some(&forgery), StepStatus::Skipped),
            (&forgery, Some(&daily), StepStatus::Skipped),
            (&daily, None, StepStatus::Skipped),
        ] {
            let (status, detail) = execute_step(&io, check, next);
            assert_eq!(status, expected, "{detail}");
            assert!(detail.contains("已核实返回大世界"), "{detail}");
        }
        assert_eq!(
            *io.actions.borrow(),
            [
                "key 27",
                "click 0.74 0.39",
                "click 0.78 0.9",
                "key 27",
                "key 113",
                "key 27",
                "key 113",
                "key 27",
                "key 113",
                "key 27"
            ]
        );
        assert!(io.frames.borrow().is_empty());
    }

    #[test]
    fn daily_material_skip_releases_the_guide_for_mail_and_legacy_stays_on_the_page() {
        let io = Screens::default();
        let tacet = material_task("tacet", 60, true);
        let mail = mail_task();
        for _ in 0..3 {
            io.twice(live_layout(), true);
        }
        io.twice(world_frame(), false);
        io.twice(world_frame(), false);
        io.twice(world_frame(), false);
        io.twice(terminal_frame(), false);
        io.twice(mail_frame("附件已全部领取"), false);
        io.twice(world_frame(), false);
        io.twice(world_frame(), false);

        let (status, detail) = execute_step(&io, &tacet, Some(&mail));
        assert_eq!(status, StepStatus::Skipped, "{detail}");
        assert!(detail.contains("活跃度") && detail.contains("已核实返回大世界"));
        let (status, detail) = execute_step(&io, &mail, None);
        assert_eq!(status, StepStatus::Skipped, "{detail}");
        assert_eq!(
            *io.actions.borrow(),
            ["key 27", "key 27", "click 0.74 0.39", "key 27"]
        );

        let legacy = Screens::default();
        legacy.twice(live_layout(), true);
        assert_eq!(
            super::super::execute_step(&legacy, &tacet).0,
            StepStatus::Skipped
        );
        assert!(legacy.actions.borrow().is_empty());
    }

    #[test]
    fn uses_an_already_open_terminal_without_toggling_and_does_not_replay_missing_receipts() {
        let io = Screens::default();
        io.twice(terminal_frame(), false);
        io.twice(terminal_frame(), false);
        io.twice(mail_frame("一键领取"), false);
        for _ in 0..4 {
            io.twice(mail_frame("一键领取"), false);
        }
        let (status, detail) = execute_step(&io, &mail_task(), Some(&daily_task()));
        assert_eq!(status, StepStatus::Unknown, "{detail}");
        assert_eq!(*io.actions.borrow(), ["click 0.74 0.39", "click 0.78 0.9"]);
    }

    #[test]
    fn prepares_from_known_terminal_but_does_not_close_an_unverified_prompt_or_challenge() {
        let io = Screens::default();
        io.twice(terminal_frame(), false);
        io.twice(terminal_frame(), false);
        io.twice(world_frame(), false);
        io.twice(world_frame(), false);
        io.twice(live_layout(), true);
        let (status, detail) = execute_step(&io, &daily_task(), Some(&daily_task()));
        assert_eq!(status, StepStatus::Skipped, "{detail}");
        assert_eq!(*io.actions.borrow(), ["key 27", "key 113"]);

        let mut prompt = world_frame();
        prompt.push(line("是否放弃本次挑战", 0.5, 0.50));
        let mut challenge = world_frame();
        challenge.push(line("挑战中", 0.23, 0.34));
        for (first, last) in [(world_frame(), prompt), (challenge.clone(), challenge)] {
            let io = Screens::default();
            io.frames
                .borrow_mut()
                .extend([(first, [false; 5]), (last, [false; 5])]);
            let (status, detail) = execute_step(&io, &daily_task(), None);
            assert_eq!(status, StepStatus::Failed, "{detail}");
            assert!(io.actions.borrow().is_empty());
        }
    }
}
