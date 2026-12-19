-- 鸣潮常驻辅助模块：自动战斗、安全拾取交互、剧情跳过、月卡关闭与快速旅行确认。

local base = require("base")
local Labels = require("labels")
local pre = require("preprocess")
local ui = require("ui")

local M = {}

local function mono_sec()
  return om.task.monotonic_ms() / 1000.0
end

local DEFAULT_PICKUP_WHITELIST = { "吸收", "Absorb" }
local DEFAULT_PICKUP_BLACKLIST = "开始合成,领取奖励,Claim,合成台,开始烹饪,退出,离开,坐下,烹饪,合成,商店,购买,兑换,消耗,提交,挑战,进入"

local SKIP_DIALOG_KEYWORDS = {
  "跳过",
  "跳過",
}

local SKIP_CONFIRM_HINTS = {
  "是否跳过",
  "跳过当前剧情",
  "跳过剧情",
  "跳過當前劇情",
}

local TRAVEL_KEYWORDS = {
  "快速旅行",
  "传送",
  "傳送",
}

local COMBAT_STATE_HINTS = {
  "闪避",
  "逆势回击",
  "处决",
  "共鸣解放",
  "破韧",
}

local function load_combat()
  local ok, mod = pcall(require, "combat")
  if ok and type(mod) == "table" then
    return mod
  end
  return nil
end

--- 将逗号（中英文）分隔的词表字符串拆分为去空白词表。
local function parse_word_list(raw, fallback)
  local list = {}
  if type(raw) == "table" then
    for _, token in ipairs(raw) do
      if type(token) == "string" then
        local c = ui.compact(token)
        if c ~= "" then list[#list + 1] = c end
      end
    end
    if #list > 0 then return list end
  end
  local text = (type(raw) == "string" and raw ~= "") and raw or fallback
  local normalized = text:gsub("，", ","):gsub(";", ","):gsub("；", ",")
  for token in normalized:gmatch("[^,]+") do
    local c = ui.compact(token)
    if c ~= "" then
      list[#list + 1] = c
    end
  end
  return list
end

local function clamped_box(x, y, w, h)
  local nx = math.max(0.0, math.min(1.0, x))
  local ny = math.max(0.0, math.min(1.0, y))
  local nw = math.max(0.001, math.min(1.0 - nx, w))
  local nh = math.max(0.001, math.min(1.0 - ny, h))
  return { x = nx, y = ny, w = nw, h = nh }
end

--- 1:1 移植自 OK-WW AutoPickTask.py：连按 3 次 F（间隔 200ms），每次前检查取消。
local function send_pick_fs(interact_key)
  for i = 1, 3 do
    if om.task.is_cancelled() then return end
    om.input.key_press(interact_key)
    if i < 3 then
      om.task.sleep(200)
    else
      om.task.sleep(200)
    end
  end
end

--- 1:1 移植自 OK-WW AutoPickTask.py：
-- 1. 检测 pick_up_f_hcenter_vcenter（threshold=0.8），白度 f_white_color >= 0.5（最多等待 1s）；
-- 2. 若左侧图标命中 pick_up_xinyao_icon（threshold=0.8），跳过；
-- 3. 若出现 dialog_3_dots（threshold=0.6），仅白名单（默认 吸收/Absorb）按 F；
-- 4. 否则黑名单过滤（开始合成/领取奖励/Claim/合成台/开始烹饪 等），未命中则 3× F 拾取。
local function try_auto_pick(whitelist, blacklist, interact_key)
  local start = mono_sec()
  while (mono_sec() - start) < 1.0 do
    if om.task.is_cancelled() then return false, nil end
    local pf <close> = om.window.capture()
    local f_hit = ui.find_pick_up_f(pf)
    if f_hit == nil then
      return false, nil
    end
    local ok_pct, pct = pcall(om.vision.color_percent, pf, f_hit, pre.F_WHITE_COLOR)
    if not ok_pct or type(pct) ~= "number" or pct < 0.5 then
      om.task.sleep(30)
    else
      local icon_search = clamped_box(f_hit.x + f_hit.w * 2.0, f_hit.y - f_hit.h, f_hit.w * 4.0, f_hit.h * 2.0)
      local ok_xy, xy_hits = pcall(om.vision.find_template, pf, Labels.pick_up_xinyao_icon, {
        box = icon_search,
        threshold = 0.8,
        max_results = 1,
      })
      if ok_xy and type(xy_hits) == "table" and #xy_hits > 0 then
        return false, nil
      end

      local dialog_search = clamped_box(f_hit.x + f_hit.w * 3.0, f_hit.y - f_hit.h, f_hit.w * 2.0, f_hit.h * 2.0)
      local ok_d, d_hits = pcall(om.vision.find_template, pf, Labels.dialog_3_dots, {
        box = dialog_search,
        threshold = 0.6,
        max_results = 1,
      })
      local is_dialog = ok_d and type(d_hits) == "table" and #d_hits > 0

      if is_dialog then
        if #whitelist > 0 then
          local hit_w = ui.find_f_with_text(pf, whitelist, { no_poll = true, scroll_if_below = false })
          if hit_w ~= nil then
            om.task.log("debug", "常驻辅助：对话白名单命中「" .. tostring(hit_w.text) .. "」，执行 3×" .. interact_key)
            send_pick_fs(interact_key)
            return true, tostring(hit_w.text)
          end
        end
        om.task.sleep(30)
      else
        if #blacklist > 0 then
          local hit_b = ui.find_f_with_text(pf, blacklist, { no_poll = true, scroll_if_below = false })
          if hit_b ~= nil then
            om.task.log("debug", "常驻辅助：交互黑名单拦截「" .. tostring(hit_b.text) .. "」")
            return false, nil
          end
        end
        om.task.log("debug", "常驻辅助：安全拾取命中 [F]，执行 3×" .. interact_key)
        send_pick_fs(interact_key)
        return true, "pick_up_f"
      end
    end
  end
  return false, nil
end

--- 1:1 移植自 OK-WW SkipDialogTask.skip_message。
local function try_skip_message(frame)
  local ok_m, m_hits = pcall(om.vision.find_template, frame, Labels.message, {
    h_variance = 0.15,
    max_results = 1,
  })
  if not ok_m or type(m_hits) ~= "table" or #m_hits == 0 then
    return nil
  end
  local ok_d, d_hits = pcall(om.vision.find_template, frame, Labels.message_dialog, {
    h_variance = 0.2,
    v_variance = 0.4,
    max_results = 1,
  })
  if not ok_d or type(d_hits) ~= "table" or #d_hits == 0 then
    return nil
  end
  local md = d_hits[1]
  return {
    x = md.x,
    y = math.min(0.98, md.y + 2.5 * md.h),
    w = math.min(1.0 - md.x, 0.63),
    h = md.h,
    text = "message_dialog",
  }
end

--- 检测当前是否处于大世界/副本交战状态（调用 combat.detect_world_combat 正向判定，避免逛街误触）。
local function detect_in_combat(combat, snap)
  if combat ~= nil and type(combat.detect_world_combat) == "function" then
    local ok, res = pcall(combat.detect_world_combat, snap)
    if ok then
      return res == true
    end
  end
  if type(snap) ~= "table" or not base.in_team_and_world(snap) then
    return false
  end
  if ui.has_any_text(snap.lines, COMBAT_STATE_HINTS, false) then
    return true
  end
  return false
end

--- 执行单拍战斗动作，复用持久化 combat session 保留 CD/Buff/冻结/治疗锁定状态，单拍 <= 2.2s 保证可随时取消。
local function execute_combat_beat(combat, session_ref, opts)
  if combat == nil then
    return false
  end
  if type(combat.create_session) == "function" and type(combat.step_tick) == "function" then
    if session_ref.session == nil then
      session_ref.session = combat.create_session(opts or {})
    end
    local ok_step = combat.step_tick(session_ref.session, 2200)
    if not ok_step then
      if type(combat.end_session) == "function" then
        pcall(combat.end_session, session_ref.session)
      end
      session_ref.session = nil
    end
    return true
  end
  if type(combat.run_fight) == "function" then
    local started = mono_sec()
    combat.run_fight({
      max_duration_ms = 2200,
      auto_lock = false,
      stop_when = function()
        return om.task.is_cancelled() or (mono_sec() - started) >= 2.0
      end,
    })
    return true
  end
  return false
end

--- 导出任务：常驻辅助主循环（resident: true）。
function M.run_resident(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local combat = load_combat()

  local settings = om.task.settings()
  if type(settings) ~= "table" then
    settings = {}
  end

  local function resolve_bool(param_val, setting_val, default_val)
    if type(param_val) == "boolean" then
      return param_val
    end
    if type(setting_val) == "boolean" then
      return setting_val
    end
    return default_val
  end

  local auto_combat = resolve_bool(params.autoCombat, settings.residentAutoCombat, true)
  local auto_pickup = resolve_bool(params.autoPickup, settings.residentAutoPickup, true)
  local raw_whitelist = (type(params.pickupWhitelist) == "string" and params.pickupWhitelist ~= "")
    and params.pickupWhitelist
    or settings.residentPickupWhitelist
  local whitelist = parse_word_list(raw_whitelist, table.concat(DEFAULT_PICKUP_WHITELIST, ","))
  local raw_blacklist = (type(params.pickupBlacklist) == "string" and params.pickupBlacklist ~= "")
    and params.pickupBlacklist
    or settings.residentPickupBlacklist
  local blacklist = parse_word_list(raw_blacklist, DEFAULT_PICKUP_BLACKLIST)
  local auto_skip_dialog = resolve_bool(params.autoSkipDialog, settings.residentAutoSkipDialog, true)
  local auto_monthly_card = resolve_bool(params.autoMonthlyCard, settings.residentAutoMonthlyCard, true)
  local auto_confirm_travel = resolve_bool(params.autoConfirmTravel, settings.residentAutoConfirmTravel, false)
  local poll_interval_ms = base.clamp_int(params.pollIntervalMs, 350, 80, 5000)

  local counts = {
    monthly_card = 0,
    skip_dialog = 0,
    travel = 0,
    pickup = 0,
    combat_beats = 0,
  }
  local total_actions = 0

  om.task.step_begin(step_id, "启动常驻辅助守护")
  om.task.watch("resident_state", "starting", "常驻状态")
  om.task.watch("resident_actions", 0, "累计触发次数")

  local ok, err = pcall(function()
    local ready = om.window.ensure_ready()
    om.task.watch("capture_backend", ready.capture_backend, "采集后端")
    om.task.watch("input_backend", ready.input_backend, "输入后端")
    base.require_input_ready(ready)

    om.task.watch("resident_state", "watching", "常驻状态")
    om.task.log("info", string.format(
      "常驻辅助已启动（战斗=%s, 拾取=%s, 跳过=%s, 月卡=%s, 传送=%s, 轮询=%dms）",
      tostring(auto_combat),
      tostring(auto_pickup),
      tostring(auto_skip_dialog),
      tostring(auto_monthly_card),
      tostring(auto_confirm_travel),
      poll_interval_ms
    ))

    local last_pickup_at = -1
    local last_skip_at = -1
    local last_travel_at = -1
    local combat_session_ref = { session = nil }
    local use_liberation_ow = params.useLiberation ~= false
    local auto_lock_ow = params.autoLock ~= false

    local function close_combat_session()
      if combat_session_ref.session ~= nil then
        if combat ~= nil and type(combat.end_session) == "function" then
          pcall(combat.end_session, combat_session_ref.session)
        end
        combat_session_ref.session = nil
      end
    end

    while not om.task.is_cancelled() do
      local snap = ui.capture_and_inspect()
      local now = mono_sec()
      local acted = false

      -- 1. 月卡弹窗关闭
      if auto_monthly_card and snap.scene == "monthly_card" then
        om.task.watch("resident_state", "monthly_card", "常驻状态")
        base.handle_monthly_card(snap, cfg)
        counts.monthly_card = counts.monthly_card + 1
        total_actions = total_actions + 1
        acted = true
      end

      -- 2. 剧情跳过与跳过确认弹窗（1:1 参考 SkipDialogTask.py：大世界队伍态或阵亡弹窗下绝不误触）
      if not acted and auto_skip_dialog and not base.in_team_and_world(snap) and snap.scene ~= "revive_dialog"
        and ui.detect_danger_prompt(snap.lines) == nil
      then
        local skip_confirm = nil
        local skip_tpl = nil
        local sf <close> = om.window.capture()
        if not ui.has_revive_popup(sf) then
          if type(ui.find_skip_confirm) == "function" then
            skip_confirm = ui.find_skip_confirm(sf)
          end
          if skip_confirm == nil then
            skip_confirm = ui.has_any_text(snap.lines, SKIP_CONFIRM_HINTS, false)
              and ui.find_text(snap.lines, { "确认", "确定" }, true)
          end
          if skip_confirm == nil and type(ui.find_skip_dialog) == "function" then
            skip_tpl = ui.find_skip_dialog(sf)
          end
        end
        local skip_btn = skip_confirm or skip_tpl or ui.find_text(snap.lines, SKIP_DIALOG_KEYWORDS, false)
        if skip_btn == nil then
          skip_btn = try_skip_message(sf)
        end
        if skip_btn ~= nil and (last_skip_at < 0 or (now - last_skip_at) >= 0.8) then
          om.task.watch("resident_state", "skip_dialog", "常驻状态")
          om.task.log("info", "常驻辅助：点击「" .. tostring(skip_btn.text or "skip_dialog") .. "」跳过剧情")
          om.input.click_box(skip_btn)
          last_skip_at = mono_sec()
          counts.skip_dialog = counts.skip_dialog + 1
          total_actions = total_actions + 1
          acted = true
        end
      end

      -- 3. 自动确认快速旅行 / 传送（优先 OK-WW fast_travel_custom / gray_teleport 模板）
      if not acted and auto_confirm_travel and ui.detect_danger_prompt(snap.lines) == nil then
        local tf <close> = om.window.capture()
        local travel_btn = (type(ui.find_travel_btn) == "function" and ui.find_travel_btn(tf))
          or ui.find_text(snap.lines, TRAVEL_KEYWORDS, false)
        if travel_btn ~= nil and (last_travel_at < 0 or (now - last_travel_at) >= 1.2) then
          om.task.watch("resident_state", "confirm_travel", "常驻状态")
          om.task.log("info", "常驻辅助：点击「" .. tostring(travel_btn.text or travel_btn.name) .. "」")
          om.input.click_box(travel_btn)
          last_travel_at = mono_sec()
          counts.travel = counts.travel + 1
          total_actions = total_actions + 1
          acted = true
        end
      end

      -- 4. 大世界安全拾取 / 吸收交互（1:1 对齐 OK-WW AutoPickTask.py：纯模板 [F] + 白度>=0.5 + xinyao 过滤 + dialog_3_dots 白/黑名单 + 3×F）
      if not acted and auto_pickup and base.in_team_and_world(snap)
        and (last_pickup_at < 0 or (now - last_pickup_at) >= 0.5)
        and ui.detect_danger_prompt(snap.lines) == nil
      then
        local picked = try_auto_pick(whitelist, blacklist, cfg.interact_key or "F")
        if picked then
          om.task.watch("resident_state", "pickup", "常驻状态")
          last_pickup_at = mono_sec()
          counts.pickup = counts.pickup + 1
          total_actions = total_actions + 1
          acted = true
        end
      end

      -- 5. 自动战斗紧循环（1:1 对齐 OK-WW AutoCombatTask.py:82-98：一旦进战即持续执行直到脱战，不再每拍退回 350~500ms 外层轮询）
      if not acted and auto_combat and detect_in_combat(combat, snap) then
        om.task.watch("resident_state", "combat", "常驻状态")
        while not om.task.is_cancelled() do
          local beat_ok = execute_combat_beat(combat, combat_session_ref, {
            is_open_world = not snap.in_realm,
            use_liberation = snap.in_realm or use_liberation_ow,
            auto_lock = auto_lock_ow,
          })
          if beat_ok then
            counts.combat_beats = counts.combat_beats + 1
            total_actions = total_actions + 1
            acted = true
          end
          if not beat_ok or combat_session_ref.session == nil then
            break
          end
          om.task.watch("resident_actions", total_actions, "累计触发次数")
          om.task.sleep(30)
          if not detect_in_combat(combat, ui.capture_and_inspect()) then
            break
          end
        end
        close_combat_session()
      elseif combat_session_ref.session ~= nil then
        close_combat_session()
      end

      if not acted then
        om.task.watch("resident_state", "watching", "常驻状态")
      end
      om.task.watch("resident_actions", total_actions, "累计触发次数")

      if om.task.is_cancelled() then
        close_combat_session()
        break
      end
      om.task.sleep(poll_interval_ms)
    end
    close_combat_session()
  end)

  local summary = string.format(
    "常驻辅助已停止：累计动作 %d（月卡=%d, 跳过=%d, 传送=%d, 拾取=%d, 战斗拍=%d）",
    total_actions,
    counts.monthly_card,
    counts.skip_dialog,
    counts.travel,
    counts.pickup,
    counts.combat_beats
  )

  if not ok then
    if om.error_kind(err) == "cancelled" then
      om.task.watch("resident_state", "stopped", "常驻状态")
      om.task.step_end(step_id, "cancelled", summary)
      error(err)
    end
    om.task.watch("resident_state", "error", "常驻状态")
    om.task.step_end(step_id, "failed", tostring(err))
    error(err)
  end

  om.task.watch("resident_state", "stopped", "常驻状态")
  om.task.step_end(step_id, "success", summary)
  return {
    success = true,
    message = summary,
  }
end

return M
