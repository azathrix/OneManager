-- 鸣潮核心任务模块：只读检查画面、领取日常活跃度奖励、返回大世界。

local ui = require("ui")

local M = {}

local function clamp_int(value, fallback, min_val, max_val)
  local n = tonumber(value)
  if n == nil then
    n = fallback
  end
  n = math.floor(n)
  if min_val ~= nil and n < min_val then
    n = min_val
  end
  if max_val ~= nil and n > max_val then
    n = max_val
  end
  return n
end

local function read_settings()
  local s = om.task.settings()
  if type(s) ~= "table" then
    s = {}
  end
  return {
    sample_interval_ms = clamp_int(s.sampleIntervalMs, 500, 10, 3000),
    guide_key = (type(s.guideKey) == "string" and s.guideKey ~= "") and s.guideKey or "F2",
    back_key = (type(s.backKey) == "string" and s.backKey ~= "") and s.backKey or "ESC",
    step_timeout_ms = clamp_int(s.stepTimeoutMs, 12000, 100, 60000),
  }
end

local function require_input_ready(ready)
  if not ready or ready.can_input ~= true then
    error("当前游戏窗口不可发送后台输入，请检查权限（勿以更高权限运行游戏）或在游戏设置中切换输入方式。")
  end
end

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

--- 返回大世界内部实现（供 return-world 任务与 claim-daily 收尾共用）。
local function execute_return_world(max_attempts, cfg)
  local attempts = clamp_int(max_attempts, 5, 1, 10)
  for attempt = 1, attempts do
    om.task.check_cancelled()
    local snap = ui.capture_and_inspect()
    om.task.watch("scene", snap.scene, "当前画面")
    if type(snap.lines) == "table" then
      local texts = {}
      for i = 1, math.min(#snap.lines, 12) do
        texts[#texts + 1] = tostring(snap.lines[i].text or "")
      end
      om.task.log("debug", "OCR 行数=" .. tostring(#snap.lines) .. "：" .. table.concat(texts, " | "))
    end

    if snap.scene == "world" then
      local stable = ui.read_stable_scene({
        timeout_ms = math.max(cfg.sample_interval_ms * 4, 200),
        interval_ms = cfg.sample_interval_ms,
        stable_frames = 2,
        expected_scenes = { "world" },
      })
      if stable then
        om.task.log("info", "已确认位于大世界")
        return true, "已返回大世界"
      end
    elseif snap.scene == "reward_popup" then
      om.task.log("info", "检测到奖励弹窗，尝试关闭")
      ui.dismiss_reward_popup(cfg.back_key, {
        timeout_ms = cfg.step_timeout_ms,
        interval_ms = cfg.sample_interval_ms,
      })
    elseif snap.scene == "exit_dialog" then
      om.task.log("warn", "检测到退出游戏弹窗，自动取消返回")
      local cancel_btn = ui.find_text(snap.lines, { "取消", "返回" }, true)
      if cancel_btn then
        om.input.click_box(cancel_btn)
      else
        om.input.key_press(cfg.back_key)
      end
      om.task.sleep(cfg.sample_interval_ms)
    else
      om.task.log("info", string.format("第 %d/%d 次按 %s 退出当前界面（%s）", attempt, attempts, cfg.back_key, snap.scene))
      om.input.key_press(cfg.back_key)
      local returned = om.task.wait_until(function()
        local after = ui.capture_and_inspect()
        return after.scene == "world" or after.scene == "exit_dialog" or after.scene ~= snap.scene
      end, {
        timeout_ms = math.min(cfg.step_timeout_ms, math.max(cfg.sample_interval_ms * 6, 400)),
        interval_ms = cfg.sample_interval_ms,
        stable_frames = 1,
      })
      if returned then
        local after = ui.capture_and_inspect()
        if after.scene == "world" then
          om.task.watch("scene", "world", "当前画面")
          om.task.log("info", "已确认返回大世界")
          return true, "已返回大世界"
        end
      end
    end
  end

  local final_snap = ui.capture_and_inspect()
  if final_snap.scene == "world" then
    om.task.watch("scene", "world", "当前画面")
    return true, "已返回大世界"
  end
  return false, string.format("尝试 %d 次返回键后仍未确认回到大世界（当前画面：%s）", attempts, tostring(final_snap.scene))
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

--- 任务 2：领取日常活跃度奖励。
function M.run_claim_daily(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = read_settings()
  local claim_tasks = params.claimTasks ~= false
  local claim_milestones = params.claimMilestones ~= false
  local return_to_world = params.returnToWorld ~= false

  om.task.step_begin(step_id, "检查窗口与当前画面")

  local ok, outcome = pcall(function()
    local ready = om.window.ensure_ready()
    om.task.watch("capture_backend", ready.capture_backend, "采集后端")
    om.task.watch("input_backend", ready.input_backend, "输入后端")
    require_input_ready(ready)

    -- 1. 冷启动自动等待加载、点击进入游戏、关闭月卡/奖励弹窗，直到进入大世界/指南/活跃度页。
    local login_timeout = cfg.step_timeout_ms
    if login_timeout >= 5000 and login_timeout < 90000 then
      login_timeout = 90000
    end
    local snap = nil
    local last_click_at = -1
    local entered_ready = om.task.wait_until(function()
      local cur = ui.capture_and_inspect()
      snap = cur
      om.task.watch("scene", cur.scene, "当前画面")
      if cur.scene == "auth_required" then
        error("检测到登录验证或客户端更新弹窗，请手动处理。")
      end
      if cur.scene == "world" or cur.scene == "guide_menu" or cur.scene == "daily_activity" then
        return true
      end
      local now = os.clock()
      if cur.scene == "login_screen" then
        if last_click_at < 0 or (now - last_click_at) >= 2.5 then
          om.task.progress("检测到登录界面，点击进入游戏")
          om.task.log("info", "检测到登录界面，点击进入游戏")
          om.input.click_box(om.asset.box("login_enter"))
          last_click_at = now
        end
        return false
      end
      if cur.scene == "monthly_card" or cur.scene == "reward_popup" then
        if last_click_at < 0 or (now - last_click_at) >= 1.5 then
          om.task.progress("关闭月卡或奖励弹窗")
          om.task.log("info", "关闭弹窗：" .. cur.scene)
          om.input.click_box(om.asset.box("blank_dismiss"))
          last_click_at = now
        end
        return false
      end
      om.task.progress("等待游戏加载进入大世界…")
      return false
    end, {
      timeout_ms = login_timeout,
      interval_ms = cfg.sample_interval_ms,
      stable_frames = 2,
    })
    if not entered_ready or not snap then
      error("等待进入游戏超时，未能连续两帧确认当前游戏画面（需处于大世界、索拉指南或活跃度页）。")
    end
    check_danger(snap.lines)

    -- 3. 若在大世界，按索拉指南快捷键打开指南。
    if snap.scene == "world" then
      om.task.progress("打开索拉指南")
      om.task.log("info", "在大世界按 " .. cfg.guide_key .. " 打开索拉指南")
      om.input.key_press(cfg.guide_key)
      local entered, next_snap = ui.read_stable_scene({
        timeout_ms = cfg.step_timeout_ms,
        interval_ms = cfg.sample_interval_ms,
        stable_frames = 2,
        expected_scenes = { "guide_menu", "daily_activity" },
      })
      snap = next_snap
      om.task.watch("scene", snap.scene, "当前画面")
      if not entered then
        error("已按索拉指南快捷键，但超时未检测到指南或活跃度页。")
      end
      check_danger(snap.lines)
    end

    -- 4. 若在索拉指南其他页，点击「活跃度」标签页（优先匹配文字，纯图标侧栏点击首项图标）。
    if snap.scene == "guide_menu" then
      local tab = ui.find_text(snap.lines, { "活跃度", "日常活跃度", "活跃任务" }, false)
      om.task.progress("切换至活跃度页")
      if tab then
        om.task.log("info", "点击索拉指南中的「活跃度」文字入口")
        om.input.click_box(tab)
      else
        om.task.log("info", "索拉指南为图标侧栏，点击首个「活跃度」图标页签")
        om.input.click_box(om.asset.box("guide_tab_activity"))
      end
      local entered, next_snap = ui.read_stable_scene({
        timeout_ms = cfg.step_timeout_ms,
        interval_ms = cfg.sample_interval_ms,
        stable_frames = 2,
        expected_scenes = { "daily_activity" },
      })
      snap = next_snap
      om.task.watch("scene", snap.scene, "当前画面")
      if not entered then
        error("点击活跃度入口后超时未进入活跃度页。")
      end
      check_danger(snap.lines)
    end

    if snap.scene ~= "daily_activity" then
      error("当前页面不是日常活跃度页（识别结果：" .. tostring(snap.scene) .. "）。")
    end

    -- 5. 双帧确认活跃度与按钮状态。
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

    -- 6. 无可领项时跳过。
    local initial_target = select_next_claim_target(act, claim_tasks, claim_milestones)
    if initial_target == nil then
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

    -- 7. 逐项领取并核对回执。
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
      local receipt_kind = nil
      local receipt_snap = nil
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

      receipt_kind = receipt_info.kind
      receipt_snap = receipt_info.snap
      claimed_actions = claimed_actions + 1

      if receipt_kind == "popup" then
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
        check_danger(receipt_snap.lines)
        act = receipt_snap.activity
      end

      om.task.watch("activity", act.score or -1, "当前活跃度")
      om.task.watch("claimable", count_enabled_claimables(act, claim_tasks, claim_milestones), "可领数量")
    end

    -- 8. 领奖完成后按需返回大世界。
    local world_note = ""
    if return_to_world then
      om.task.progress("返回大世界")
      local back_ok, back_msg = execute_return_world(5, cfg)
      if not back_ok then
        error(back_msg)
      end
      world_note = "，" .. back_msg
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

--- 任务 3：返回大世界。
function M.run_return_world(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = read_settings()
  local max_attempts = clamp_int(params.maxAttempts, 5, 1, 10)
  local summary = ""

  om.task.step(step_id, function()
    local ready = om.window.ensure_ready()
    require_input_ready(ready)
    local ok, msg = execute_return_world(max_attempts, cfg)
    if not ok then
      error(msg)
    end
    summary = msg
  end)

  return {
    success = true,
    message = summary,
  }
end

return M
