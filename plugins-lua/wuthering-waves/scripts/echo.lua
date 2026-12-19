-- 鸣潮声骸刷取与弃置融合模块：梦魇/残象聚落、4C 首领刷取（零波片消耗）与声骸弃置融合强保护。

local base = require("base")
local ui = require("ui")
local farm = require("farm")

local M = {}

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

-- 声骸融合强保护冲突词：任意命中即零提交直接报错停止。
local MERGE_LOCK_CONFLICT_KEYWORDS = {
  "已锁定",
  "已鎖定",
  "已装备",
  "已裝備",
  "未弃置",
  "未棄置",
  "五星锁定",
  "锁定中",
  "正在装备",
  "角色已装备",
  "含锁定",
}

local MERGE_DISCARD_FILTER_KEYWORDS = {
  "已弃置",
  "已棄置",
  "弃置",
  "棄置",
}

local function load_combat()
  local ok, mod = pcall(require, "combat")
  if ok and type(mod) == "table" and type(mod.run_fight) == "function" then
    return mod
  end
  return nil
end

local function is_fast_mode(cfg)
  return (cfg and cfg.step_timeout_ms or 12000) < 5000
end

local function wait_short(cfg, normal_ms)
  om.task.sleep(is_fast_mode(cfg) and cfg.sample_interval_ms or normal_ms)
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
    wait_short(cfg, 600)
    return true
  end
  return false
end

--- 在大世界场地中寻找「吸收」提示并按 F 吸收声骸（1:1 参考 OK-WW walk_find_echo + run_in_circle_to_find_echo，绝不点击波片领奖）。
local function search_and_absorb_echo(cfg, max_steps)
  local steps = base.clamp_int(max_steps, 4, 1, 8)
  local absorbed = 0
  local fast = is_fast_mode(cfg)
  local interact_key = cfg.interact_key or "F"

  local function try_absorb_current()
    local snap = ui.capture_and_inspect()
    check_danger(snap.lines)
    if dismiss_forbidden_stamina_claim(snap, cfg) then
      snap = ui.capture_and_inspect()
    end
    local has_absorb = ui.has_any_text(snap.lines, ABSORB_KEYWORDS, false)
    if not has_absorb and not fast then
      local frame <close> = om.window.capture()
      if ui.find_f_with_text(frame, ABSORB_KEYWORDS, { scroll_if_below = true }) ~= nil then
        has_absorb = true
      end
    end
    if has_absorb then
      om.task.progress("检测到声骸吸收提示，按 " .. interact_key .. " 吸收")
      om.task.log("info", "检测到「吸收」交互提示，按 " .. interact_key .. " 吸收声骸")
      om.input.key_press(interact_key, 80)
      wait_short(cfg, 800)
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

  if fast then
    for i = 1, steps do
      om.task.check_cancelled()
      if not try_absorb_current() and i < steps then
        om.input.hold_key("W", 150)
        wait_short(cfg, 350)
      end
    end
    return absorbed
  end

  -- 1. 原地直接检查
  if try_absorb_current() then
    return absorbed
  end

  -- 2. 1:1 参考 OK-WW BaseWWTask.walk_find_echo + BaseCombatTask.run_in_circle_to_find_echo：
  -- 边按方向键边轮询 pick_up_f 模板，一旦出现 [F] 立即抬键停步，防止冲过声骸。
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
      break
    end
  end

  return absorbed
end

--- 解析残象聚落 / 梦魇祓除当前页中的未完成目标行（1:1 参考 OK-WW NightmareNestTask.find_nest：识别 0/36、0/24、0/48、0/41 及已完成文本，跳过不可达缓存）。
local function find_pending_nightmare_row(lines, want_name, unreachable_keys, tab_tag)
  if type(lines) ~= "table" then
    return nil
  end
  local want = type(want_name) == "string" and ui.compact(want_name) or ""
  unreachable_keys = type(unreachable_keys) == "table" and unreachable_keys or {}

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

    for _, line in ipairs(lines) do
      if type(line) == "table" and math.abs(box_center_y(line) - y) <= 0.085 then
        local c = ui.compact(line.text)
        if ui.has_any_text({ line }, NIGHTMARE_DONE_KEYWORDS, false) then
          done = true
        end
        -- 识别「已击败残象：X/Y」或「X/36」进度：X >= Y 视为今日已清理完毕（1:1 对齐 NightmareNestTask.py:239 & CultivationTask.py:71）
        local cur_n, tot_n = c:match("(%d+)/(%d+)")
        if cur_n ~= nil and tot_n ~= nil then
          local cn, tn = tonumber(cur_n), tonumber(tot_n)
          if cn ~= nil and tn ~= nil and tn >= 10 and cn >= tn then
            done = true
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
    local cache_key = tostring(tab_tag or "nest") .. ":" .. ui.compact(title):gsub("[%d/／:：]+", "")
    if not done and name_matched and not unreachable_keys[cache_key] then
      return {
        title = title,
        button = btn,
        cache_key = cache_key,
      }
    end
  end

  return nil
end

--- 导出任务：梦魇/残象聚落刷取（1:1 参考 OK-WW NightmareNestTask：覆盖残象聚落 + 梦魇祓除两页滚动条扫描、不可达跳过、进场接敌、吸收与副本退出）。
function M.run_farm_nightmare(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local target_name = type(params.targetName) == "string" and params.targetName or ""
  local max_runs = base.clamp_int(params.maxRuns, 5, 1, 20)
  local fast = is_fast_mode(cfg)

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
    om.task.watch("nightmare_cleared", 0, "已清理聚落数")
    om.task.watch("echo_absorbed", 0, "已吸收声骸数")

    local categories = fast
      and { { keywords = { "残象聚落", "殘象聚落" }, y = 0.74, scroll_y = 0.8806, tag = "canxiang" } }
      or {
        { keywords = { "残象聚落", "殘象聚落" }, y = 0.74, scroll_y = 0.8806, tag = "canxiang" },
        { keywords = { "梦魇祓除", "夢魘祓除", "梦魔祓除" }, y = 0.84, scroll_y = 0.54, tag = "mengyan" },
      }

    for round = 1, max_runs do
      om.task.check_cancelled()
      local picked = nil

      for _, cat in ipairs(categories) do
        local ok_cat, snap = pcall(farm.open_material_category, cat.keywords, cat.y, cfg)
        if ok_cat and type(snap) == "table" then
          for page = 1, 2 do
            picked = find_pending_nightmare_row(snap.lines, target_name, unreachable_keys, cat.tag .. "_p" .. page)
            if picked ~= nil then
              break
            end
            if page == 1 then
              om.task.progress("聚落列表翻页扫描第 2 页")
              if fast then
                om.input.scroll(0.66, 0.55, -6)
                wait_short(cfg, 700)
              else
                pcall(om.input.move, 0.973, cat.scroll_y)
                om.task.sleep(35)
                om.input.click(0.973, cat.scroll_y)
                wait_short(cfg, 850)
              end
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

      om.task.progress(string.format("前往残象聚落（%d/%d）：%s", round, max_runs, picked.title))
      om.task.log("info", "点击聚落「" .. picked.title .. "」的「" .. tostring(picked.button.text) .. "」")
      pcall(om.input.move, box_center_x(picked.button), box_center_y(picked.button))
      if not fast then om.task.sleep(50) end
      om.input.click_box(picked.button)
      wait_short(cfg, 850)

      local ok_enter, enter_err = pcall(farm.handle_travel_and_enter, cfg)
      if not ok_enter then
        if om.error_kind(enter_err) == "cancelled" then
          error(enter_err)
        end
        -- 1:1 参考 NightmareNestTask._travel_to_nest_or_skip：未解锁或传送灰色不可达时记入黑名单跳过，绝不卡死整轮任务。
        om.task.log("warn", "聚落「" .. picked.title .. "」未解锁或传送未落地，标记跳过该点：" .. tostring(enter_err))
        unreachable_keys[picked.cache_key] = true
        pcall(base.ensure_main, { esc = true, max_esc_attempts = 5 }, cfg)
        goto next_nightmare_round
      end

      local arena_snap = ui.capture_and_inspect()
      local entered_realm = arena_snap.in_realm == true
      if not fast and not entered_realm then
        -- 1:1 参考 NightmareNestTask.py:102-106：大世界传送落地后若有 [F] 启动交互先按 F，再向 W 走近怪群并中键锁敌。
        if arena_snap.has_pick_up_f then
          om.input.key_press(cfg.interact_key or "F", 80)
          om.task.sleep(1000)
        end
        om.input.hold_key("W", 2200, function()
          om.input.click(0.5, 0.5, { button = "middle" })
          local wf <close> = om.window.capture()
          return not (type(combat.is_in_combat) == "function" and combat.is_in_combat(wf))
        end)
      elseif not fast then
        om.input.click(0.5, 0.5, { button = "middle" })
      end

      om.task.progress("清理残象聚落战斗中：" .. picked.title)
      combat.run_fight({
        max_duration_ms = 120000,
        team_preset = params.teamPreset,
        is_open_world = not entered_realm,
        stop_when = function(_frame, lines)
          if fast then
            local cur_lines = type(lines) == "table" and lines or ui.capture_and_inspect().lines
            return ui.has_any_text(cur_lines, ABSORB_KEYWORDS, false)
              or ui.has_any_text(cur_lines, NIGHTMARE_DONE_KEYWORDS, false)
          end
          if type(lines) == "table" then
            return ui.has_any_text(lines, NIGHTMARE_DONE_KEYWORDS, false)
          end
          return false
        end,
      })

      local absorbed = search_and_absorb_echo(cfg, 4)
      cleared = cleared + 1
      total_absorbed = total_absorbed + absorbed
      unreachable_keys[picked.cache_key] = true
      om.task.watch("nightmare_cleared", cleared, "已清理聚落数")
      om.task.watch("echo_absorbed", total_absorbed, "已吸收声骸数")

      -- 1:1 参考 NightmareNestTask.py:160：通过编队进本的聚落实例需按 ESC 确认退本后再开下一轮 F2。
      if entered_realm and not fast then
        base.ensure_main({ esc = true, allow_in_realm = false, max_esc_attempts = 6 }, cfg)
      end

      -- 指定单一目标时完成一次即可退出
      if target_name ~= "" then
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

--- 导出任务：4C 首领声骸刷取（严禁点击消耗波片领取奖励按钮）。
function M.run_farm_4c(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local boss_name = type(params.bossName) == "string" and params.bossName or ""
  local max_runs = base.clamp_int(params.maxRuns, 5, 1, 50)
  local use_weekly_boss = params.category == "战歌重奏" or params.category == "zhange"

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

    om.task.watch("echo_4c_runs", 0, "4C 击杀轮次")
    om.task.watch("echo_absorbed", 0, "已吸收声骸数")

    for round = 1, max_runs do
      om.task.check_cancelled()

      -- 每轮通过索拉指南定位首领并传送进入；副本内（如战歌重奏 0 波片刷 4C，参考 FarmEchoTask.py:170-177）直接按 ESC -> 点击左侧「重新挑战」原地重开。
      local need_travel = true
      if round > 1 and use_weekly_boss then
        local cur = ui.capture_and_inspect()
        dismiss_forbidden_stamina_claim(cur, cfg)
        local rech = ui.find_text(cur.lines, { "重新挑战", "再次挑战" }, false)
        if rech == nil and not is_fast_mode(cfg) and cur.in_realm then
          om.input.key_press(cfg.back_key)
          wait_short(cfg, 900)
          cur = ui.capture_and_inspect()
          rech = ui.find_text(cur.lines, { "重新挑战", "再次挑战" }, false)
        end
        if rech ~= nil then
          om.task.log("info", "战歌重奏点击「" .. tostring(rech.text) .. "」零波片原地重开下一轮")
          om.input.click_box(rech)
          wait_short(cfg, 2000)
          if not is_fast_mode(cfg) then
            om.task.wait_until(function()
              return base.in_team_and_world(ui.capture_and_inspect())
            end, { timeout_ms = 60000, interval_ms = 450, stable_frames = 2 })
          end
          need_travel = false
        end
      end

      if need_travel then
        farm.open_material_category(cat_keywords, cat_y, cfg)
        farm.find_and_enter_target(boss_name, 10, cfg)
      end

      -- 进入场地后小步靠近触发首领仇恨
      om.task.progress(string.format("4C 第 %d/%d 轮：接近并战斗", round, max_runs))
      om.input.hold_key("W", is_fast_mode(cfg) and 150 or 700)
      wait_short(cfg, 300)

      combat.run_fight({
        max_duration_ms = 180000,
        team_preset = params.teamPreset,
        stop_when = function(_frame, lines)
          local cur_lines = type(lines) == "table" and lines or ui.capture_and_inspect().lines
          if ui.has_any_text(cur_lines, ABSORB_KEYWORDS, false) then
            return true
          end
          if ui.has_any_text(cur_lines, STAMINA_CLAIM_FORBIDDEN, false) then
            return true
          end
          return ui.has_any_text(cur_lines, { "重新挑战", "退出副本", "挑战成功" }, false)
        end,
      })

      -- 战斗结束后强制拦截任何消耗波片领奖框，仅吸收声骸
      local after_fight = ui.capture_and_inspect()
      dismiss_forbidden_stamina_claim(after_fight, cfg)

      local absorbed = search_and_absorb_echo(cfg, 4)
      runs_done = runs_done + 1
      total_absorbed = total_absorbed + absorbed
      om.task.watch("echo_4c_runs", runs_done, "4C 击杀轮次")
      om.task.watch("echo_absorbed", total_absorbed, "已吸收声骸数")
    end

    base.ensure_main({ esc = true, max_esc_attempts = 6 }, cfg)
    return {
      status = "success",
      message = string.format(
        "4C 首领刷取完成（目标=%s）：共 %d 轮，吸收声骸 %d 个（全程零波片消耗）",
        boss_name ~= "" and boss_name or "首项",
        runs_done,
        total_absorbed
      ),
    }
  end)
end

--- 声骸融合强保护核对：任意锁定/已装备/未弃置冲突或未确认弃置筛选生效时直接报错停止。
local function assert_merge_safety(lines, stage_label)
  check_danger(lines)
  local conflict = ui.find_text(lines, MERGE_LOCK_CONFLICT_KEYWORDS, false)
  if conflict ~= nil then
    error(string.format(
      "声骸融合强保护触发（%s）：检测到保护冲突词「%s」，已零提交停止！",
      tostring(stage_label),
      tostring(conflict.text)
    ))
  end
  if not ui.has_any_text(lines, MERGE_DISCARD_FILTER_KEYWORDS, false) then
    error(string.format(
      "声骸融合强保护触发（%s）：未能确认「已弃置」筛选已生效，为保护正常声骸已零提交停止！",
      tostring(stage_label)
    ))
  end
end

--- 打开背包 -> 声骸 -> 数据融合界面；若当前已在数据融合界面则直接返回。
local function open_echo_merge_screen(cfg)
  local init_snap = ui.capture_and_inspect()
  check_danger(init_snap.lines)
  if ui.has_any_text(init_snap.lines, { "数据融合", "數據融合", "批量放入" }, false) then
    return init_snap
  end

  base.ensure_main({ esc = true }, cfg)

  local bag_key = cfg.bag_key or "B"
  om.task.progress("打开背包进入声骸数据融合")
  om.task.log("info", "按 " .. bag_key .. " 打开背包")
  om.input.key_press(bag_key)
  wait_short(cfg, 1000)

  local snap = ui.capture_and_inspect()
  check_danger(snap.lines)

  -- 若 B 键未打开背包，尝试按 ESC 打开终端菜单点击「背包」或「数据坞」。
  if base.in_team_and_world(snap) then
    om.task.log("warn", "按 B 未离开大世界，尝试按 ESC 打开终端菜单")
    om.input.key_press(cfg.back_key)
    wait_short(cfg, 900)
    snap = ui.capture_and_inspect()
    local bag_btn = ui.find_text(snap.lines, { "数据坞", "背包" }, false)
    if bag_btn ~= nil then
      om.input.click_box(bag_btn)
      wait_short(cfg, 900)
      snap = ui.capture_and_inspect()
    end
  end

  -- 若在背包页，切换到「声骸」分页。
  local echo_tab = ui.find_text(snap.lines, { "声骸", "聲骸" }, false)
  if echo_tab ~= nil and not ui.has_any_text(snap.lines, { "数据融合", "數據融合", "批量放入" }, false) then
    om.task.log("info", "点击「" .. tostring(echo_tab.text) .. "」分页")
    om.input.click_box(echo_tab)
    wait_short(cfg, 800)
    snap = ui.capture_and_inspect()
    check_danger(snap.lines)
  end

  -- 进入「数据融合」界面。
  local merge_entry = ui.find_text(snap.lines, { "数据融合", "數據融合", "融合", "数据坞" }, false)
  if merge_entry ~= nil and not ui.has_any_text(snap.lines, { "批量放入" }, false) then
    om.task.log("info", "进入「" .. tostring(merge_entry.text) .. "」")
    om.input.click_box(merge_entry)
    wait_short(cfg, 900)
    snap = ui.capture_and_inspect()
    check_danger(snap.lines)
  end

  return snap
end

--- 导出任务：声骸弃置融合（带强保护核对，绝不融合锁定/已装备/未弃置声骸）。
function M.run_merge_echo(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local max_batches = base.clamp_int(params.maxBatches, 5, 1, 50)

  return run_step_wrapper(step_id, "执行声骸弃置融合（强保护模式）", function()
    local ready = om.window.ensure_ready()
    base.require_input_ready(ready)

    local snap = open_echo_merge_screen(cfg)

    -- 1. 若尚未选中「已弃置」筛选，尝试点击筛选并选择「已弃置」。
    if not ui.has_any_text(snap.lines, MERGE_DISCARD_FILTER_KEYWORDS, false) then
      local filter_btn = ui.find_text(snap.lines, { "筛选", "篩選" }, false)
      if filter_btn ~= nil then
        om.task.progress("开启已弃置筛选")
        om.task.log("info", "点击「" .. tostring(filter_btn.text) .. "」设置已弃置筛选")
        om.input.click_box(filter_btn)
        wait_short(cfg, 600)
        snap = ui.capture_and_inspect()
        check_danger(snap.lines)
      end

      local discard_opt = ui.find_text(snap.lines, MERGE_DISCARD_FILTER_KEYWORDS, false)
      if discard_opt ~= nil then
        om.task.log("info", "选择筛选条件「" .. tostring(discard_opt.text) .. "」")
        om.input.click_box(discard_opt)
        wait_short(cfg, 500)
        local confirm_filter = ui.find_text(snap.lines, { "确认", "确定" }, true)
        if confirm_filter ~= nil then
          om.input.click_box(confirm_filter)
          wait_short(cfg, 600)
        end
        snap = ui.capture_and_inspect()
      end
    end

    -- 2. 融合前首次强保护核对（未确认弃置筛选或存在保护冲突直接零提交报错）
    assert_merge_safety(snap.lines, "准备批量放入前")

    local batches_done = 0
    om.task.watch("echo_merge_batches", 0, "已融合批数")

    for batch = 1, max_batches do
      om.task.check_cancelled()
      snap = ui.capture_and_inspect()
      assert_merge_safety(snap.lines, string.format("第 %d 批放入前", batch))

      -- 点击「批量放入」
      local batch_put_btn = ui.find_text(snap.lines, { "批量放入", "一键放入" }, false)
      if batch_put_btn == nil then
        if batches_done == 0 then
          error("未定位到「批量放入」按钮，已零提交停止。")
        end
        break
      end

      om.task.progress(string.format("声骸融合第 %d/%d 批：批量放入已弃置声骸", batch, max_batches))
      om.input.click_box(batch_put_btn)
      wait_short(cfg, 700)

      -- 放入后提交前二次强保护核对
      local pre_submit = ui.capture_and_inspect()
      assert_merge_safety(pre_submit.lines, string.format("第 %d 批提交前", batch))

      if ui.has_any_text(pre_submit.lines, { "数量不足", "无可放入", "不足5个", "没有可放入" }, false) then
        if batches_done == 0 then
          base.ensure_main({ esc = true, max_esc_attempts = 5 }, cfg)
          return {
            status = "skipped",
            message = "已弃置声骸数量不足以进行融合，已跳过",
          }
        end
        om.task.log("info", "已弃置声骸数量不足，结束后续批次")
        break
      end

      local submit_btn = ui.find_text(pre_submit.lines, { "数据融合", "确认融合", "融合" }, false)
      if submit_btn == nil then
        if batches_done == 0 then
          error("批量放入后未找到融合提交按钮，已停止。")
        end
        break
      end

      om.task.log("info", string.format("第 %d 批强保护核对通过，点击「%s」", batch, tostring(submit_btn.text)))
      om.input.click_box(submit_btn)

      -- 不可逆操作必须核对融合奖励弹窗回执；缺回执 mark_unknown 停止不重放。
      local got_receipt = om.task.wait_until(function()
        local cur = ui.capture_and_inspect()
        check_danger(cur.lines)
        return cur.scene == "reward_popup"
          or ui.has_any_text(cur.lines, { "获得声骸", "融合成功", "获得物品" }, false)
      end, {
        timeout_ms = cfg.step_timeout_ms,
        interval_ms = cfg.sample_interval_ms,
        stable_frames = 1,
      })

      if not got_receipt then
        return {
          status = "unknown",
          message = string.format("第 %d 批声骸融合已点击提交，但未能核实奖励弹窗回执，为防重复提交已停止", batch),
        }
      end

      local dismissed = ui.dismiss_reward_popup(cfg.back_key, {
        timeout_ms = cfg.step_timeout_ms,
        interval_ms = cfg.sample_interval_ms,
      })
      if not dismissed then
        return {
          status = "unknown",
          message = string.format("第 %d 批声骸融合收到弹窗回执，但未能关闭确认界面状态，已停止", batch),
        }
      end

      batches_done = batches_done + 1
      om.task.watch("echo_merge_batches", batches_done, "已融合批数")
      wait_short(cfg, 600)
    end

    base.ensure_main({ esc = true, max_esc_attempts = 5 }, cfg)
    return {
      status = "success",
      message = string.format("声骸弃置融合完成：共安全融合 %d 批", batches_done),
    }
  end)
end

return M
