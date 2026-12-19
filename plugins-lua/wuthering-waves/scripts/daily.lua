-- 鸣潮核心任务模块：只读检查画面、自动登录进大世界、领取日常活跃度奖励、返回大世界。

local base = require("base")
local ui = require("ui")

local M = {}

local function check_danger(lines)
  local danger = ui.detect_danger_prompt(lines)
  if danger ~= nil then
    error("检测到确认或消耗提示（" .. tostring(danger) .. "），为防误触已立即停止。")
  end
end

local function select_next_claim_target(activity, claim_tasks, claim_milestones)
  if not activity then
    return nil, nil
  end
  if (claim_tasks or claim_milestones) and #activity.all_claim_buttons > 0 then
    return activity.all_claim_buttons[1], "全部领取"
  end
  if claim_tasks and #activity.task_claim_buttons > 0 then
    return activity.task_claim_buttons[1], "日常任务奖励"
  end
  if claim_milestones and #activity.milestone_claim_buttons > 0 then
    return activity.milestone_claim_buttons[1], "活跃度里程碑奖励"
  end
  return nil, nil
end

local function count_enabled_claimables(activity, claim_tasks, claim_milestones)
  if not activity then
    return 0
  end
  local count = 0
  if claim_tasks or claim_milestones then
    count = count + #activity.all_claim_buttons
  end
  if claim_tasks then
    count = count + #activity.task_claim_buttons
  end
  if claim_milestones then
    count = count + #activity.milestone_claim_buttons
  end
  return count
end

--- 任务 1：只读检查画面（绝不调用任何 om.input.*）。
function M.run_check_window(step_id, _params)
  local summary = ""
  om.task.step(step_id, function()
    local ready = om.window.ensure_ready()
    om.task.watch("capture_backend", ready.capture_backend, "采集后端")
    om.task.watch("input_backend", ready.input_backend, "输入后端")
    om.task.watch("can_input", ready.can_input, "后台输入可用")

    local snap = ui.capture_and_inspect()
    om.task.watch("scene", snap.scene, "当前画面")
    om.task.watch("in_team_badges", snap.in_team_badges or 0, "大世界队标命中")
    om.task.watch("in_realm", snap.in_realm == true, "位于副本内")
    om.task.watch("has_pick_up_f", snap.has_pick_up_f == true, "命中F交互键")
    if type(snap.badge_scores) == "table" then
      for name, score in pairs(snap.badge_scores) do
        om.task.log("debug", string.format("模板命中 %s：score=%.3f", name, tonumber(score) or 0))
      end
    end
    if type(snap.lines) == "table" then
      local texts = {}
      for i = 1, math.min(#snap.lines, 12) do
        texts[#texts + 1] = tostring(snap.lines[i].text or "")
      end
      om.task.log("debug", "OCR 行数=" .. tostring(#snap.lines) .. "：" .. table.concat(texts, " | "))
    end

    if snap.activity ~= nil then
      om.task.watch("activity", snap.activity.score or -1, "当前活跃度")
      om.task.watch("claimable", snap.activity.claimable_count, "可领数量")
      om.task.watch("claimed", snap.activity.claimed_count, "已领数量")
      summary = string.format(
        "只读检查完成：场景=%s，活跃度=%s，可领=%d，已领=%d",
        snap.scene,
        tostring(snap.activity.score or "未知"),
        snap.activity.claimable_count,
        snap.activity.claimed_count
      )
    else
      om.task.watch("activity", "未在活跃度页", "当前活跃度")
      summary = string.format("只读检查完成：场景=%s（窗口 %dx%d）", snap.scene, ready.width, ready.height)
    end
    om.task.log("info", summary)
  end)

  return {
    success = true,
    message = summary,
  }
end

--- 任务 2：自动登录进大世界（等待加载、处理隐私协议与登录界面、关闭月卡弹窗，直到进入大世界）。
function M.run_auto_login(step_id, _params)
  local cfg = base.read_settings()
  local summary = ""

  om.task.step(step_id, function()
    local ready = om.window.ensure_ready()
    om.task.watch("capture_backend", ready.capture_backend, "采集后端")
    om.task.watch("input_backend", ready.input_backend, "输入后端")
    base.require_input_ready(ready)

    base.ensure_main({ esc = true }, cfg)
    M.leave_realm_after_login(cfg)
    summary = "已自动登录并进入大世界"
    om.task.log("info", summary)
  end)

  return {
    success = true,
    message = summary,
  }
end

--- 1:1 参考 OK-WW DailyTask.leave_realm_after_login：登录后若停留在副本内先安全退回大世界（含残留确认弹窗与轮询等待）。
function M.leave_realm_after_login(cfg)
  cfg = cfg or base.read_settings()
  local fast = (tonumber(cfg.step_timeout_ms) or 12000) < 5000
  local max_checks = fast and 1 or 4
  for _ = 1, max_checks do
    om.task.check_cancelled()
    local snap = ui.capture_and_inspect()
    if snap.in_realm or snap.scene == "realm_exit_dialog" then
      om.task.log("info", "登录后检测到位于副本内，先安全退出返回大世界")
      base.ensure_main({ esc = true, allow_in_realm = false }, cfg)
      return true
    end
    if base.in_team_and_world(snap) then
      return false
    end
    if ui.detect_danger_prompt(snap.lines) == nil then
      local confirm_btn = ui.find_text(snap.lines, { "确认", "确定", "確認" }, true)
      if confirm_btn ~= nil then
        om.input.click_box(confirm_btn)
      end
    end
    if fast then break end
    om.task.sleep(math.min(cfg.sample_interval_ms or 500, 600))
  end
  return false
end

--- 活跃度不足 100 时可选开背包声骸箱补日常活跃度（参考 OK-WW DailyTask.complete_daily_with_echo_box，严格防危险弹窗）。
local function try_open_echo_box_for_daily(cfg)
  local bag_key = cfg.bag_key or "B"
  om.task.log("info", "活跃度不足 100，按 " .. bag_key .. " 打开背包尝试使用 1 个声骸箱补活跃度")
  base.ensure_main({ esc = true }, cfg)
  om.input.key_press(bag_key, 80)
  om.task.sleep(cfg.step_timeout_ms < 5000 and cfg.sample_interval_ms or 1000)
  local snap = ui.capture_and_inspect()
  if ui.detect_danger_prompt(snap.lines) ~= nil then
    om.task.log("warn", "背包界面检测到敏感提示词，放弃开声骸箱")
    return false
  end
  local box_btn = ui.find_text(snap.lines, { "声骸箱", "聲骸箱", "未识别声骸", "声骸补给" }, false)
  if box_btn == nil then
    om.task.log("info", "背包当前页未识别到声骸箱，跳过补活跃度")
    base.ensure_main({ esc = true }, cfg)
    return false
  end
  om.input.click_box(box_btn)
  om.task.sleep(cfg.step_timeout_ms < 5000 and cfg.sample_interval_ms or 600)
  local s2 = ui.capture_and_inspect()
  if ui.detect_danger_prompt(s2.lines) ~= nil then
    return false
  end
  local use_btn = ui.find_text(s2.lines, { "使用", "开启", "開啟" }, true)
  if use_btn ~= nil then
    om.input.click_box(use_btn)
    om.task.sleep(cfg.step_timeout_ms < 5000 and cfg.sample_interval_ms or 900)
    ui.dismiss_reward_popup(cfg.back_key, {
      timeout_ms = cfg.step_timeout_ms,
      interval_ms = cfg.sample_interval_ms,
    })
    base.ensure_main({ esc = true }, cfg)
    om.task.log("info", "已开启 1 个声骸箱补活跃度")
    return true
  end
  base.ensure_main({ esc = true }, cfg)
  return false
end

--- 任务 3：领取日常活跃度奖励。
function M.run_claim_daily(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local claim_tasks = params.claimTasks ~= false
  local claim_milestones = params.claimMilestones ~= false
  local return_to_world = params.returnToWorld ~= false
  local use_echo_box_fallback = params.useEchoBoxFallback == true

  om.task.step_begin(step_id, "检查窗口并进入活跃度页")

  local ok, outcome = pcall(function()
    local ready = om.window.ensure_ready()
    om.task.watch("capture_backend", ready.capture_backend, "采集后端")
    om.task.watch("input_backend", ready.input_backend, "输入后端")
    base.require_input_ready(ready)

    -- 1. 登录后若停留在副本内先退本，再通过底座进入索拉指南「活跃度」页。
    M.leave_realm_after_login(cfg)
    local snap = base.open_f2_book("activity", cfg)
    check_danger(snap.lines)

    if snap.scene ~= "daily_activity" then
      error("当前页面不是日常活跃度页（识别结果：" .. tostring(snap.scene) .. "）。")
    end

    -- 2. 双帧确认活跃度与按钮状态。
    local first_act = snap.activity or ui.parse_activity(snap.lines)
    om.task.sleep(cfg.sample_interval_ms)
    local verify_snap = ui.capture_and_inspect()
    check_danger(verify_snap.lines)
    if verify_snap.scene ~= "daily_activity" then
      error("活跃度页画面不稳定，已停止领奖。")
    end
    local act = verify_snap.activity or ui.parse_activity(verify_snap.lines)
    if first_act.score ~= act.score then
      om.task.log("warn", "相邻两帧活跃度读数变化，采用最新读数继续复核")
    end

    om.task.watch("activity", act.score or -1, "当前活跃度")
    om.task.watch("claimable", count_enabled_claimables(act, claim_tasks, claim_milestones), "可领数量")

    -- 3. 无文字可领项时，若开启里程碑领取且活跃度 >= 20（实机底部常为图标宝箱），兜底点击右下角一键领取位 (0.930, 0.882) 复核。
    local initial_target = select_next_claim_target(act, claim_tasks, claim_milestones)
    if initial_target == nil and claim_milestones and (act.score or 0) >= 20 and (tonumber(cfg.step_timeout_ms) or 12000) >= 5000 then
      om.task.progress("复核右下角活跃度里程碑宝箱")
      om.input.click(0.930, 0.882)
      om.task.sleep(math.min(cfg.sample_interval_ms or 500, 700))
      local m_snap = ui.capture_and_inspect()
      if m_snap.scene == "reward_popup" then
        ui.dismiss_reward_popup(cfg.back_key, {
          timeout_ms = cfg.step_timeout_ms,
          interval_ms = cfg.sample_interval_ms,
        })
        om.task.sleep(cfg.sample_interval_ms or 500)
        verify_snap = ui.capture_and_inspect()
        act = verify_snap.activity or ui.parse_activity(verify_snap.lines)
        if return_to_world then
          base.ensure_main({ esc = true }, cfg)
        end
        return {
          status = "success",
          message = string.format("已领取底部活跃度里程碑宝箱（活跃度=%s）", tostring(act.score or "未知")),
        }
      end
    end
    if initial_target == nil then
      if use_echo_box_fallback and (act.score or 0) < 100 then
        try_open_echo_box_for_daily(cfg)
      end
      if return_to_world and (tonumber(cfg.step_timeout_ms) or 12000) >= 5000 then
        local ok_ret, ret_err = pcall(base.ensure_main, { esc = true }, cfg)
        if not ok_ret then
          om.task.log("warn", "跳过领奖后返回大世界未确认：" .. tostring(ret_err))
        end
      end
      local reason = string.format(
        "当前无可领取项（活跃度=%s，已领=%d），已跳过",
        tostring(act.score or "未知"),
        act.claimed_count
      )
      om.task.log("info", reason)
      return {
        status = "skipped",
        message = reason,
      }
    end

    -- 4. 逐项领取并核对回执。
    local claimed_actions = 0
    for _round = 1, 8 do
      om.task.check_cancelled()
      local btn, label = select_next_claim_target(act, claim_tasks, claim_milestones)
      if btn == nil then
        break
      end

      local before_score = act.score or 0
      local before_claimable = count_enabled_claimables(act, claim_tasks, claim_milestones)
      local before_claimed = act.claimed_count

      om.task.progress("点击领取：" .. label)
      om.task.log("info", string.format("点击「%s」（当前活跃度=%s，可领=%d）", btn.text, tostring(act.score or "未知"), before_claimable))
      om.input.click_box(btn)

      -- 等待领奖回执（出现获得物品弹窗，或活跃度页按钮/数值变化）。
      local got_receipt, receipt_info = om.task.wait_until(function()
        local cur = ui.capture_and_inspect()
        if cur.scene == "reward_popup" then
          return { kind = "popup", snap = cur }
        end
        if cur.scene == "daily_activity" and cur.activity ~= nil then
          local after_score = cur.activity.score or 0
          local after_claimable = count_enabled_claimables(cur.activity, claim_tasks, claim_milestones)
          local after_claimed = cur.activity.claimed_count
          if after_score > before_score or after_claimed > before_claimed or after_claimable < before_claimable then
            return { kind = "state_changed", snap = cur }
          end
        end
        return false
      end, {
        timeout_ms = cfg.step_timeout_ms,
        interval_ms = cfg.sample_interval_ms,
        stable_frames = 1,
      })

      if not got_receipt or type(receipt_info) ~= "table" then
        return {
          status = "unknown",
          message = "已点击领取但未能核实领奖回执，为避免重复操作已停止",
        }
      end

      claimed_actions = claimed_actions + 1

      if receipt_info.kind == "popup" then
        om.task.log("info", "检测到领奖弹窗回执，关闭弹窗后复核状态")
        local dismissed = ui.dismiss_reward_popup(cfg.back_key, {
          timeout_ms = cfg.step_timeout_ms,
          interval_ms = cfg.sample_interval_ms,
        })
        if not dismissed then
          return {
            status = "unknown",
            message = "已收到领奖弹窗但未能关闭确认后续状态，为避免重复操作已停止",
          }
        end
        local settled, after_snap = ui.read_stable_scene({
          timeout_ms = cfg.step_timeout_ms,
          interval_ms = cfg.sample_interval_ms,
          stable_frames = 1,
          expected_scenes = { "daily_activity" },
        })
        if not settled or after_snap.activity == nil then
          return {
            status = "unknown",
            message = "关闭领奖弹窗后未能确认活跃度页状态，为避免重复操作已停止",
          }
        end
        check_danger(after_snap.lines)
        act = after_snap.activity
      else
        check_danger(receipt_info.snap.lines)
        act = receipt_info.snap.activity
      end

      om.task.watch("activity", act.score or -1, "当前活跃度")
      om.task.watch("claimable", count_enabled_claimables(act, claim_tasks, claim_milestones), "可领数量")
    end

    -- 5. 领奖完成后按需通过底座返回大世界。
    local world_note = ""
    if return_to_world then
      om.task.progress("返回大世界")
      base.ensure_main({ esc = true, max_esc_attempts = 5 }, cfg)
      world_note = "，已返回大世界"
    end

    return {
      status = "success",
      message = string.format(
        "日常领奖完成：共领取 %d 次（活跃度=%s）%s",
        claimed_actions,
        tostring(act.score or "未知"),
        world_note
      ),
    }
  end)

  if not ok then
    if om.error_kind(outcome) == "cancelled" then
      om.task.step_end(step_id, "cancelled", "任务已取消")
      error(outcome)
    end
    local msg = tostring(outcome)
    om.task.step_end(step_id, "failed", msg)
    error(outcome)
  end

  if outcome.status == "unknown" then
    om.task.mark_unknown(outcome.message)
    return {
      success = false,
      retryable = false,
      message = outcome.message,
    }
  end

  if outcome.status == "skipped" then
    om.task.step_end(step_id, "skipped", outcome.message)
    return {
      success = true,
      message = outcome.message,
    }
  end

  om.task.step_end(step_id, "success", outcome.message)
  return {
    success = true,
    message = outcome.message,
  }
end

--- 任务 4：返回大世界。
function M.run_return_world(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local max_attempts = base.clamp_int(params.maxAttempts, 5, 1, 10)
  local summary = ""

  om.task.step(step_id, function()
    local ready = om.window.ensure_ready()
    base.require_input_ready(ready)
    base.ensure_main({ esc = true, max_esc_attempts = max_attempts }, cfg)
    summary = "已返回大世界"
    om.task.log("info", summary)
  end)

  return {
    success = true,
    message = summary,
  }
end

return M
