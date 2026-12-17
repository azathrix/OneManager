use super::{
    assist, compact, has, no_charge, route_target, same, target_in_view, Control, Duration, Farm,
    Instant, Line, Pair, Point,
};
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Deserialize)]
struct Route {
    page: String,
    target: String,
    limit: u64,
}

fn lookup(page: &str, name: &str) -> Option<&'static Route> {
    static ROUTES: LazyLock<Vec<Route>> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../routes.json")).expect("内置声骸路线清单无效")
    });
    ROUTES
        .iter()
        .find(|r| r.page == page && r.target == name.trim())
}

pub(super) fn validate(farm: &Farm) -> Result<(), String> {
    let valid = match farm {
        Farm::Boss {
            travel_mode,
            boss,
            boss_level,
            approach_target: true,
            ..
        } => *boss_level == 0 && lookup(travel_mode, boss).is_some(),
        Farm::NightmareNest {
            nest_names,
            approach_target: true,
            ..
        } => nest_names
            .split([',', '，'])
            .all(|n| lookup("梦魇巢穴", n).is_some()),
        _ => true,
    };
    valid
        .then_some(())
        .ok_or_else(|| "自动接近仅支持路线清单中的入口和目标，请关闭指定等级。".into())
}

#[derive(Default)]
pub(super) struct Approach {
    travel: bool,
    last: Option<(u16, Point)>,
    started: Option<Instant>,
    pulses: u8,
    arrived: bool,
}

pub(super) fn cleared(text: &str) -> bool {
    let count = |label| {
        let raw = text.strip_prefix(label)?.trim_start_matches([':', '：']);
        super::quantity(raw)
    };
    count("剩余残象").is_some_and(|(left, _)| left == 0)
        || count("已击败残象").is_some_and(|(done, total)| done == total)
}

// Only use a single centered range marker belonging to the selected destination.
// A health fraction, unrelated quest range or an off-axis label cannot steer movement.
fn marker(lines: &[Line], target: &str) -> Option<(u16, Point)> {
    let mut labels = lines.iter().filter(|line| {
        let label = compact(line);
        (label == target || route_target(&label) == Some(target))
            && (0.42..=0.58).contains(&line.x)
            && (0.18..=0.74).contains(&line.y)
    });
    let label = labels.next()?;
    if labels.next().is_some() {
        return None;
    }
    let mut ranges = lines.iter().filter_map(|line| {
        let raw = compact(line);
        let number = raw.strip_suffix(['m', 'M', '米'])?;
        if !number.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some((number.parse::<u16>().ok()?, (line.x, line.y)))
    });
    let (distance, p) = ranges.next()?;
    (ranges.next().is_none()
        && (0.46..=0.54).contains(&p.0)
        && (p.0 - label.x).abs() < 0.055
        && (p.1 - label.y).abs() < 0.10
        && (1..=60).contains(&distance))
    .then_some((distance, p))
}

impl Approach {
    pub(super) fn check(&mut self, pair: &Pair, target: &str) -> Result<(), String> {
        if !pair.both(no_charge) {
            return Err("声骸路线出现消耗提示，已停止。".into());
        }
        if pair.both(|v| target_in_view(v, target)) && pair.button(&["快速旅行", "传送"]).is_some()
        {
            if self.started.is_some() {
                return Err("移动后意外返回传送页面。".into());
            }
            self.travel = true;
        }
        if self.travel
            && pair.both(assist::play_hud)
            && pair.both(|v| target_in_view(v, target))
            && pair
                .target(|v| super::f_prompt(v, &["进入巢穴", "开启挑战", "开始挑战"]))
                .is_some()
        {
            self.arrived = true;
        }
        Ok(())
    }

    pub(super) fn advance(
        &mut self,
        io: &impl Control,
        page: &str,
        target: &str,
        pair: &Pair,
        deadline: Instant,
    ) -> Result<bool, String> {
        if !self.travel || self.arrived {
            return Ok(false);
        }
        if !pair.both(assist::play_hud) {
            if self.started.is_some() {
                return Err("接近时大世界画面消失，已停止。".into());
            }
            return Ok(false);
        }
        let route = lookup(page, target).ok_or("没有对应的接近路线。")?;
        if !pair.both(|v| {
            no_charge(v)
                && super::safe(v)
                && !has(
                    v,
                    &[
                        "Lv.",
                        "退出",
                        "挑战失败",
                        "奖励",
                        "吸收",
                        "地图",
                        "传送",
                        "确认",
                        "战斗",
                    ],
                )
                && !v.iter().any(|l| compact(l).starts_with('F'))
        }) {
            return Err("接近时出现其他交互、战斗或弹窗，已停止。".into());
        }
        let (distance, point) = marker(&pair.0, target)
            .zip(marker(&pair.1, target))
            .filter(|((a, p), (b, q))| a == b && same(*p, *q))
            .map(|(_, latest)| latest)
            .ok_or("未连续确认居中的同名目标和距离，已停止移动。")?;
        if self.last.is_some_and(|(prev, pos)| {
            distance >= prev || prev - distance > 8 || (pos.0 - point.0).abs() > 0.045
        }) {
            return Err("距离未缩短或目标偏移，已停止移动。".into());
        }
        if distance <= 2 {
            self.arrived = true;
            return Ok(false);
        }
        let now = Instant::now();
        let start = *self.started.get_or_insert(now);
        let until = now + Duration::from_millis(if distance > 6 { 450 } else { 220 });
        if until >= deadline.min(start + Duration::from_secs(route.limit)) || self.pulses >= 12 {
            return Err("已到接近时限或步数上限，未继续前进。".into());
        }
        io.progress(&format!("正在接近「{target}」，剩余 {distance} 米。"));
        io.walk_forward(until)?;
        self.pulses += 1;
        self.last = Some((distance, point));
        io.wait(250)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{FarmCombat, StepStatus};
    use super::*;
    use crate::plugins::wuthering::{fixtures::Screens, tests::line};

    const NEST: &str = "三王峰梦魇聚落";
    const BOSS: &str = "无冠者";

    fn task(target: &str) -> Farm {
        if target == NEST {
            Farm::NightmareNest {
                all_nests: false,
                nest_names: target.into(),
                approach_target: true,
                first_echo_only: true,
                use_liberation: false,
                combat: FarmCombat::default(),
            }
        } else {
            Farm::Boss {
                boss: target.into(),
                travel_mode: "讨伐强敌".into(),
                approach_target: true,
                guide_index: 9,
                boss_level: 0,
                runs: 1,
                respawn_seconds: 0,
                pick_up_echoes: true,
                use_liberation: false,
                combat: FarmCombat::default(),
            }
        }
    }

    fn hud(name: &str, prompt: &str) -> Vec<Line> {
        let mut frame = vec![line("UID", 0.9, 0.97), line("12000/12000", 0.5, 0.94)];
        if name.starts_with("Lv.") {
            frame.push(line(name, 0.49, 0.08));
        } else {
            frame.push(line(name, 0.5, 0.35));
        }
        if !prompt.is_empty() {
            frame.push(line(
                prompt,
                if prompt.ends_with('m') { 0.5 } else { 0.62 },
                0.41,
            ));
        }
        frame
    }

    fn travel(io: &Screens, target: &str) {
        let page = if target == NEST {
            "梦魇祓除"
        } else {
            "讨伐强敌"
        };
        io.twice(
            vec![
                line(page, 0.3, 0.13),
                line(target, 0.46, 0.60),
                line("前往", 0.9, 0.60),
            ],
            false,
        );
        io.twice(
            vec![
                line(&format!("传送至：{target}"), 0.45, 0.3),
                line("快速旅行", 0.82, 0.86),
            ],
            false,
        );
        io.twice(
            vec![
                line(&format!("确认传送至：{target}"), 0.45, 0.3),
                line("确认传送", 0.62, 0.68),
            ],
            false,
        );
    }

    #[test]
    fn only_labeled_nest_counts_allow_completion() {
        for total in [24, 36, 41, 48] {
            assert!(cleared(&format!("已击败残象：{total}/{total}")));
            assert!(cleared(&format!("剩余残象0/{total}")));
            assert!(!cleared(&format!("已击败残象0/{total}")));
            assert!(!cleared(&format!("剩余残象：{total}/{total}")));
        }
        assert!(!cleared("0/24"));
        assert!(!cleared("剩余残象0/0"));
    }

    #[test]
    fn selected_routes_travel_approach_fight_absorb_once_and_return() {
        for target in [NEST, BOSS] {
            let io = Screens::default();
            travel(&io, target);
            io.twice(hud(target, "9m"), false);
            io.twice(hud(target, "6m"), false);
            if target == NEST {
                io.twice(hud(target, "F：进入巢穴"), false);
                io.twice(hud("Lv.90 巢穴残象", ""), false);
            } else {
                io.twice(hud("Lv.90 无冠者", ""), false);
            }
            io.twice(hud(target, "F：吸收"), false);
            io.twice(hud(target, "获得声骸"), false);
            let (status, report) = task(target).outcome(&io);
            assert_eq!(status, StepStatus::Success, "{report}");
            assert!(report.contains("吸收 1 次"), "{report}");
            assert!(io.frames.borrow().is_empty());
            let actions = io.actions.borrow();
            assert_eq!(actions.iter().filter(|a| *a == "walk").count(), 2);
            assert_eq!(
                actions.iter().filter(|a| *a == "key 70").count(),
                if target == NEST { 2 } else { 1 }
            );
            assert_eq!(actions.last().unwrap(), "key 70");
        }
    }

    #[test]
    fn no_further_input_on_wrong_target_stall_ambiguous_marker_or_cost() {
        let mut ambiguous = hud(BOSS, "6m");
        ambiguous.push(line("23m", 0.8, 0.4));
        let mut off_axis = hud(BOSS, "6m");
        off_axis.last_mut().unwrap().x = 0.6;
        for frame in [
            hud(BOSS, "9m"),
            hud(BOSS, "12m"),
            hud("其他首领", "6m"),
            ambiguous,
            off_axis,
            hud(BOSS, "消耗周本次数"),
            hud(BOSS, "F：领取奖励"),
        ] {
            let io = Screens::default();
            travel(&io, BOSS);
            io.twice(hud(BOSS, "9m"), false);
            io.twice(frame, false);
            let (status, report) = task(BOSS).outcome(&io);
            assert_eq!(status, StepStatus::Failed, "{report}");
            assert!(!report.contains("画面不足"), "{report}");
            assert_eq!(
                *io.actions.borrow(),
                [
                    "click 0.9 0.6",
                    "click 0.82 0.86",
                    "click 0.62 0.68",
                    "walk"
                ]
            );
        }
    }

    #[test]
    fn no_unlisted_movement_no_walking_before_travel_or_after_timeout() {
        assert!(task("未知首领").validate().is_err());
        let legacy:Farm=serde_json::from_value(serde_json::json!({
            "taskId":"nightmare-nest","params":{"nestNames":"其他巢穴","firstEchoOnly":false,"useLiberation":false}
        })).unwrap();
        legacy.validate().unwrap();
        assert!(matches!(
            legacy,
            Farm::NightmareNest {
                approach_target: false,
                ..
            }
        ));
        let io = Screens::default();
        io.twice(hud(BOSS, "8m"), false);
        let p = Pair::read(&io).unwrap();
        let mut route = Approach::default();
        assert!(!route
            .advance(&io, "讨伐强敌", BOSS, &p, Instant::now())
            .unwrap());
        route.travel = true;
        assert!(route
            .advance(&io, "讨伐强敌", BOSS, &p, Instant::now())
            .is_err());
        route.pulses = 12;
        assert!(route
            .advance(
                &io,
                "讨伐强敌",
                BOSS,
                &p,
                Instant::now() + Duration::from_secs(5)
            )
            .is_err());
        assert!(io.actions.borrow().is_empty());
    }

    #[test]
    fn split_f_key_between_reward_and_echo_never_selects_either() {
        let mut frame = hud(BOSS, "");
        for (name, x, width) in [
            ("F", 0.55, 0.02),
            ("领取奖励", 0.62, 0.08),
            ("吸收", 0.73, 0.06),
        ] {
            let mut item = line(name, x, 0.5);
            item.width = width;
            frame.push(item);
        }
        assert!(super::super::f_prompt(&frame, &["吸收"]).is_none());
        assert!(super::super::f_prompt(&frame, &["领取奖励"]).is_none());
        frame.pop();
        assert!(super::super::f_prompt(&frame, &["领取奖励"]).is_some());
    }

    #[test]
    fn no_second_absorption_when_the_first_receipt_is_ambiguous() {
        let io = Screens::default();
        travel(&io, BOSS);
        io.twice(hud("Lv.90 无冠者", ""), false);
        io.twice(hud(BOSS, "F：吸收"), false);
        io.twice(hud(BOSS, "F：吸收"), false);
        let (status, report) = task(BOSS).outcome(&io);
        assert_eq!(status, StepStatus::Unknown, "{report}");
        assert_eq!(
            io.actions
                .borrow()
                .iter()
                .filter(|a| *a == "key 70")
                .count(),
            1
        );
    }

    #[test]
    fn ordered_nests_skip_finished_rows_and_stop_after_the_first_receipt() {
        let io = Screens::default();
        let list = vec![
            line("梦魇祓除", 0.3, 0.13),
            line("已清理聚落", 0.46, 0.3),
            line("剩余残象：0/24", 0.71, 0.3),
            line(NEST, 0.46, 0.6),
            line("前往", 0.9, 0.6),
        ];
        io.twice(list.clone(), false);
        io.twice(list, false);
        io.twice(hud(NEST, "F：进入巢穴"), false);
        io.twice(hud("Lv.90 巢穴残象", ""), false);
        io.twice(hud(NEST, "F：吸收"), false);
        io.twice(hud(NEST, "获得声骸"), false);
        let plan = Farm::NightmareNest {
            all_nests: false,
            nest_names: format!("已清理聚落，{NEST}，下一处聚落"),
            approach_target: false,
            first_echo_only: true,
            use_liberation: false,
            combat: FarmCombat::default(),
        };
        let (status, report) = plan.outcome(&io);
        assert_eq!(status, StepStatus::Success, "{report}");
        assert!(report.contains("跳过 1 处") && report.contains("吸收 1 次"));
        assert!(io.frames.borrow().is_empty());
        assert_eq!(io.actions.borrow()[0], "click 0.9 0.6");
    }

    #[test]
    fn failed_boss_reenters_only_twice_and_never_collects_weekly_rewards() {
        let io = Screens::default();
        for _ in 0..3 {
            travel(&io, BOSS);
            io.twice(hud("Lv.90 无冠者", ""), false);
            io.twice(
                vec![line("挑战失败", 0.44, 0.22), line("退出挑战", 0.4, 0.9)],
                false,
            );
        }
        let (status, report) = task(BOSS).outcome(&io);
        assert_eq!(status, StepStatus::Failed);
        assert!(report.contains("无法安全恢复"), "{report}");
        assert_eq!(
            io.actions
                .borrow()
                .iter()
                .filter(|a| *a == "click 0.4 0.9")
                .count(),
            2
        );
        assert!(io.frames.borrow().is_empty());
    }
}
