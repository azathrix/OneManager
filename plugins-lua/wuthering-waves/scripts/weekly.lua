-- 鸣潮周常挑战模块：周常乐园（千道门扉的异想）与冥歌海墟。

local base = require("base")
local ui = require("ui")

local M = {}

-- 索拉指南左侧「周期挑战」图标兜底坐标（1920x1080 归一化参考）
local GUIDE_TAB_PERIODIC_X = 0.041
local GUIDE_TAB_PERIODIC_Y = 0.445

local GARDEN_ENTRY_KEYWORDS = {
  "千道门扉的异想",
  "千道门扉",
  "周常乐园",
  "异想",
}

local GARDEN_BLESSING_KEYWORDS = {
  "选择隐喻",
  "隐喻",
  "祝福",
  "增益",
  "选择",
  "确认选择",
}

local GARDEN_NEXT_KEYWORDS = {
  "下一关",
  "继续挑战",
  "继续",
  "前往下一层",
  "前进",
}

local GARDEN_SETTLE_KEYWORDS = {
  "挑战完成",
  "结算",
  "退出副本",
  "离开副本",
  "挑战结束",
  "挑战失败",
}

local ENTER_CHALLENGE_KEYWORDS = {
  "直接挑战",
  "前往",
  "进入挑战",
  "开始挑战",
  "开启挑战",
  "单人挑战",
}

local WASTES_UPPER_KEYWORDS = { "上半", "上半场", "第一队", "队伍一", "1队" }
local WASTES_LOWER_KEYWORDS = { "下半", "下半场", "第二队", "队伍二", "2队" }
local WASTES_SETTLE_KEYWORDS = { "半场完成", "进入下半", "挑战完成", "挑战结束", "结算", "退出副本", "挑战失败" }

local function load_combat()
  local ok, mod = pcall(require, "combat")
  if ok and type(mod) == "table" and type(mod.run_fight) == "function" then
    return mod
  end
  return nil
end

local function wait_short(_cfg, normal_ms)
  om.task.sleep(normal_ms)
end

local function check_danger(lines)
  local danger = ui.detect_danger_prompt(lines)
  if danger ~= nil then
    error("检测到高风险或消耗提示（" .. tostring(danger) .. "），为防误触已立即停止。")
  end
end

local function run_step_wrapper(step_id, title, fn)
  om.task.step_begin(step_id, title)
  local ok, outcome = pcall(fn)
  if not ok then
    if om.error_kind(outcome) == "cancelled" then
      om.task.step_end(step_id, "cancelled", "任务已取消")
      error(outcome)
    end
    local msg = tostring(outcome)
    om.task.step_end(step_id, "failed", msg)
    error(outcome)
  end

  if type(outcome) ~= "table" then
    om.task.step_end(step_id, "success", "执行完成")
    return { success = true, message = "执行完成" }
  end
  if outcome.status == "unknown" then
    om.task.mark_unknown(outcome.message)
    return { success = false, retryable = false, message = outcome.message }
  end
  if outcome.status == "skipped" then
    om.task.step_end(step_id, "skipped", outcome.message)
    return { success = true, message = outcome.message }
  end
  om.task.step_end(step_id, "success", outcome.message)
  return { success = true, message = outcome.message }
end

--- 从周常乐园页面 OCR 文本解析周积分（如 6000/6000）。
function M.parse_weekly_score(lines)
  if type(lines) ~= "table" then
    return nil, nil
  end
  -- 优先匹配标准 6000 上限
  for _, line in ipairs(lines) do
    if type(line) == "table" then
      local c = ui.compact(line.text)
      local cur = c:match("(%d+)/6000")
      if cur ~= nil then
        return tonumber(cur), 6000
      end
    end
  end
  -- 兜底匹配其他千级积分上限（避开波片 /240 与活跃度 /100）
  for _, line in ipairs(lines) do
    if type(line) == "table" then
      local c = ui.compact(line.text)
      local cur, cap = c:match("(%d+)/(%d+)")
      if cur ~= nil and cap ~= nil then
        local cur_n = tonumber(cur)
        local cap_n = tonumber(cap)
        if cur_n ~= nil and cap_n ~= nil and cap_n >= 1000 and cap_n <= 20000 then
          return cur_n, cap_n
        end
      end
    end
  end
  return nil, nil
end

--- 打开索拉指南 -> 「周期挑战」页。
local function open_periodic_challenges(cfg)
  local snap = base.open_f2_book("weekly", cfg)
  check_danger(snap.lines)

  if not ui.has_any_text(snap.lines, { "周期挑战", "千道门扉", "冥歌海墟", "逆境深塔" }, false) then
    local periodic_tab = ui.find_text(snap.lines, { "周期挑战", "週期挑戰" }, false)
    if periodic_tab ~= nil then
      om.task.log("info", "点击索拉指南「周期挑战」页签")
      om.input.click_box(periodic_tab)
    else
      om.task.log("info", "点击索拉指南侧栏「周期挑战」图标位")
      local ok_box, tab_box = pcall(om.asset.box, "guide_tab_weekly")
      if ok_box and tab_box ~= nil then
        om.input.click_box(tab_box)
      else
        om.input.click(GUIDE_TAB_PERIODIC_X, GUIDE_TAB_PERIODIC_Y)
      end
    end
    wait_short(cfg, 900)
    snap = ui.capture_and_inspect()
    check_danger(snap.lines)
  end

  return snap
end

--- 显式开启 claimWeeklyReward 时领取周常积分奖励，严格核对回执。
local function claim_garden_weekly_reward(cfg)
  local snap = ui.capture_and_inspect()
  check_danger(snap.lines)

  local claim_btn = ui.find_text(snap.lines, { "一键领取", "全部领取", "领取奖励", "领取" }, false)
  if claim_btn == nil then
    return { status = "none", message = "当前无可领取的周常积分奖励" }
  end

  om.task.progress("领取周常乐园积分奖励")
  om.task.log("info", "claimWeeklyReward=true，点击「" .. tostring(claim_btn.text) .. "」")
  om.input.click_box(claim_btn)

  local got_receipt = om.task.wait_until(function()
    local cur = ui.capture_and_inspect()
    check_danger(cur.lines)
    if cur.scene == "reward_popup" then
      return true
    end
    if ui.has_any_text(cur.lines, { "已领取", "全部已领取" }, false) then
      return true
    end
    return false
  end, {
    timeout_ms = cfg.step_timeout_ms,
    interval_ms = cfg.sample_interval_ms,
    stable_frames = 1,
  })

  if not got_receipt then
    return {
      status = "unknown",
      message = "已点击领取周常乐园积分奖励但未能核实回执，为避免重复操作已停止",
    }
  end

  local after = ui.capture_and_inspect()
  if after.scene == "reward_popup" then
    local dismissed = ui.dismiss_reward_popup(cfg.back_key, {
      timeout_ms = cfg.step_timeout_ms,
      interval_ms = cfg.sample_interval_ms,
    })
    if not dismissed then
      return {
        status = "unknown",
        message = "周常乐园领奖弹窗未能关闭，无法确认后续状态，已停止",
      }
    end
  end

  return { status = "claimed", message = "已领取周常乐园积分奖励" }
end

local GARDEN_TEMPLATE_FEATURES = {
  "garden_get_skip",
  "garden_not_interested",
  "garden_confirm",
  "garden_continue_game",
  "garden_new_stage",
  "garden_next_day",
  "garden_shop_buy",
  "garden_shop_close",
  "garden_start_game",
  "garden_tip_close",
  "garden_unpause",
}

local GARDEN_PRIORITY_FEATURES = {
  garden_get_skip = true,
  garden_not_interested_confirm = true,
}

--- 1:1 对应 OK-WW GardenTask.find_best_garden_feature。
local function find_best_garden_feature(frame)
  if frame == nil then
    return nil
  end
  local best_priority = nil
  local best_any = nil
  for _, name in ipairs(GARDEN_TEMPLATE_FEATURES) do
    if pcall(om.asset.feature, name) then
      local q = { max_results = (name == "garden_not_interested") and 8 or 1 }
      if name == "garden_not_interested" then
        q.v_variance = 0.4
      end
      local abox = ui.feature_box(name, frame)
      if abox ~= nil then
        q.box = abox
      end
      local ok, hits = pcall(om.vision.find_template, frame, name, q)
      if ok and type(hits) == "table" and #hits > 0 then
        local hit = hits[1]
        if name == "garden_not_interested" then
          -- find_template 按 score 降序返回；1:1 对齐 GardenTask.py:60 选取最下方（y 最大）项。
          for i = 2, #hits do
            if (tonumber(hits[i].y) or 0) > (tonumber(hit.y) or 0) then
              hit = hits[i]
            end
          end
        end
        hit.name = name
        if GARDEN_PRIORITY_FEATURES[name] then
          if best_priority == nil or (tonumber(hit.score) or 0) > (tonumber(best_priority.score) or 0) then
            best_priority = hit
          end
        end
        if best_any == nil or (tonumber(hit.score) or 0) > (tonumber(best_any.score) or 0) then
          best_any = hit
        end
      end
    end
  end
  return best_priority or best_any
end

--- 1:1 对应 OK-WW GardenTask._choose_first_blessing。
local function choose_first_garden_blessing(cfg)
  om.input.click(965 / 1920, 860 / 1080)
  wait_short(cfg, 1200)
  om.input.click(700 / 1920, 666 / 1080)
  wait_short(cfg, 1200)
  om.input.click(1600 / 1920, 900 / 1080)
  wait_short(cfg, 1200)
end

local function find_garden_feature_one(frame, name, extra_opts)
  if frame == nil or not pcall(om.asset.feature, name) then
    return nil
  end
  local q = { max_results = 1 }
  if type(extra_opts) == "table" then
    for k, v in pairs(extra_opts) do
      q[k] = v
    end
  end
  local abox = ui.feature_box(name, frame)
  if abox ~= nil then
    q.box = abox
  end
  local ok, hits = pcall(om.vision.find_template, frame, name, q)
  if ok and type(hits) == "table" and #hits > 0 then
    hits[1].name = name
    return hits[1]
  end
  return nil
end

--- 判断周常乐园结算页是否明确达到周积分上限（修复 OK-WW Bug #8：空 OCR 绝不能误判为已完成）。
function M.is_garden_done(lines, frame)
  local score, cap = M.parse_weekly_score(lines)
  if score ~= nil and cap ~= nil then
    return score >= cap
  end
  if frame ~= nil and find_garden_feature_one(frame, "the_garden_max") ~= nil then
    return true
  end
  local joined = {}
  for _, ln in ipairs(lines or {}) do
    if type(ln) == "table" and ln.text then
      joined[#joined + 1] = tostring(ln.text)
    end
  end
  local text_all = table.concat(joined, " ")
  if ui.compact(text_all) == "" then
    return nil
  end
  if text_all:find("已达上限", 1, true) or text_all:find("已满", 1, true) or text_all:find("上限", 1, true) then
    return true
  end
  local _, count_6000 = string.gsub(text_all, "6000", "")
  if count_6000 >= 2 then
    return true
  end
  if count_6000 == 1 then
    return false
  end
  return nil
end

--- 导出任务：周常乐园（千道门扉的异想）。
function M.run_weekly_garden(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local claim_weekly_reward = params.claimWeeklyReward == true
  local max_stages = base.clamp_int(params.maxStages, 15, 1, 30)
  local return_to_world = params.returnToWorld ~= false

  return run_step_wrapper(step_id, "检查并执行周常乐园挑战", function()
    local ready = om.window.ensure_ready()
    base.require_input_ready(ready)

    local snap = open_periodic_challenges(cfg)

    -- 定位并进入周常乐园 / 千道门扉的异想详情页（若当前页已直接展示积分则不重复点击）
    local score, cap = M.parse_weekly_score(snap.lines)
    if score == nil then
      local entry = ui.find_text(snap.lines, GARDEN_ENTRY_KEYWORDS, false)
      if entry ~= nil then
        om.task.progress("进入周常乐园页面")
        om.task.log("info", "点击周期挑战入口「" .. tostring(entry.text) .. "」")
        om.input.click_box(entry)
        wait_short(cfg, 900)
        snap = ui.capture_and_inspect()
        check_danger(snap.lines)
      end
      score, cap = M.parse_weekly_score(snap.lines)
    end

    -- 1. 读取周积分，满分直接跳过挑战
    if score ~= nil and cap ~= nil then
      om.task.watch("weekly_garden_score", string.format("%d/%d", score, cap), "周常乐园积分")
      if score >= cap then
        if claim_weekly_reward then
          local claim_res = claim_garden_weekly_reward(cfg)
          if claim_res.status == "unknown" then
            return claim_res
          end
          if return_to_world then
            base.ensure_main({ esc = true, max_esc_attempts = 5 }, cfg)
          end
          return {
            status = "success",
            message = string.format("周常乐园积分已满（%d/%d），%s", score, cap, claim_res.message),
          }
        end
        if return_to_world then
          base.ensure_main({ esc = true, max_esc_attempts = 5 }, cfg)
        end
        return {
          status = "skipped",
          message = string.format("周常乐园积分已满（%d/%d），已跳过挑战", score, cap),
        }
      end
    end

    local combat = load_combat()
    if combat == nil then
      error("战斗模块 combat.lua 不可用或未导出 run_fight，无法执行周常乐园挑战。")
    end

    -- 2. 未满分时进入挑战
    for _ = 1, 4 do
      om.task.check_cancelled()
      local btn = ui.find_text(snap.lines, ENTER_CHALLENGE_KEYWORDS, false)
        or ui.find_text(snap.lines, { "快速旅行", "传送" }, false)
      if btn == nil then
        break
      end
      om.task.progress("周常乐园进本：" .. tostring(btn.text))
      om.task.log("info", "点击「" .. tostring(btn.text) .. "」")
      om.input.click_box(btn)
      wait_short(cfg, 1200)
      snap = ui.capture_and_inspect()
      check_danger(snap.lines)
      if base.in_team_and_world(snap) then
        break
      end
    end

    -- 3. 关卡循环：1:1 参考 OK-WW GardenTask.py，模板优先处理所有 garden_* 事件，未命中时再走结算 / OCR 兜底。
    local stages_cleared = 0
    om.task.watch("weekly_garden_stages", 0, "周常乐园关卡数")

    for stage = 1, max_stages do
      om.task.check_cancelled()
      local gframe <close> = om.window.capture()
      local target = find_best_garden_feature(gframe)
      if target ~= nil then
        om.task.progress("周常乐园模板动作：" .. tostring(target.name))
        om.task.log("info", string.format("命中周常乐园模板 %s (score=%.3f)", tostring(target.name), tonumber(target.score) or 0))
        if target.name == "garden_get_skip" then
          wait_short(cfg, 1000)
          local pf <close> = om.window.capture()
          local pick = find_garden_feature_one(pf, "garden_get_gold", { h_variance = 0.9 })
            or find_garden_feature_one(pf, "garden_get_purple", { h_variance = 0.9 })
          if pick ~= nil then
            om.input.click_box(pick)
          else
            om.input.click(0.5, 0.2)
          end
          wait_short(cfg, 1000)
          local cf_frame <close> = om.window.capture()
          local cf = find_garden_feature_one(cf_frame, "garden_get_confirm_gray")
          if cf ~= nil then
            om.input.click_box(cf)
          else
            local cbox = ui.feature_box("garden_get_confirm_gray", cf_frame)
            if cbox ~= nil then
              om.input.click_box(cbox)
            else
              om.task.log("warn", "未定位到 garden_get_confirm_gray，跳过盲点")
            end
          end
          wait_short(cfg, 1000)
        elseif target.name == "garden_not_interested" then
          om.input.click_box(target)
          wait_short(cfg, 1000)
          local cf_frame <close> = om.window.capture()
          local cf = find_garden_feature_one(cf_frame, "garden_not_interested_confirm")
          if cf ~= nil then
            om.input.click_box(cf)
          else
            local cbox = ui.feature_box("garden_not_interested_confirm", cf_frame)
            if cbox ~= nil then
              om.input.click_box(cbox)
            else
              om.task.log("warn", "未定位到 garden_not_interested_confirm，跳过盲点")
            end
          end
          wait_short(cfg, 1000)
        elseif target.name == "garden_start_game" then
          choose_first_garden_blessing(cfg)
          om.input.click_box(target)
          wait_short(cfg, 900)
        else
          om.input.click_box(target)
          wait_short(cfg, 900)
        end
        stages_cleared = stages_cleared + 1
        om.task.watch("weekly_garden_stages", stages_cleared, "周常乐园关卡数")
        goto continue_garden_stage
      end

      local g_restart = find_garden_feature_one(gframe, "a_garden_restart")
      local g_back = find_garden_feature_one(gframe, "a_garden_back")
      if g_restart ~= nil and g_back ~= nil then
        wait_short(cfg, 2000)
        local end_frame <close> = om.window.capture()
        local end_lines = om.vision.ocr(end_frame, { box = { x = 0.373, y = 0.346, w = 0.486, h = 0.269 } })
        local done = M.is_garden_done(end_lines, end_frame)
        if done == true then
          om.task.log("info", "周常乐园已确认达到目标积分，点击返回主页")
          om.input.click_box(g_back)
          wait_short(cfg, 1000)
          local saw_start = om.task.wait_until(function()
            local sf <close> = om.window.capture()
            return find_garden_feature_one(sf, "garden_start_game") ~= nil
          end, { timeout_ms = 5000, interval_ms = 250, stable_frames = 1 })
          if saw_start then
            base.back(1000)
          end
          local saw_book = om.task.wait_until(function()
            local bf <close> = om.window.capture()
            return ui.find_book_tab(bf, "activity") ~= nil
          end, { timeout_ms = 30000, interval_ms = 400, stable_frames = 1 })
          if saw_book and claim_weekly_reward then
            om.input.click(0.927, 0.893)
            wait_short(cfg, 2000)
            om.input.click(0.927, 0.893)
            wait_short(cfg, 1000)
          end
          break
        elseif done == false then
          om.task.log("info", "周常乐园未满积分，点击重新开始")
          om.input.click_box(g_restart)
          wait_short(cfg, 1000)
          goto continue_garden_stage
        else
          om.task.log("warn", "周常乐园结算 OCR 为空或无法识别积分，停止误判返回")
          return {
            status = "unknown",
            message = "周常乐园结算画面未能读取积分（修复 OK-WW Bug #8），已停止以避免误判完成或错误重开",
          }
        end
      end

      snap = ui.capture_and_inspect()
      check_danger(snap.lines)

      if ui.has_any_text(snap.lines, GARDEN_SETTLE_KEYWORDS, false) then
        om.task.log("info", "检测到周常乐园结算画面，结束关卡循环")
        break
      end

      -- 处理祝福 / 隐喻选择界面
      if ui.has_any_text(snap.lines, GARDEN_BLESSING_KEYWORDS, false) then
        local confirm_btn = ui.find_text(snap.lines, { "确认选择", "选择", "确认", "确定" }, false)
        om.task.progress("选择周常乐园隐喻/祝福")
        if confirm_btn ~= nil then
          om.task.log("info", "点击隐喻/祝福按钮「" .. tostring(confirm_btn.text) .. "」")
          om.input.click_box(confirm_btn)
        else
          -- 默认选中左侧第一张卡片后点击底部确认区
          om.input.click(0.30, 0.50)
          wait_short(cfg, 400)
          om.input.click(0.50, 0.85)
        end
        wait_short(cfg, 900)
      elseif ui.has_any_text(snap.lines, GARDEN_NEXT_KEYWORDS, false) then
        local next_btn = ui.find_text(snap.lines, GARDEN_NEXT_KEYWORDS, false)
        if next_btn ~= nil then
          om.task.log("info", "点击「" .. tostring(next_btn.text) .. "」进入下一关")
          om.input.click_box(next_btn)
          wait_short(cfg, 1200)
        end
      else
        -- 触发开战或交互门并执行战斗
        if ui.has_any_text(snap.lines, { "开启", "进入", "交互", "启动" }, false) then
          om.input.key_press(cfg.interact_key or "F")
          wait_short(cfg, 600)
        end

        om.task.progress(string.format("周常乐园第 %d 关战斗中", stage))
        combat.run_fight({
          max_duration_ms = 120000,
          team_preset = params.teamPreset,
          stop_when = function(_frame, lines)
            local cur_lines = type(lines) == "table" and lines or ui.capture_and_inspect().lines
            return ui.has_any_text(cur_lines, GARDEN_BLESSING_KEYWORDS, false)
              or ui.has_any_text(cur_lines, GARDEN_NEXT_KEYWORDS, false)
              or ui.has_any_text(cur_lines, GARDEN_SETTLE_KEYWORDS, false)
          end,
        })

        stages_cleared = stages_cleared + 1
        om.task.watch("weekly_garden_stages", stages_cleared, "周常乐园关卡数")
      end
      ::continue_garden_stage::
    end

    -- 退出副本结算页
    local end_snap = ui.capture_and_inspect()
    local exit_btn = ui.find_text(end_snap.lines, { "退出副本", "离开副本", "离开", "退出" }, false)
    if exit_btn ~= nil then
      om.input.click_box(exit_btn)
      wait_short(cfg, 1200)
    end

    -- 4. 仅在显式开启 claimWeeklyReward 时回周期挑战页领奖
    local claim_note = "（未开启自动领奖）"
    if claim_weekly_reward then
      local reward_snap = open_periodic_challenges(cfg)
      local garden_tab = ui.find_text(reward_snap.lines, GARDEN_ENTRY_KEYWORDS, false)
      if garden_tab ~= nil then
        om.input.click_box(garden_tab)
        wait_short(cfg, 800)
      end
      local claim_res = claim_garden_weekly_reward(cfg)
      if claim_res.status == "unknown" then
        return claim_res
      end
      claim_note = "（" .. claim_res.message .. "）"
    end

    base.ensure_main({ esc = true, max_esc_attempts = 6 }, cfg)
    return {
      status = "success",
      message = string.format("周常乐园执行完成：共推进 %d 关%s", stages_cleared, claim_note),
    }
  end)
end

--- 在冥歌海墟界面按配置尝试匹配指定编队名称（仅辅助点击队名，不触发资源消耗）。
local function try_select_wastes_team(lines, team_name, half_label, cfg)
  if type(team_name) ~= "string" or ui.compact(team_name) == "" then
    return
  end
  local btn = ui.find_text(lines, { team_name }, false)
  if btn ~= nil then
    om.task.log("info", string.format("冥歌海墟%s选中编队「%s」", half_label, tostring(btn.text)))
    om.input.click_box(btn)
    wait_short(cfg, 500)
  else
    om.task.log("info", string.format("冥歌海墟%s未在当前画面找到编队文字「%s」，保持当前编队继续", half_label, team_name))
  end
end

--- 导出任务：冥歌海墟（识别上下半场并按 upperTeam / lowerTeam 战斗，绝不擅自领奖或消耗资源）。
function M.run_weekly_wastes(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local upper_team = type(params.upperTeam) == "string" and params.upperTeam or ""
  local lower_team = type(params.lowerTeam) == "string" and params.lowerTeam or ""
  local upper_preset = type(params.upperTeamPreset) == "string" and params.upperTeamPreset or "team1"
  local lower_preset = type(params.lowerTeamPreset) == "string" and params.lowerTeamPreset or "team3"
  local max_duration_ms = base.clamp_int(params.maxDurationMs, 180000, 30000, 600000)

  return run_step_wrapper(step_id, "执行冥歌海墟上下半场战斗", function()
    local ready = om.window.ensure_ready()
    base.require_input_ready(ready)

    local combat = load_combat()
    if combat == nil then
      error("战斗模块 combat.lua 不可用或未导出 run_fight，无法执行冥歌海墟战斗。")
    end

    local halves_done = {}
    local snap = ui.capture_and_inspect()
    check_danger(snap.lines)

    -- 若当前在大世界，自动打开索拉指南 -> 周期挑战 -> 冥歌海墟入口（不领奖）。
    if base.in_team_and_world(snap) and not ui.has_any_text(snap.lines, WASTES_UPPER_KEYWORDS, false)
      and not ui.has_any_text(snap.lines, WASTES_LOWER_KEYWORDS, false)
    then
      local p_snap = open_periodic_challenges(cfg)
      local wastes_entry = ui.find_text(p_snap.lines, { "冥歌海墟", "海墟" }, false)
      if wastes_entry ~= nil then
        om.task.progress("进入冥歌海墟页面")
        om.input.click_box(wastes_entry)
        wait_short(cfg, 900)
        snap = ui.capture_and_inspect()
        check_danger(snap.lines)
      end
    end

    local halves = {
      { key = "upper", label = "上半场", keywords = WASTES_UPPER_KEYWORDS, team = upper_team, team_preset = upper_preset },
      { key = "lower", label = "下半场", keywords = WASTES_LOWER_KEYWORDS, team = lower_team, team_preset = lower_preset },
    }

    for _, half in ipairs(halves) do
      om.task.check_cancelled()
      snap = ui.capture_and_inspect()
      check_danger(snap.lines)

      -- 如果已经在下半场则跳过上半场
      if half.key == "upper" and ui.has_any_text(snap.lines, WASTES_LOWER_KEYWORDS, false)
        and not ui.has_any_text(snap.lines, WASTES_UPPER_KEYWORDS, false)
      then
        om.task.log("info", "当前已处于冥歌海墟下半场，跳过上半场")
      else
        om.task.watch("wastes_half", half.key, "海墟当前半场")
        om.task.progress("冥歌海墟：" .. half.label)

        local half_btn = ui.find_text(snap.lines, half.keywords, false)
        if half_btn ~= nil then
          om.input.click_box(half_btn)
          wait_short(cfg, 600)
          snap = ui.capture_and_inspect()
          check_danger(snap.lines)
        end

        try_select_wastes_team(snap.lines, half.team, half.label, cfg)

        -- 仅点击开始/开启/进入挑战，严禁点击「领取」或任何资源消耗按钮
        local start_btn = ui.find_text(snap.lines, { "开始挑战", "开启挑战", "进入下半", "单人挑战", "开始" }, false)
        if start_btn ~= nil and not ui.has_any_text({ start_btn }, { "领取", "消耗", "购买" }, false) then
          om.task.log("info", string.format("冥歌海墟%s点击「%s」", half.label, tostring(start_btn.text)))
          om.input.click_box(start_btn)
          wait_short(cfg, 1200)
        end

        -- 若场地内需要按 F 开战则触发
        local arena_snap = ui.capture_and_inspect()
        if ui.has_any_text(arena_snap.lines, { "开启挑战", "开始挑战", "启动" }, false) then
          om.input.key_press(cfg.interact_key or "F")
          wait_short(cfg, 600)
        end

        local fight_res = combat.run_fight({
          max_duration_ms = max_duration_ms,
          team_preset = half.team_preset,
          stop_when = function(_frame, lines)
            local cur_lines = type(lines) == "table" and lines or ui.capture_and_inspect().lines
            return ui.has_any_text(cur_lines, WASTES_SETTLE_KEYWORDS, false)
          end,
        })

        wait_short(cfg, 900)

        -- 核对战斗返回值与结算画面，避免失败/未进战时误报成功。
        local post = ui.capture_and_inspect()
        check_danger(post.lines)
        if type(fight_res) == "table" and fight_res.reason == "char_dead" then
          error("冥歌海墟" .. half.label .. "角色倒下，已停止。")
        end
        if ui.has_any_text(post.lines, { "挑战失败", "挑戰失敗" }, false) then
          error("冥歌海墟" .. half.label .. "挑战失败，已停止。")
        end
        local post_settled = ui.has_any_text(post.lines, WASTES_SETTLE_KEYWORDS, false)
        if type(fight_res) == "table" and fight_res.finished == false and not post_settled then
          error(string.format("冥歌海墟%s未正常结束（原因：%s），已停止。", half.label, tostring(fight_res.reason or "未知")))
        end

        halves_done[#halves_done + 1] = half.label
        if half.key == "upper" then
          local next_half = ui.find_text(post.lines, { "进入下半", "下半场", "下一场" }, false)
          if next_half ~= nil then
            om.input.click_box(next_half)
            wait_short(cfg, 1000)
          end
        end
      end
    end

    -- 严禁擅自领取结算奖励或消耗资源：仅上报完成并保持当前结算状态或按需退出。
    return {
      status = "success",
      message = string.format(
        "冥歌海墟战斗完成（已执行：%s；未领取任何奖励或消耗资源）",
        #halves_done > 0 and table.concat(halves_done, "、") or "无"
      ),
    }
  end)
end

return M
