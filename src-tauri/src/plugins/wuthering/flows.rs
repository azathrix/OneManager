use super::{accounts, Check, Control, StepStatus};

const HANDOFF_TIMEOUT_SECONDS: u64 = 20;

pub(super) fn execute_step(
    io: &impl Control,
    check: &Check,
    next: Option<&Check>,
) -> (StepStatus, String) {
    let (status, mut detail) = super::execute_step(io, check);
    if !matches!(status, StepStatus::Success | StepStatus::Skipped)
        || !matches!(check, Check::ClaimDaily { .. } | Check::Benefits(_))
        || matches!(
            (check, next),
            (Check::ClaimDaily { .. }, Some(Check::ClaimDaily { .. }))
        )
        || matches!(
            next,
            Some(
                Check::ReturnWorld { .. }
                    | Check::ReviewRewards { .. }
                    | Check::InspectDaily { .. }
                    | Check::ClaimDaily {
                        auto_navigate: false,
                        ..
                    }
                    | Check::ProbeWindow {
                        require_daily_page: true
                    }
            )
        )
    {
        return (status, detail);
    }

    io.progress("正在核对返回大世界");
    match accounts::restore_world(io, None, HANDOFF_TIMEOUT_SECONDS) {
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

    fn daily_fixture() -> Screens {
        let screen = Screens::default();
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
}
