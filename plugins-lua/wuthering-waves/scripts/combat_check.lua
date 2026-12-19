-- 参考自 OK-WW src/combat/CombatCheck.py（511 行）。
-- 已修复原版 Bug #2：keep_boss_text_white 中 area / (h * w) 缺少括号导致比例算反。

local Labels = require("labels")
local pre = require("preprocess")
local ui = require("ui")

local M = {}

local RETARGET_SETTLE_SEC = 0.2
local RETARGET_CLICK_INTERVAL_SEC = 0.45

local function now_sec()
  return om.task.monotonic_ms() / 1000.0
end

local function scale_box(b, sx, sy)
  sy = sy or sx
  local cx = b.x + b.w * 0.5
  local cy = b.y + b.h * 0.5
  local nw = math.min(1.0, b.w * sx)
  local nh = math.min(1.0, b.h * sy)
  local nx = math.max(0.0, math.min(1.0 - nw, cx - nw * 0.5))
  local ny = math.max(0.0, math.min(1.0 - nh, cy - nh * 0.5))
  return { x = nx, y = ny, w = nw, h = nh }
end

local function find_one(frame, names, opts)
  if frame == nil then
    return nil
  end
  local list = type(names) == "table" and names or { names }
  opts = opts or {}
  for _, name in ipairs(list) do
    local ok_f, feat = pcall(om.asset.feature, name)
    if ok_f and type(feat) == "table" then
      local q = {
        max_results = opts.max_results or 1,
      }
      if opts.threshold ~= nil then q.threshold = opts.threshold end
      if opts.h_variance ~= nil then q.h_variance = opts.h_variance end
      if opts.v_variance ~= nil then q.v_variance = opts.v_variance end
      if opts.target_height ~= nil then q.target_height = opts.target_height end
      if opts.use_gray_scale ~= nil then q.use_gray_scale = opts.use_gray_scale end
      if opts.preprocess ~= nil then q.preprocess = opts.preprocess end
      local roi = opts.box or ui.feature_box(name, frame)
      if roi ~= nil then q.box = roi end
      local ok, hits = pcall(om.vision.find_template, frame, name, q)
      if ok and type(hits) == "table" and #hits > 0 then
        local hit = hits[1]
        hit.name = name
        return hit
      end
    end
  end
  return nil
end

function M.new_state(scene)
  return {
    scene = scene,
    _in_combat = false,
    skip_combat_check = false,
    boss_lv_box = nil,
    boss_health_box = nil,
    _in_liberation = false,
    _last_liberation = 0,
    has_count_down = false,
    sleep_check_interval = 0.4,
    last_out_of_combat_time = 0,
    last_break_check_time = 0,
    out_of_combat_reason = "",
    last_in_realm_not_combat = 0,
    target_enemy_time_out = 3.0,
    switch_char_time_out = 5.0,
    combat_end_condition = nil,
    has_lavitator = false,
    target_enemy_error_notified = false,
    esc_count = 0,
    can_break = false,
    last_retarget_click = -10,
  }
end

function M.set_in_liberation(st, value)
  st._in_liberation = value == true
  if st._in_liberation then
    st._last_liberation = now_sec()
  end
end

function M.reset_to_false(st, reason)
  st.out_of_combat_reason = reason or ""
  st._in_combat = false
  st.skip_combat_check = false
  st.esc_count = 0
  M.set_in_liberation(st, false)
  st.has_count_down = false
  st.last_out_of_combat_time = 0
  st.boss_lv_box = nil
  st.boss_health_box = nil
  st.last_in_realm_not_combat = 0
  st.has_lavitator = false
  st.can_break = false
  if st.scene ~= nil then
    st.scene:set_not_in_combat()
  end
  return false
end

function M.get_target_names(frame)
  local has_name = Labels.has_target
  local no_name = Labels.no_target
  if frame ~= nil and frame.width == 1600 then
    has_name = Labels.has_target_169
    no_name = Labels.no_target_169
  end
  return has_name, no_name
end

local function find_best_in_box(frame, roi, names, threshold)
  local q = {
    box = roi,
    threshold = threshold or 0.6,
    max_results = 1,
  }
  local ok, hits = pcall(om.vision.find_template, frame, names, q)
  if ok and type(hits) == "table" and #hits > 0 then
    return hits[1]
  end
  return nil
end

--- 对齐 CombatCheck.has_target（多框互斥 + 熊声骸双 ESC 恢复）。
function M.has_target(st, frame, allow_short, double_check)
  if frame == nil then
    return false
  end
  local threshold = 0.6
  local has_name, no_name = M.get_target_names(frame)
  local names = { has_name, no_name }
  local base_box = ui.feature_box(has_name, frame) or ui.hud_box("box_target_enemy", frame)
  local best = nil
  if base_box ~= nil then
    best = find_best_in_box(frame, scale_box(base_box, 1.1, 1.1), names, threshold)
  end
  if best == nil then
    local b_long = ui.hud_box("box_target_enemy_long", frame) or ui.feature_box("box_target_enemy_long", frame)
    if b_long ~= nil then
      best = find_best_in_box(frame, b_long, names, threshold)
    end
  end
  if best == nil then
    local b_long2 = ui.feature_box(Labels.target_box_long2, frame)
    if b_long2 ~= nil then
      best = find_best_in_box(frame, b_long2, names, threshold)
    end
  end
  if best == nil and allow_short == true then
    local b_short = ui.feature_box(Labels.target_box_short, frame)
    if b_short ~= nil and find_best_in_box(frame, b_short, names, threshold) ~= nil then
      return true
    end
  end
  if best == nil and base_box ~= nil then
    best = find_best_in_box(frame, scale_box(base_box, 1.1, 2.0), names, threshold)
    if best ~= nil and st ~= nil and st.esc_count == 0 then
      if double_check then
        om.task.log("error", "检测到异常锁定图标（疑似熊声骸遮挡），执行双 ESC 恢复")
        om.input.key_press("ESC")
        om.task.sleep(2000)
        om.input.key_press("ESC")
        om.task.sleep(1500)
        st.esc_count = 1
        return false
      else
        om.task.sleep(1000)
        local fresh <close> = om.window.capture()
        return M.has_target(st, fresh, allow_short, true)
      end
    end
  end
  return best ~= nil and best.name == has_name
end

--- 对齐 CombatCheck.is_boss。
function M.is_boss(frame)
  return find_one(frame, { Labels.boss_break_shield, Labels.boss_break_lock }) ~= nil
end

--- 对齐 CombatCheck.has_health_bar（使用 om.vision.find_color_rectangles）。
function M.has_health_bar(st, frame)
  if frame == nil then
    return false
  end
  local min_h = math.max(1, math.floor(frame.height * (9 / 2160) + 0.5))
  local max_h = math.max(min_h, math.floor(min_h * 3 + 0.5))
  local in_combat = st ~= nil and st._in_combat == true
  local min_w = math.max(1, math.floor(frame.width * ((in_combat and 12 or 100) / 3840) + 0.5))

  local ok_r, red_boxes = pcall(
    om.vision.find_color_rectangles,
    frame,
    { x = 0, y = 0, w = 1, h = 1 },
    pre.ENEMY_HEALTH_COLOR_RED,
    {
      min_width = min_w,
      min_height = min_h,
      max_height = max_h,
      min_fill_ratio = 0.95,
      max_results = 4,
    }
  )
  if ok_r and type(red_boxes) == "table" and #red_boxes > 0 then
    return true
  end

  local boss_roi = ui.adapt_box({
    x = 1269 / 3840,
    y = 58 / 2160,
    w = (2533 - 1269) / 3840,
    h = (200 - 58) / 2160,
  }, frame, "top", "center")
  local boss_min_h = math.max(1, math.floor(min_h * 1.3 + 0.5))
  local ok_b, boss_boxes = pcall(
    om.vision.find_color_rectangles,
    frame,
    boss_roi,
    pre.BOSS_HEALTH_COLOR,
    {
      min_width = min_w,
      min_height = boss_min_h,
      min_fill_ratio = 0.95,
      max_results = 2,
    }
  )
  if ok_b and type(boss_boxes) == "table" and #boss_boxes == 1 then
    if st ~= nil then
      st.boss_health_box = boss_boxes[1]
    end
    return true
  end
  return false
end

function M.check_health_bar(st, frame)
  return M.has_health_bar(st, frame) or M.is_boss(frame)
end

--- 对齐 CombatCheck.check_f_break（排除对话 f，使用 f_break_full + f_break）。
function M.check_f_break(st, frame)
  if st.can_break then
    return true
  end
  if find_one(frame, Labels.f_break_full, { threshold = 0.92 }) ~= nil then
    st.can_break = true
    return true
  end
  local now = now_sec()
  if not st._in_liberation and (now - st.last_break_check_time) > 1.0 then
    st.last_break_check_time = now
    local roi = ui.adapt_box({ x = 0.2, y = 0.2, w = 0.55, h = 0.6 }, frame, "center", "center")
    local hit = find_one(frame, Labels.f_break, { box = roi, target_height = 720 })
    if hit ~= nil and not ui.is_pick_f(frame) then
      st.can_break = true
      return true
    end
  end
  return false
end

function M.f_break(st, interact_key, existing_frame)
  interact_key = interact_key or "F"
  local owns = existing_frame == nil
  local f0 = owns and om.window.capture() or existing_frame
  local matched = st.can_break or M.check_f_break(st, f0)
  if owns and f0 ~= nil then
    f0:close()
  end
  if not matched then
    return false
  end
  local start = now_sec()
  while true do
    local elapsed = now_sec() - start
    if elapsed >= 0.5 then
      if elapsed >= 5.0 then
        break
      end
      local cur <close> = om.window.capture()
      if not (st.can_break or M.check_f_break(st, cur)) then
        break
      end
    end
    om.input.key_press(interact_key)
    om.task.sleep(100)
    om.input.click(0.5, 0.5)
    om.task.sleep(100)
    st.can_break = false
  end
  return true
end

--- 对齐 CombatCheck.check_count_down。
function M.check_count_down(st, frame)
  local roi = ui.adapt_box({
    x = 1820 / 3840,
    y = 266 / 2160,
    w = (2100 - 1820) / 3840,
    h = (340 - 266) / 2160,
  }, frame, "top", "center")
  local ok_p, pct = pcall(om.vision.color_percent, frame, roi, pre.TEXT_WHITE_COLOR)
  pct = (ok_p and type(pct) == "number") and pct or 0
  if st.has_count_down then
    if pct < 0.03 then
      local lines = om.vision.ocr(frame, { box = roi })
      local found = false
      for _, line in ipairs(lines or {}) do
        if type(line.text) == "string" and line.text:match("%d%d") then
          found = true
          break
        end
      end
      if not found then
        st.has_count_down = false
        return false
      end
    end
    return true
  else
    if pct > 0.03 then
      local lines = om.vision.ocr(frame, { box = roi })
      for _, line in ipairs(lines or {}) do
        if type(line.text) == "string" and line.text:match("%d%d") then
          st.has_count_down = true
          break
        end
      end
    end
    return st.has_count_down
  end
end

--- 对齐 CombatCheck.target_enemy（PC 防振荡 0.45s 间隔 / 0.2s settle）。
function M.target_enemy(st, opts)
  opts = opts or {}
  local wait = opts.wait ~= false
  local allow_short = opts.allow_short == true
  if not wait then
    om.input.click(0.5, 0.5, { button = "middle" })
    return false
  end
  local f0 <close> = om.window.capture()
  if M.has_target(st, f0, allow_short, false) then
    return true
  end
  local timeout = opts.time_out or st.target_enemy_time_out
  local check_health = opts.check_health == true
  local start = now_sec()
  local health_lost_start = nil
  while (now_sec() - start) < timeout do
    om.task.check_cancelled()
    local now = now_sec()
    if (now - st.last_retarget_click) >= RETARGET_CLICK_INTERVAL_SEC then
      om.input.click(0.5, 0.5, { button = "middle" })
      st.last_retarget_click = now_sec()
      local remaining = timeout - (now_sec() - start)
      if remaining > 0 then
        om.task.sleep(math.min(RETARGET_SETTLE_SEC, remaining) * 1000)
      end
    else
      om.task.sleep(50)
    end
    local cur <close> = om.window.capture()
    if M.has_target(st, cur, allow_short, false) then
      return true
    end
    if check_health then
      if not M.check_health_bar(st, cur) then
        if health_lost_start == nil then
          health_lost_start = now_sec()
        elseif (now_sec() - health_lost_start) > 1.2 then
          om.task.log("info", "重锁期间敌人血条消失")
          return false
        end
      else
        health_lost_start = nil
      end
    end
  end
  return false
end

--- 修复 OK-WW Bug #2：area / (h * w) >= 0.05（原版缺括号）。
function M.boss_text_color_match(frame, boss_lv_box)
  if frame == nil or boss_lv_box == nil then
    return nil
  end
  for _, spec in ipairs({
    { name = "white", range = pre.BOSS_WHITE_TEXT_COLOR },
    { name = "orange", range = pre.BOSS_ORANGE_TEXT_COLOR },
    { name = "red", range = pre.BOSS_RED_TEXT_COLOR },
  }) do
    local ok, pct = pcall(om.vision.color_percent, frame, boss_lv_box, spec.range)
    if ok and type(pct) == "number" and pct >= 0.05 then
      return spec.name, spec.range
    end
  end
  return nil
end

--- 对齐 CombatCheck.ensure_levitator（含 Roccia 专属与 Tab 轮盘切翼）。
function M.ensure_levitator(st, cfg, has_roccia, in_team_fn)
  if cfg and cfg.check_levitator == false then
    return true
  end
  local f0 <close> = om.window.capture()
  if find_one(f0, Labels.edge_levitator, { threshold = 0.6 }) ~= nil then
    return true
  end
  if has_roccia and find_one(f0, Labels.levitator_roccia, { threshold = 0.6 }) ~= nil then
    return true
  end
  local wheel_key = (cfg and cfg.wheel_key) or "TAB"
  om.task.sleep(200)
  local f1 <close> = om.window.capture()
  if find_one(f1, Labels.edge_levitator, { threshold = 0.6 }) ~= nil then
    return true
  end
  local start = now_sec()
  om.input.key_down(wheel_key)
  while (now_sec() - start) < 1.0 do
    local cur <close> = om.window.capture()
    if in_team_fn ~= nil and not in_team_fn(cur) then
      break
    end
    om.task.sleep(100)
  end
  local cur_w <close> = om.window.capture()
  if in_team_fn ~= nil and in_team_fn(cur_w) then
    om.input.key_up(wheel_key)
    om.task.sleep(100)
    om.task.log("info", "无法打开探索工具轮盘")
    return false
  end
  local wheel_roi = { x = 0.27, y = 0.16, w = 0.41, h = 0.60 }
  local ok_w, hit = om.task.wait_until(function()
    local cf <close> = om.window.capture()
    return find_one(cf, Labels.wheel_levitator, { box = wheel_roi, threshold = 0.65 }) or false
  end, { timeout_ms = 2000, interval_ms = 80 })
  if not ok_w or type(hit) ~= "table" then
    om.input.key_up(wheel_key)
    error("探索工具轮盘中未找到翱翔/浮游翼（wheel_levitator）")
  end
  om.input.move(hit.x + hit.w * 0.5, hit.y + hit.h * 0.5)
  om.task.sleep(100)
  om.input.key_up(wheel_key)
  om.task.sleep(200)
  local after <close> = om.window.capture()
  if find_one(after, Labels.edge_levitator, { threshold = 0.6 }) ~= nil then
    return true
  end
  if has_roccia and find_one(after, Labels.levitator_roccia, { threshold = 0.6 }) ~= nil then
    return true
  end
  return M.target_enemy(st, { wait = true })
end

return M
