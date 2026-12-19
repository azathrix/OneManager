-- 鸣潮声骸任务模块（1:1 移植自 OK-WW NightmareNestTask.py / FarmEchoTask.py / MergeEchoTask.py）。
-- 已修复：
-- 1. 移除全部 is_fast_mode 分支与 os.clock()（统一使用 om.task.monotonic_ms()）；
-- 2. 修复 combat.is_in_combat 不存在调用（统一使用 combat.in_combat）；
-- 3. 修复 OK-WW Bug #7（移除 FarmEchoTask 中死代码 'Lady of the Sea' 分支）；
-- 4. MergeEchoTask 1:1 对齐 OK-WW 1000 弃置弹窗 + 100/100 批量融合流程（移除旧 OCR 违禁词流程）。

local base = require("base")
local Labels = require("labels")
local pre = require("preprocess")
local ui = require("ui")
local farm = require("farm")

local M = {}

local function mono_sec()
  return om.task.monotonic_ms() / 1000.0
end

local PROCEED_KEYWORDS = { "直接挑战", "前往", "追踪" }
local NIGHTMARE_DONE_KEYWORDS = { "已完成", "今日已吸收", "已吸收", "已清理", "今日已完成" }
local ABSORB_KEYWORDS = { "吸收", "Absorb" }
local STAMINA_CLAIM_FORBIDDEN = {
  "消耗结晶波片",
  "单倍领取",
  "双倍领取",
  "领取奖励",
  "結晶波片",
  "單倍領取",
  "雙倍領取",
}
local RECHALLENGE_KEYWORDS = { "重新挑战", "再次挑战", "重新挑戰", "再次挑戰" }
local RECONNECT_KEYWORDS = { "重新连接", "重新連接", "reconnecting", "network error" }

-- NightmareNestTask.py:23-28 常量
local MAX_NEST_DEATHS = 3
local MAX_ENTRY_INTERACTIONS = 5
local MAX_ZERO_PROGRESS_VISITS = 3
local MAX_PICKUP_TELEPORTS = 3
local MAX_COMBAT_ROUNDS = 48
local NEST_DENOMINATORS = { ["24"] = true, ["36"] = true, ["48"] = true, ["41"] = true }

-- FarmEchoTask.py:68-92 Boss 配置（修复 OK-WW Bug #7：不含死代码 'Lady of the Sea'）
M.BOSS_LIST = {
  "Other",
  "Hyvatia",
  "Fallacy of No Return",
  "Sentry Construct",
  "Lorelei",
  "Lioness of Glory",
  "Nightmare: Hecate",
  "Fenrico",
  "Nameless Explorer",
}

local BOSS_DICT = {
  { key = "伪作的神王", patterns = { "伪作的神王" } },
  { key = "异构武装", patterns = { "异构武装", "加尔古耶" }, set_combat_wait = 5 },
  { key = "荣耀狮像", patterns = { "狮像", "亚狮诺索" }, set_combat_wait = 5 },
  { key = "罗蕾莱", patterns = { "罗蕾莱", "夜之女皇" }, set_night = true },
}

local function load_combat()
  local ok, mod = pcall(require, "combat")
  if ok and type(mod) == "table" and type(mod.run_fight) == "function" then
    return mod
  end
  return nil
end

local function box_center_x(box)
  return (tonumber(box.x) or 0) + (tonumber(box.w) or 0) * 0.5
end

local function box_center_y(box)
  return (tonumber(box.y) or 0) + (tonumber(box.h) or 0) * 0.5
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

--- 检测并拦截任何消耗波片领取奖励的弹窗（用于 4C / 梦魇零体力模式）。
local function dismiss_forbidden_stamina_claim(snap, cfg)
  if type(snap) ~= "table" or type(snap.lines) ~= "table" then
    return false
  end
  if ui.has_any_text(snap.lines, STAMINA_CLAIM_FORBIDDEN, false) then
    om.task.log("warn", "检测到消耗波片领奖界面，4C/梦魇模式严禁消耗波片，立即按返回键关闭")
    om.input.key_press(cfg.back_key)
    om.task.sleep(600)
    return true
  end
  return false
end

--- 1:1 对应 OK-WW NightmareNestTask.has_echo_notification（反相阈值 80 匹配 char_1_text / char_3_text）。
local function has_echo_notification(frame)
  local roi = { x = 0.078, y = 0.488, w = 0.016, h = 0.026 }
  local neg_pre = {
    kind = "pipeline",
    steps = {
      { kind = "binaryThreshold", threshold = 80, invert = false },
      { kind = "negative" },
    },
  }
  local ok, hits = pcall(om.vision.find_template, frame, { Labels.char_1_text, Labels.char_3_text }, {
    box = roi,
    threshold = 0.6,
    preprocess = neg_pre,
    max_results = 1,
  })
  return ok and type(hits) == "table" and #hits > 0
end

--- 在大世界场地中寻找「吸收」提示并按 F 吸收声骸（兼容 OCR「吸收」与 OK-WW walk_find_echo / YOLO）。
local function search_and_absorb_echo(cfg, max_steps, method, in_realm)
  local steps = base.clamp_int(max_steps, 4, 1, 8)
  local absorbed = 0
  local interact_key = cfg.interact_key or "F"

  local function try_absorb_current()
    local snap = ui.capture_and_inspect()
    check_danger(snap.lines)
    if dismiss_forbidden_stamina_claim(snap, cfg) then
      snap = ui.capture_and_inspect()
    end
    local has_absorb = ui.has_any_text(snap.lines, ABSORB_KEYWORDS, false)
    if not has_absorb then
      local frame <close> = om.window.capture()
      if ui.find_f_with_text(frame, ABSORB_KEYWORDS, { no_poll = true, scroll_if_below = true }) ~= nil then
        has_absorb = true
      end
    end
    if has_absorb then
      om.task.progress("检测到声骸吸收提示，按 " .. interact_key .. " 吸收")
      om.task.log("info", "检测到「吸收」交互提示，按 " .. interact_key .. " 吸收声骸")
      om.input.key_press(interact_key, 80)
      om.task.sleep(800)
      local after = ui.capture_and_inspect()
      if dismiss_forbidden_stamina_claim(after, cfg) then
        om.task.log("warn", "按 F 后弹出波片领奖界面，已取消关闭且不计作吸收")
        return false
      end
      absorbed = absorbed + 1
      return true
    end
    return false
  end

  -- 1. 原地直接检测（OCR 吸收 / 模板 [F]）
  if try_absorb_current() then
    return absorbed
  end

  -- 2. 按拾取策略执行（Yolo / Run in Circle / Walk）
  if method == "Yolo" then
    om.input.click(0.5, 0.5, { button = "middle" })
    om.task.sleep(200)
    local picked = base.yolo_find_echo({
      turn = in_realm == true,
      use_color = false,
      time_out = in_realm and 12.0 or 4.0,
      threshold = in_realm and 0.25 or 0.65,
      cfg = cfg,
    })
    return picked and 1 or 0
  end

  if method == "Run in Circle" then
    om.input.click(0.5, 0.5, { button = "middle" })
    om.task.sleep(200)
    for _circle = 1, 2 do
      for _, key in ipairs({ "W", "D", "S", "A" }) do
        om.task.check_cancelled()
        om.input.hold_key(key, 1100, function()
          local f <close> = om.window.capture()
          return ui.find_pick_up_f(f) == nil
        end)
        if try_absorb_current() then
          return absorbed
        end
      end
    end
    return absorbed
  end

  -- 默认 Walk：边按方向键边轮询 pick_up_f，出现即停步并尝试吸收。
  local search_plan = {
    { "W", 2200 },
    { "S", 1300 },
    { "A", 900 },
    { "W", 1200 },
    { "D", 1500 },
    { "S", 1500 },
  }
  for idx = 1, math.min(#search_plan, steps + 2) do
    om.task.check_cancelled()
    local dir, ms = search_plan[idx][1], search_plan[idx][2]
    om.input.hold_key(dir, ms, function()
      local f <close> = om.window.capture()
      return ui.find_pick_up_f(f) == nil
    end)
    om.task.sleep(220)
    if try_absorb_current() then
      return absorbed
    end
  end
  return absorbed
end

--- 解析残象聚落 / 梦魇祓除当前页未完成目标行（支持 OK-WW 0/{24,36,48,41} 与已完成词过滤）。
local function find_pending_nightmare_row(lines, want_name, unreachable_keys, visit_counts, tab_tag)
  if type(lines) ~= "table" then
    return nil
  end
  local want = type(want_name) == "string" and ui.compact(want_name) or ""
  unreachable_keys = type(unreachable_keys) == "table" and unreachable_keys or {}
  visit_counts = type(visit_counts) == "table" and visit_counts or {}

  local buttons = {}
  for _, line in ipairs(lines) do
    if type(line) == "table" and box_center_x(line) >= 0.70 and box_center_y(line) >= 0.18
      and box_center_y(line) <= 0.88
      and ui.has_any_text({ line }, PROCEED_KEYWORDS, false)
    then
      buttons[#buttons + 1] = line
    end
  end
  table.sort(buttons, function(a, b)
    return box_center_y(a) < box_center_y(b)
  end)

  for _, btn in ipairs(buttons) do
    local y = box_center_y(btn)
    local row_texts = {}
    local done = false
    local name_matched = (want == "")
    local denom_tag = nil

    for _, line in ipairs(lines) do
      if type(line) == "table" and math.abs(box_center_y(line) - y) <= 0.085 then
        local c = ui.compact(line.text)
        if ui.has_any_text({ line }, NIGHTMARE_DONE_KEYWORDS, false) then
          done = true
        end
        for cur_s, tot_s in c:gmatch("(%d+)/(%d+)") do
          local cn, tn = tonumber(cur_s), tonumber(tot_s)
          if cn ~= nil and tn ~= nil then
            if NEST_DENOMINATORS[tot_s] then
              denom_tag = tot_s
              if cn > 0 or cn >= tn then
                done = true
              end
            elseif tn >= 10 and cn >= tn then
              done = true
            end
          end
        end
        if want ~= "" and c:find(want, 1, true) ~= nil then
          name_matched = true
        end
        if line ~= btn and box_center_x(line) >= 0.34 and box_center_x(line) < 0.72 then
          row_texts[#row_texts + 1] = tostring(line.text or "")
        end
      end
    end

    local title = #row_texts > 0 and table.concat(row_texts, " ") or "残象聚落"
    local row_slot = math.floor((y / 0.02) + 0.5)
    local cache_key = string.format("%s:%s:%d", tostring(tab_tag or "nest"), tostring(denom_tag or ui.compact(title):gsub("[%d/／:：]+", "")), row_slot)
    local visits = visit_counts[cache_key] or 0
    if not done and name_matched and not unreachable_keys[cache_key] and visits < MAX_ZERO_PROGRESS_VISITS then
      return {
        title = title,
        button = btn,
        cache_key = cache_key,
      }
    end
  end
  return nil
end

--- 导出任务：梦魇/残象聚落刷取（1:1 对齐 OK-WW NightmareNestTask.py）。
function M.run_farm_nightmare(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local target_name = type(params.targetName) == "string" and params.targetName or ""
  local max_runs = base.clamp_int(params.maxRuns, 5, 1, 20)
  local capture_mode = params.captureMode == true

  return run_step_wrapper(step_id, "扫描并清理残象聚落", function()
    local ready = om.window.ensure_ready()
    base.require_input_ready(ready)

    local combat = load_combat()
    if combat == nil then
      error("战斗模块 combat.lua 不可用或未导出 run_fight，无法执行梦魇聚落清理。")
    end

    local cleared = 0
    local total_absorbed = 0
    local unreachable_keys = {}
    local visit_counts = {}
    local death_counts = {}
    local capture_success = false
    om.task.watch("nightmare_cleared", 0, "已清理聚落数")
    om.task.watch("echo_absorbed", 0, "已吸收声骸数")

    local categories = {
      { keywords = { "残象聚落", "殘象聚落" }, y = 0.83, scroll_y = 0.8806, tag = "canxiang" },
      { keywords = { "梦魇祓除", "夢魘祓除", "梦魔祓除" }, y = 0.86, scroll_y = 0.54, tag = "mengyan" },
    }

    for round = 1, max_runs do
      om.task.check_cancelled()
      local picked = nil
      local picked_cat = nil

      for _, cat in ipairs(categories) do
        local ok_cat, snap = pcall(farm.open_material_category, cat.keywords, cat.y, cfg)
        if ok_cat and type(snap) == "table" then
          for page = 1, 2 do
            picked = find_pending_nightmare_row(snap.lines, target_name, unreachable_keys, visit_counts, cat.tag .. "_p" .. page)
            if picked ~= nil then
              picked_cat = cat
              break
            end
            if page == 1 then
              om.task.progress("聚落列表翻页扫描第 2 页")
              pcall(om.input.move, 0.973, cat.scroll_y)
              om.task.sleep(35)
              om.input.click(0.973, cat.scroll_y)
              om.task.sleep(850)
              snap = ui.capture_and_inspect()
              check_danger(snap.lines)
            end
          end
        end
        if picked ~= nil then
          break
        end
      end

      if picked == nil then
        if cleared == 0 then
          base.ensure_main({ esc = true, max_esc_attempts = 5 }, cfg)
          return {
            status = "skipped",
            message = "未检测到未完成的残象/梦魇聚落（均已完成或不可达），已跳过",
          }
        end
        break
      end

      visit_counts[picked.cache_key] = (visit_counts[picked.cache_key] or 0) + 1
      om.task.progress(string.format("前往残象聚落（%d/%d）：%s", round, max_runs, picked.title))
      om.task.log("info", "点击聚落「" .. picked.title .. "」的「" .. tostring(picked.button.text) .. "」")
      pcall(om.input.move, box_center_x(picked.button), box_center_y(picked.button))
      om.task.sleep(50)
      om.input.click_box(picked.button)
      om.task.sleep(850)

      local ok_enter, enter_err = pcall(farm.handle_travel_and_enter, cfg)
      if not ok_enter then
        if om.error_kind(enter_err) == "cancelled" then error(enter_err) end
        om.task.log("warn", "聚落「" .. picked.title .. "」未解锁或传送未落地，标记跳过该点：" .. tostring(enter_err))
        unreachable_keys[picked.cache_key] = true
        pcall(base.ensure_main, { esc = true, max_esc_attempts = 5 }, cfg)
        goto next_nightmare_round
      end

      local arena_snap = ui.capture_and_inspect()
      local entered_realm = arena_snap.in_realm == true
      if not entered_realm then
        for _ = 1, MAX_ENTRY_INTERACTIONS do
          local af <close> = om.window.capture()
          if ui.find_pick_up_f(af) == nil then break end
          om.input.key_press(cfg.interact_key or "F", 80)
          om.task.sleep(1000)
        end
        om.input.hold_key("W", 2200, function()
          om.input.click(0.5, 0.5, { button = "middle" })
          local wf <close> = om.window.capture()
          local in_c = combat.in_combat(wf)
          return not in_c
        end)
      else
        om.input.click(0.5, 0.5, { button = "middle" })
      end

      local pickup_teleports = 0
      for sub_round = 1, MAX_COMBAT_ROUNDS do
        om.task.check_cancelled()
        om.task.progress("清理残象聚落战斗中：" .. picked.title)
        local fight_res = combat.run_fight({
          max_duration_ms = 120000,
          team_preset = params.teamPreset,
          is_open_world = not entered_realm,
          stop_when = function(frame, lines)
            if capture_mode and frame ~= nil and has_echo_notification(frame) then
              capture_success = true
              return true
            end
            if type(lines) == "table" then
              return ui.has_any_text(lines, NIGHTMARE_DONE_KEYWORDS, false)
                or ui.has_any_text(lines, ABSORB_KEYWORDS, false)
            end
            return false
          end,
        })

        if type(fight_res) == "table" and fight_res.reason == "char_dead" then
          local d = (death_counts[picked.cache_key] or 0) + 1
          death_counts[picked.cache_key] = d
          pcall(base.teleport_to_heal, cfg)
          if d >= MAX_NEST_DEATHS then
            unreachable_keys[picked.cache_key] = true
            om.task.log("warn", string.format("聚落「%s」死亡达 %d 次，本次跳过", picked.title, d))
          end
          break
        end

        if capture_mode and capture_success then
          total_absorbed = total_absorbed + 1
          break
        end

        local absorbed = search_and_absorb_echo(cfg, 4, "Walk", entered_realm)
        if absorbed == 0 and not entered_realm and pickup_teleports < MAX_PICKUP_TELEPORTS and picked_cat ~= nil then
          pickup_teleports = pickup_teleports + 1
          om.task.log("info", string.format("未收到声骸，第 %d/%d 次重传送至当前聚落搜索", pickup_teleports, MAX_PICKUP_TELEPORTS))
          pcall(base.ensure_main, { esc = true, max_esc_attempts = 5 }, cfg)
          pcall(farm.open_material_category, picked_cat.keywords, picked_cat.y, cfg)
          pcall(om.input.click_box, picked.button)
          om.task.sleep(850)
          if pcall(farm.handle_travel_and_enter, cfg) then
            absorbed = search_and_absorb_echo(cfg, 4, "Yolo", false)
          end
        end
        total_absorbed = total_absorbed + absorbed
        if absorbed > 0 then
          capture_success = true
        end
        if capture_mode and capture_success then
          break
        end
        -- 若战后仍未再次进入战斗则结束本聚落循环。
        local check_f <close> = om.window.capture()
        local still_combat = combat.in_combat(check_f)
        if not still_combat or sub_round >= MAX_COMBAT_ROUNDS then
          break
        end
      end

      cleared = cleared + 1
      unreachable_keys[picked.cache_key] = true
      om.task.watch("nightmare_cleared", cleared, "已清理聚落数")
      om.task.watch("echo_absorbed", total_absorbed, "已吸收声骸数")

      if entered_realm then
        base.ensure_main({ esc = true, allow_in_realm = false, max_esc_attempts = 6 }, cfg)
      end
      if target_name ~= "" or (capture_mode and capture_success) then
        break
      end
      ::next_nightmare_round::
    end

    base.ensure_main({ esc = true, max_esc_attempts = 5 }, cfg)
    return {
      status = "success",
      message = string.format("残象聚落清理完成：共清理 %d 处，吸收声骸 %d 个", cleared, total_absorbed),
    }
  end)
end

--- 1:1 对应 OK-WW FarmEchoTask.manage_boss_parameters（已修复 Bug #7：不含 'Lady of the Sea'）。
local function resolve_boss_profile(boss_name, override_wait)
  local wait_sec = tonumber(override_wait) or 0
  if wait_sec == 0 then
    if boss_name == "Hyvatia" then
      wait_sec = 7
    elseif boss_name == "Sentry Construct" or boss_name == "Lioness of Glory" or boss_name == "Fallacy of No Return" then
      wait_sec = 5
    end
  end
  local bypass_end_wait = (boss_name == "Fenrico" or boss_name == "Fallacy of No Return" or boss_name == "Nameless Explorer")
  local treat_as_not_in_realm = (boss_name == "Nightmare: Hecate")
  local set_night = (boss_name == "Lorelei")
  return {
    combat_wait_time = wait_sec,
    bypass_end_wait = bypass_end_wait,
    treat_as_not_in_realm = treat_as_not_in_realm,
    set_night = set_night,
  }
end
M.resolve_boss_profile = resolve_boss_profile

--- 1:1 对应 OK-WW FarmEchoTask.realm_restart_state（避开重连弹窗）。
local function find_realm_restart_btn(frame)
  local lines_mid = om.vision.ocr(frame, { box = { x = 0.25, y = 0.48, w = 0.50, h = 0.15 } })
  if ui.has_any_text(lines_mid, RECONNECT_KEYWORDS, false) then
    return nil
  end
  local ok_c, hits = pcall(om.vision.find_template, frame, Labels.claim_cancel_button_hcenter_vcenter, { max_results = 1 })
  if ok_c and type(hits) == "table" and #hits > 0 then
    local btns = om.vision.ocr(frame, { box = { x = 0.22, y = 0.56, w = 0.23, h = 0.14 } })
    local matched = ui.find_all_text(btns, RECHALLENGE_KEYWORDS, false)
    if #matched == 1 then
      return matched[1]
    end
  end
  return nil
end

--- 1:1 对应 OK-WW FarmEchoTask.find_boss_check_mark（支持 0/90/180° 旋转 boss_no_check_mark）。
local function find_boss_check_mark(frame)
  local roi = { x = 0.30, y = 0.30, w = 0.40, h = 0.40 }
  local ok, hits = pcall(om.vision.find_template, frame, Labels.boss_check_mark, {
    box = roi,
    threshold = 0.8,
    max_results = 1,
  })
  if ok and type(hits) == "table" and #hits > 0 then
    return hits[1]
  end
  local ok_r, rhits = pcall(om.vision.match_rotated, frame, Labels.boss_no_check_mark, { 0, 90, 180 }, {
    box = roi,
    threshold = 0.7,
    max_results = 1,
  })
  if ok_r and type(rhits) == "table" and #rhits > 0 then
    return rhits[1]
  end
  return nil
end

--- 1:1 对应 OK-WW FarmEchoTask.check_boss_name。
local function detect_aim_boss()
  if base.game_lang() ~= "zh_CN" then
    return nil
  end
  local f <close> = om.window.capture()
  local lines = om.vision.ocr(f, { box = { x = 1269 / 3840, y = 10 / 2160, w = 1264 / 3840, h = 130 / 2160 } })
  for _, entry in ipairs(BOSS_DICT) do
    if ui.has_any_text(lines, entry.patterns, false) then
      return entry
    end
  end
  return nil
end

--- 导出任务：4C 首领声骸刷取（1:1 对齐 OK-WW FarmEchoTask.py，修复 Bug #7，严禁消耗波片）。
function M.run_farm_4c(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local boss_name = type(params.bossName) == "string" and params.bossName or ""
  local boss_profile_name = type(params.bossProfile) == "string" and params.bossProfile or "Other"
  local pickup_method = type(params.echoPickupMethod) == "string" and params.echoPickupMethod or "Walk"
  local max_runs = base.clamp_int(params.maxRuns, 5, 1, 50)
  local use_weekly_boss = params.category == "战歌重奏" or params.category == "zhange"
  local max_recovery_retries = base.clamp_int(params.maxRecoveryRetries, 3, 0, 5)
  local profile = resolve_boss_profile(boss_profile_name, params.combatWaitTime)

  return run_step_wrapper(step_id, "刷取 4C 首领声骸（不消耗波片）", function()
    local ready = om.window.ensure_ready()
    base.require_input_ready(ready)

    local combat = load_combat()
    if combat == nil then
      error("战斗模块 combat.lua 不可用或未导出 run_fight，无法执行 4C 首领刷取。")
    end

    local cat_keywords = use_weekly_boss and { "战歌重奏", "戰歌重奏" } or { "讨伐强敌", "討伐強敵" }
    local cat_y = use_weekly_boss and 0.61 or 0.49
    local runs_done = 0
    local total_absorbed = 0
    local recovery_retries = 0
    local last_night_change = 0
    local aim_boss = nil

    om.task.watch("echo_4c_runs", 0, "4C 击杀轮次")
    om.task.watch("echo_absorbed", 0, "已吸收声骸数")

    local round = 1
    while round <= max_runs do
      om.task.check_cancelled()
      local need_travel = true

      if round > 1 and use_weekly_boss then
        local cur = ui.capture_and_inspect()
        dismiss_forbidden_stamina_claim(cur, cfg)
        local rech = ui.find_text(cur.lines, RECHALLENGE_KEYWORDS, false)
        if rech == nil and cur.in_realm then
          om.input.key_press(cfg.back_key)
          om.task.sleep(900)
          local rf <close> = om.window.capture()
          rech = find_realm_restart_btn(rf)
          if rech == nil then
            cur = ui.capture_and_inspect()
            rech = ui.find_text(cur.lines, RECHALLENGE_KEYWORDS, false)
          end
        end
        if rech ~= nil then
          om.task.log("info", "战歌重奏点击「" .. tostring(rech.text) .. "」零波片原地重开下一轮")
          om.input.click_box(rech)
          om.task.sleep(2000)
          om.task.wait_until(function()
            return base.in_team_and_world(ui.capture_and_inspect())
          end, { timeout_ms = 60000, interval_ms = 450, stable_frames = 2 })
          need_travel = false
        end
      end

      if need_travel then
        farm.open_material_category(cat_keywords, cat_y, cfg)
        farm.find_and_enter_target(boss_name, 10, cfg)
      end

      -- Boss 特性：罗蕾莱每 660s 调一次夜间
      if profile.set_night and (last_night_change == 0 or (mono_sec() - last_night_change) > 660) then
        base.change_time_to_night()
        last_night_change = mono_sec()
      end

      if profile.combat_wait_time > 0 then
        om.task.sleep(math.floor(profile.combat_wait_time * 1000))
      end

      om.task.progress(string.format("4C 第 %d/%d 轮：接近并战斗", round, max_runs))
      om.input.hold_key("W", 700)
      om.task.sleep(300)

      if aim_boss == nil then
        local detected = detect_aim_boss()
        if detected ~= nil then
          aim_boss = detected.key
          om.task.log("info", "识别到 4C 首领：" .. aim_boss)
        end
      end

      local arena_snap = ui.capture_and_inspect()
      local in_realm = (not profile.treat_as_not_in_realm) and (arena_snap.in_realm == true)

      -- 大世界非副本内先尝试小地图朝 Boss 标点靠近
      if not in_realm then
        local mf <close> = om.window.capture()
        local angle = base.get_mini_map_turn_angle(mf, Labels.boss_check_mark_minimap, 0.5, -1, 1)
        if angle ~= nil and math.abs(angle) > 25 then
          om.input.key_press(angle > 0 and "D" or "A", math.min(600, math.floor(math.abs(angle) * 5)))
        end
      end

      local fight_res = combat.run_fight({
        max_duration_ms = 180000,
        team_preset = params.teamPreset,
        is_open_world = not in_realm,
        stop_when = function(_frame, lines)
          local cur_lines = type(lines) == "table" and lines or ui.capture_and_inspect().lines
          if ui.has_any_text(cur_lines, ABSORB_KEYWORDS, false) then return true end
          if ui.has_any_text(cur_lines, STAMINA_CLAIM_FORBIDDEN, false) then return true end
          return ui.has_any_text(cur_lines, { "重新挑战", "退出副本", "挑战成功" }, false)
        end,
      })

      if type(fight_res) == "table" and fight_res.reason == "char_dead" then
        recovery_retries = recovery_retries + 1
        pcall(base.teleport_to_heal, cfg)
        if recovery_retries >= max_recovery_retries then
          om.task.log("warn", string.format("4C 首领死亡恢复已达上限 %d 次，停止刷取", max_recovery_retries))
          break
        end
        om.task.log("warn", string.format("4C 第 %d 轮阵亡已回血，第 %d/%d 次重新传送续刷（不计入轮次）", round, recovery_retries, max_recovery_retries))
        goto continue_4c_round
      end

      -- 战斗结束后强制拦截任何消耗波片领奖框，仅吸收声骸
      local after_fight = ui.capture_and_inspect()
      dismiss_forbidden_stamina_claim(after_fight, cfg)

      local absorbed = search_and_absorb_echo(cfg, 4, pickup_method, in_realm)
      runs_done = runs_done + 1
      total_absorbed = total_absorbed + absorbed
      om.task.watch("echo_4c_runs", runs_done, "4C 击杀轮次")
      om.task.watch("echo_absorbed", total_absorbed, "已吸收声骸数")
      round = round + 1

      if not profile.bypass_end_wait and absorbed > 0 and not in_realm then
        local cf <close> = om.window.capture()
        local _ = find_boss_check_mark(cf)
      end
      ::continue_4c_round::
    end

    base.ensure_main({ esc = true, max_esc_attempts = 6 }, cfg)
    return {
      status = "success",
      message = string.format(
        "4C 首领刷取完成（目标=%s）：共 %d 轮，吸收声骸 %d 个（全程零波片消耗）",
        boss_name ~= "" and boss_name or (boss_profile_name ~= "Other" and boss_profile_name or "首项"),
        runs_done,
        total_absorbed
      ),
    }
  end)
end

--- 1:1 移植自 OK-WW MergeEchoTask.py（必须存在 1000 弃置弹窗，且仅在检测到 100/100 满批时执行融合）。
local function has_discard_merge_dialog(frame)
  local ok, hits = pcall(om.vision.find_template, frame, {
    Labels.cancel_button_hcenter_vcenter,
    Labels.cancel_button_highlight_hcenter_vcenter,
  }, { max_results = 1 })
  return ok and type(hits) == "table" and #hits > 0
end

local function open_merge_page()
  om.input.click(0.602, 0.124)
  om.task.sleep(500)
  om.input.click(0.520, 0.904)
  om.task.sleep(2000)
  om.input.click(0.041, 0.918)
  om.task.sleep(1000)
  om.input.click(0.826, 0.840)
  om.task.sleep(500)
  om.input.click(0.717, 0.204)
  om.task.sleep(500)
  om.input.click(0.041, 0.918)
  om.task.sleep(500)
end

local function merge_full_batch()
  om.input.click(0.310, 0.915)
  om.task.sleep(500)
  local ok_sel, sel_hit = om.task.wait_until(function()
    local f <close> = om.window.capture()
    local ok_m, hits = pcall(om.vision.find_template, f, Labels.echo_select_all, {
      h_variance = 0.3,
      max_results = 1,
    })
    if ok_m and type(hits) == "table" and #hits > 0 then
      return hits[1]
    end
    return false
  end, { timeout_ms = 10000, interval_ms = 250, stable_frames = 1 })
  if not ok_sel or type(sel_hit) ~= "table" then
    om.task.log("info", "未找到全选按钮（echo_select_all），结束融合")
    return false
  end
  om.input.click_box(sel_hit)
  om.task.sleep(1000)

  local f_cnt <close> = om.window.capture()
  local lines = om.vision.ocr(f_cnt, { box = { x = 0.670, y = 0.660, w = 0.225, h = 0.298 } })
  local full_batch = false
  for _, ln in ipairs(lines or {}) do
    local c = ui.compact(ln.text)
    if c:match("100/100") ~= nil then
      full_batch = true
      break
    end
  end
  if not full_batch then
    om.task.log("info", "所有 100/100 满批已弃置声骸已融合完毕")
    return false
  end

  om.input.click(0.782, 0.910)
  om.task.wait_until(function()
    return ui.click_skip_dialog_confirm()
  end, { timeout_ms = 2500, interval_ms = 200, stable_frames = 1 })
  om.task.sleep(3000)
  om.input.click(0.496, 0.972)
  om.task.sleep(1000)
  return true
end

function M.run_merge_echo(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local max_batches = base.clamp_int(params.maxBatches, 50, 1, 50)
  local notify_if_not_enough = params.notifyIfNotEnough ~= false

  return run_step_wrapper(step_id, "执行声骸弃置融合（OK-WW 1000 弃置 / 100 满批）", function()
    local ready = om.window.ensure_ready()
    base.require_input_ready(ready)

    base.ensure_main({ esc = true }, cfg)
    local bag_key = cfg.bag_key or "B"
    om.input.key_press(bag_key, 80)

    local left_world = om.task.wait_until(function()
      return not base.in_team_and_world(ui.capture_and_inspect())
    end, { timeout_ms = 5000, interval_ms = 250, stable_frames = 1 })
    if not left_world then
      om.notify("error", "声骸融合", "无法使用快捷键 " .. bag_key .. " 打开背包")
      return { status = "unknown", message = "无法使用快捷键 " .. bag_key .. " 打开背包" }
    end
    om.task.sleep(3000)

    local df <close> = om.window.capture()
    if not has_discard_merge_dialog(df) then
      local msg = "未检测到 1000 弃置声骸融合提示弹窗（需至少 1000 个已弃置声骸），已零提交跳过"
      if notify_if_not_enough then
        om.notify("warn", "声骸融合", msg)
      end
      base.ensure_main({ esc = true, max_esc_attempts = 5 }, cfg)
      return { status = "skipped", message = msg }
    end

    base.click_dialog_left_button(df)
    om.task.sleep(2000)
    om.input.click(0.034, 0.293)
    om.task.sleep(1000)
    om.input.click(0.580, 0.911)
    om.task.sleep(4000)

    open_merge_page()

    local batches_done = 0
    om.task.watch("echo_merge_batches", 0, "已融合批数")
    while batches_done < max_batches do
      om.task.check_cancelled()
      if not merge_full_batch() then
        break
      end
      batches_done = batches_done + 1
      om.task.watch("echo_merge_batches", batches_done, "已融合批数")
    end

    base.ensure_main({ esc = true, max_esc_attempts = 5 }, cfg)
    return {
      status = "success",
      message = string.format("声骸弃置融合完成：共融合 %d 批（每批 100 个）", batches_done),
    }
  end)
end

return M
