-- 鸣潮核心角色 1:1 OK-WW Lua 5.4 状态机（首批 8 名：hsin, suoming, lily, camellya, carlotta, changli, zhezhi, jinhsi）。
-- 逐函数、逐分支忠实移植自 .local/ww512/{Hsin,Suoming,Lily,Camellya,Carlotta,Changli,Zhezhi,Jinhsi}.py。
-- 约定：char_logic.lua 会先调用 base_reset(self)，再调用本模块可选的 reset_state(self)。

local char_db = require("char_db")
local P = char_db.SWITCH_PRIORITY

local M = {}

-- ==================== 通用安全辅助 ====================

local function make_box(ref_w, ref_h, x1, y1, x2, y2)
  return {
    x = x1 / ref_w,
    y = y1 / ref_h,
    w = (x2 - x1) / ref_w,
    h = (y2 - y1) / ref_h,
  }
end

--- 分段色块测量（替代 OpenCV/FFT calculate_forte_num）：从右向左扫描 num 段，返回最右侧命中段序号（0..num）。
local function measure_segmented_forte(ctx, color_range, box, num, min_pct)
  if not ctx.is_real_mode then
    return 0
  end
  local threshold = min_pct or 0.08
  local seg_w = box.w / num
  for i = num, 1, -1 do
    local seg_box = {
      x = box.x + (i - 1) * seg_w,
      y = box.y,
      w = seg_w,
      h = box.h,
    }
    if ctx.color_percent(seg_box, color_range) >= threshold then
      return i
    end
  end
  return 0
end

--- 消耗重击型回路（对应 BaseChar.heavy_click_forte(check_fun=is_mouse_forte_full)）。
local function heavy_click_mouse_forte(self, ctx)
  if not ctx.is_mouse_forte_full(self) then
    return false
  end
  if ctx.heavy_click_forte(self) then
    return true
  end
  ctx.heavy_attack(self, 0.8)
  ctx.sleep(50)
  return true
end

-- ==================== 1. 心 Hsin.py (252 行) ====================
-- 模板：hsin_lib1 / hsin_lib2 / hsin_h1 / hsin_h2（未收录时回退到通用 liberation_available + is_mouse_forte_full/is_forte_full）。

local function hsin_enhanced_e_ready(self, ctx)
  return ctx.is_e_forte_full(self) == true
end

local function hsin_heavy_available(self, ctx)
  if ctx.find_one("hsin_h2", { threshold = 0.7 }) ~= nil then
    return 2
  end
  if ctx.find_one("hsin_h1", { threshold = 0.7 }) ~= nil then
    return 1
  end
  -- 专属模板未收录时的安全回退：根据回路提示与当前阶段判定 H1 / H2
  if ctx.is_mouse_forte_full(self) or ctx.is_forte_full(self) then
    if self.finisher_start ~= nil and self.finisher_e_sent then
      return 2
    end
    return 1
  end
  return 0
end

local function hsin_cast_enhanced_e(self, ctx)
  local start_t = ctx.now()
  local last_send = -1.0
  local gone_since = nil
  while not ctx.is_done() and (ctx.now() - start_t) < 1.5 do
    local now = ctx.now()
    if hsin_enhanced_e_ready(self, ctx) then
      gone_since = nil
      if last_send < 0 or (now - last_send) >= 0.25 then
        ctx.send_resonance_key(self)
        last_send = now
      end
    elseif last_send >= 0 then
      if gone_since == nil then
        gone_since = now
      elseif (now - gone_since) >= 0.25 then
        self.finisher_e_sent = true
        self.last_res = now
        return true
      end
    end
    ctx.sleep(60)
  end
  return false
end

local function hsin_lib(self, ctx, after_heavy)
  local is_lib2 = (after_heavy == true) or (ctx.find_one("hsin_lib2", { threshold = 0.7 }) ~= nil)
  local has_feature = is_lib2 or (ctx.find_one("hsin_lib1", { threshold = 0.7 }) ~= nil)
  -- 专属模板未收录时的安全回退：大招图标就绪即按阶段判定 R1 / R2
  if not has_feature and ctx.liberation_available(self) then
    has_feature = true
    if self.finisher_start ~= nil and (self.h2_completed or self.finisher_e_sent) then
      is_lib2 = true
    end
  end
  local available = has_feature and ctx.liberation_available(self)
  if not has_feature or not available then
    return false
  end
  local liberated = ctx.click_liberation(self, { wait_if_cd_ready = 0 }) == true
  if liberated then
    if is_lib2 then
      self.lib2_cast_this_turn = true
      self.h2_guard_until = 0.0
    elseif self.finisher_start == nil then
      self.finisher_start = ctx.now()
    end
  end
  return liberated
end

local function hsin_heavy_wait_highlight_down(self, ctx, time_out, protect_animation)
  if protect_animation then
    self.h2_guard_until = ctx.now() + 4.0
  end
  -- 用安全长按原语替代裸 mouse_down/mouse_up，避免取消或异常卡键
  if ctx.is_forte_full(self) then
    ctx.heavy_click_forte(self)
  end
  if not ctx.is_done() and hsin_heavy_available(self, ctx) ~= 0 then
    ctx.heavy_attack(self, time_out or 1.2)
  end
  local confirmed = true
  if ctx.is_real_mode then
    local gone_since = nil
    confirmed = ctx.wait_until(function()
      if hsin_heavy_available(self, ctx) == 0 then
        local now = ctx.now()
        if gone_since == nil then
          gone_since = now
        end
        return (now - gone_since) >= 0.25
      end
      gone_since = nil
      return false
    end, 0.45, { interval = 0.06 })
  end
  if not confirmed then
    self.h2_guard_until = 0.0
  end
  ctx.sleep(10)
  return confirmed
end

local function hsin_handle_heavy(self, ctx, heavy_type)
  local ht = (heavy_type and heavy_type > 0) and heavy_type or hsin_heavy_available(self, ctx)
  if ht == 0 then
    return false
  end
  local confirmed = hsin_heavy_wait_highlight_down(self, ctx, 1.2, ht == 2)
  if confirmed and ht == 2 then
    self.h2_completed = true
  end
  return confirmed
end

local function hsin_wait_for_lib2(self, ctx, after_heavy)
  return ctx.wait_until(function()
    local ready_hint = (after_heavy == true) or (ctx.find_one("hsin_lib2", { threshold = 0.7 }) ~= nil)
    if not ready_hint and self.h2_completed and ctx.liberation_available(self) then
      ready_hint = true
    end
    return ready_hint and hsin_lib(self, ctx, after_heavy) and (self.lib2_cast_this_turn == true)
  end, 1.5, { interval = 0.08 })
end

local function hsin_perform_everything(self, ctx)
  local start_t = ctx.now()
  local duration = self.has_intro and 12.0 or 6.0
  local max_wall = 40.0
  while not ctx.is_done() and (ctx.now() - start_t) < max_wall do
    local phase_start = self.finisher_start or start_t
    local phase_duration = self.finisher_start ~= nil and 18.0 or duration
    if ctx.elapsed_freeze(phase_start) >= phase_duration then
      return
    end
    ctx.cycle_start(self)

    -- H2 完成后等待 R2，不再恢复 E/Q 循环
    if self.h2_completed then
      if hsin_lib(self, ctx, true) then
        return
      end
      ctx.cycle_sleep(self)
      goto continue_hsin
    end

    if ctx.find_one("hsin_lib2", { threshold = 0.7 }) ~= nil then
      hsin_lib(self, ctx, false)
      if self.lib2_cast_this_turn then
        return
      end
    end

    local heavy_type = hsin_heavy_available(self, ctx)
    if heavy_type == 2 then
      local confirmed = hsin_handle_heavy(self, ctx, heavy_type)
      if confirmed and hsin_wait_for_lib2(self, ctx, true) then
        return
      end
      ctx.cycle_sleep(self)
      goto continue_hsin
    end

    -- R1 终结阶段：实时检测强化 E 提示，未就绪则普攻叠层
    if self.finisher_start ~= nil then
      if hsin_enhanced_e_ready(self, ctx) then
        self.finisher_e_sent = false
        hsin_cast_enhanced_e(self, ctx)
      else
        ctx.click(0)
      end
      ctx.cycle_sleep(self)
      goto continue_hsin
    end

    local resonance_clicked = false
    if ctx.resonance_available(self) then
      resonance_clicked = ctx.click_resonance(self, {
        has_animation = false,
        send_click = true,
        time_out = 0,
      }) == true
    end

    if resonance_clicked then
      -- 已施放常规 E
    elseif hsin_lib(self, ctx, false) then
      if self.lib2_cast_this_turn then
        return
      end
    elseif heavy_type > 0 then
      hsin_handle_heavy(self, ctx, heavy_type)
    elseif self.finisher_start ~= nil then
      ctx.click(0)
    else
      local echoed = ctx.click_echo(self, { time_out = 0 })
      if not echoed then
        ctx.click(0)
      end
    end
    ctx.cycle_sleep(self)
    ::continue_hsin::
  end
end

M.hsin = {
  reset_state = function(self)
    self.lib2_cast_this_turn = false
    self.finisher_start = nil
    self.finisher_e_sent = false
    self.h2_completed = false
    self.h2_guard_until = 0.0
  end,
  do_perform = function(self, ctx)
    self.lib2_cast_this_turn = false
    self.finisher_start = nil
    self.finisher_e_sent = false
    self.h2_completed = false
    self.h2_guard_until = 0.0
    hsin_perform_everything(self, ctx)
    self.h2_guard_until = 0.0
    ctx.switch_next_char(self)
  end,
}

-- ==================== 2. 锁明 Suoming.py (71 行) ====================
-- 模板：suoming_forte_e（未收录时回退到 ctx.is_e_forte_full）。

local SUOMING_FORTE_TIMEOUT = 15.0
local SUOMING_RESONANCE_HOLD_TIMEOUT = 6.0
local SUOMING_RESONANCE_READY_TIMEOUT = 8.0

local function suoming_is_dps(self, ctx)
  local cfg = ctx.char_config(self)
  return type(cfg) == "table" and cfg["Suoming DPS"] == true
end

local function suoming_forte_available(self, ctx)
  if ctx.find_one("suoming_forte_e") ~= nil then
    return true
  end
  return ctx.is_e_forte_full(self) == true
end

local function suoming_hold_forte_resonance(self, ctx)
  local start_t = ctx.now()
  local held_once = false
  -- 分段安全长按 E，每段 2s，直至回路消失或到达 6s 上限
  while not ctx.is_done()
    and ctx.elapsed_freeze(start_t) < SUOMING_RESONANCE_HOLD_TIMEOUT
    and (ctx.now() - start_t) < 12.0
    and suoming_forte_available(self, ctx) do
    if held_once then
      ctx.sleep(100)
    end
    held_once = true
    ctx.hold_resonance(self, 2.0)
  end
  -- 持续按住 E 至少 3s，随后继续按住等待共鸣技能就绪（至多 8s）
  if not ctx.is_done() then
    local post_start = ctx.now()
    ctx.hold_resonance(self, 3.0 + SUOMING_RESONANCE_READY_TIMEOUT, function()
      local el = ctx.now() - post_start
      if el < 3.0 then
        return true
      end
      return not ctx.resonance_available(self)
    end)
  end
  ctx.click_echo(self)
  ctx.sleep(10)
end

local function suoming_perform_forte(self, ctx)
  ctx.continues_click_until(self, function()
    return suoming_forte_available(self, ctx)
  end, SUOMING_FORTE_TIMEOUT, 0.1)
  suoming_hold_forte_resonance(self, ctx)
end

M.suoming = {
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.6)
    end
    local liberated = ctx.click_liberation(self, { wait_if_cd_ready = 1.0 }) == true
    local dps = suoming_is_dps(self, ctx)
    -- 副 C 定位开大后把 Unison（free_intro）让给主 C；主 C 模式自己消耗
    if liberated and not dps then
      ctx.click_echo(self, { time_out = 0 })
      ctx.switch_next_char(self, { free_intro = true })
      return
    end

    if liberated or self.has_intro then
      if not liberated then
        ctx.click_echo(self, { time_out = 0 })
      end
      if dps then
        ctx.click_resonance(self, { send_click = false, time_out = 1.0 })
      end
      suoming_perform_forte(self, ctx)
    else
      ctx.continues_normal_attack(self, 1.1)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 3. 莉莉 Lily.py (249 行) ====================
-- 模板：lily_heavy / lily_slumberland / lily_liberation（未收录时回退到通用 is_mouse_forte_full + liberation_available + slumberland 计时锁）。

local LILY_FORTE_TIMEOUT = 10.0
local LILY_HEAVY_START_TIMEOUT = 2.0
local LILY_HEAVY_TIMEOUT = 6.0
local LILY_CONCERTO_TIMEOUT = 3.0
local LILY_HEAVY_RETRY_CHECK = 0.3
local LILY_HEAVY_RETRY_GAP_MS = 50
local LILY_HEAVY_PROMPT_GONE_SETTLE = 0.4
local LILY_HEAVY_ALT_HOLD = 4.6
local LILY_SLUMBERLAND_DURATION = 50.0
local LILY_SLUMBERLAND_INTRO_LOCKOUT = 25.0
local LILY_SLUMBERLAND_SIGHTING_BLOCK = 10.0

local function lily_slumberland_block_active(self, ctx)
  local st = self.slumberland_start or 0.0
  local blk = self.slumberland_block or LILY_SLUMBERLAND_DURATION
  return st > 0 and ctx.elapsed_freeze(st) < blk
end

local function lily_arm_slumberland_block(self, ctx, duration)
  self.slumberland_start = ctx.now()
  self.slumberland_block = duration
end

local function lily_in_slumberland(ctx)
  return ctx.find_one("lily_slumberland", { threshold = 0.8 }) ~= nil
end

local function lily_heavy_in_progress(self, ctx)
  return (not ctx.is_mouse_forte_full(self))
    and (ctx.find_one("lily_heavy", { threshold = 0.8 }) ~= nil)
end

local function lily_liberation_available(self, ctx)
  if lily_in_slumberland(ctx) then
    return false
  end
  -- 若 lily_liberation 模板已收录则优先校验，未收录时直接以通用 liberation_available 为准
  local _ = ctx.find_one("lily_liberation", { threshold = 0.8 })
  return ctx.liberation_available(self) == true
end

local function lily_on_field(self, ctx)
  local in_team, current = ctx.is_in_team()
  return (in_team == true) and (current == self.index)
end

local function lily_heavy_still_ready(self, ctx)
  return ctx.is_mouse_forte_full(self) and lily_on_field(self, ctx)
end

local function lily_build_forte(self, ctx)
  local start_t = ctx.now()
  while not ctx.is_done()
    and ctx.elapsed_freeze(start_t) < LILY_FORTE_TIMEOUT
    and (ctx.now() - start_t) < 25.0 do
    ctx.cycle_start(self)
    if ctx.is_mouse_forte_full(self) or ctx.is_forte_full(self) then
      return true
    end
    local clicked_e = ctx.click_resonance(self, { send_click = false, time_out = 0.8 })
    if not clicked_e then
      ctx.click(0.1)
    end
    ctx.cycle_sleep(self)
  end
  return false
end

local function lily_fill_concerto(self, ctx, target)
  local goal = target or 1.0
  local start_t = ctx.now()
  while not ctx.is_done()
    and ctx.elapsed_freeze(start_t) < LILY_CONCERTO_TIMEOUT
    and (ctx.now() - start_t) < 12.0 do
    ctx.cycle_start(self)
    if ctx.get_current_con(self) >= goal then
      return true
    end
    local clicked_e = ctx.click_resonance(self, { send_click = false, time_out = 0.8 })
    if not clicked_e then
      ctx.click(0.1)
    end
    ctx.cycle_sleep(self)
  end
  return false
end

local function lily_perform_heavy(self, ctx)
  if not ctx.is_real_mode then
    ctx.heavy_attack(self, 0.8)
    ctx.sleep(700)
    return true
  end

  local function wait_heavy_start()
    local gone_since = nil
    local detected_mode = nil
    local consumed_at = nil
    local t0 = ctx.now()
    while not ctx.is_done() and (ctx.now() - t0) < LILY_HEAVY_START_TIMEOUT do
      if lily_heavy_in_progress(self, ctx) then
        detected_mode = "flower"
        break
      end
      if (not ctx.is_mouse_forte_full(self)) and lily_on_field(self, ctx) then
        local now = ctx.now()
        if gone_since == nil then
          gone_since = now
        end
        if (now - gone_since) >= LILY_HEAVY_PROMPT_GONE_SETTLE then
          detected_mode = "alt"
          consumed_at = gone_since
          break
        end
      else
        gone_since = nil
      end
      -- 用安全短重击持续输入，替代裸 mouse_down
      ctx.heavy_attack(self, 0.35)
    end
    return detected_mode, consumed_at
  end

  -- 首次尝试启动重击引导
  if ctx.is_forte_full(self) then
    ctx.heavy_click_forte(self)
  end
  local mode, consumed_at = wait_heavy_start()

  -- 若重击被前摇吞掉且回路仍满，间隔 50ms 后重试一次
  if mode == nil and ctx.wait_until(function()
    return lily_heavy_still_ready(self, ctx)
  end, LILY_HEAVY_RETRY_CHECK, { interval = 0.06 }) then
    ctx.sleep(LILY_HEAVY_RETRY_GAP_MS)
    if ctx.is_forte_full(self) then
      ctx.heavy_click_forte(self)
    end
    mode, consumed_at = wait_heavy_start()
  end

  if mode == nil then
    return false
  end

  local finished = false
  if mode == "alt" then
    local alt_start = consumed_at or ctx.now()
    local t_alt = ctx.now()
    while not ctx.is_done() and (ctx.now() - t_alt) < (LILY_HEAVY_ALT_HOLD + 0.5) do
      if lily_heavy_in_progress(self, ctx) then
        mode = "flower"
        break
      end
      local remain = LILY_HEAVY_ALT_HOLD - (ctx.now() - alt_start)
      if remain <= 0 then
        finished = true
        break
      end
      ctx.heavy_attack(self, math.min(0.6, remain))
    end
  end

  if mode == "flower" then
    local t_fl = ctx.now()
    local gone_since = nil
    while not ctx.is_done() and (ctx.now() - t_fl) < LILY_HEAVY_TIMEOUT do
      if not lily_heavy_in_progress(self, ctx) then
        local now = ctx.now()
        if gone_since == nil then
          gone_since = now
        end
        if (now - gone_since) >= 0.15 then
          finished = true
          break
        end
        ctx.sleep(50)
      else
        gone_since = nil
        ctx.heavy_attack(self, 0.45)
      end
    end
  end

  if finished then
    ctx.sleep(700)
  end
  return finished
end

M.lily = {
  reset_state = function(self)
    self.slumberland_start = 0.0
    self.slumberland_block = LILY_SLUMBERLAND_DURATION
  end,
  get_switch_priority = function(self, ctx, _current_char, has_intro, _target_low_con)
    if lily_slumberland_block_active(self, ctx) and (
      not has_intro
      or ctx.elapsed_freeze(self.slumberland_start or 0.0) < LILY_SLUMBERLAND_INTRO_LOCKOUT
    ) then
      return P.NO
    end
    return P.NORMAL
  end,
  on_combat_end = function(self, ctx, chars)
    if lily_slumberland_block_active(self, ctx) or lily_in_slumberland(ctx) then
      ctx.switch_other_char(self, chars)
    end
  end,
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 0.8)
    end
    if not lily_in_slumberland(ctx) then
      if lily_slumberland_block_active(self, ctx) then
        self.slumberland_start = 0.0
      end
      ctx.click_echo(self, { time_out = 0 })
      lily_build_forte(self, ctx)
      if ctx.is_mouse_forte_full(self) or ctx.is_forte_full(self) then
        lily_perform_heavy(self, ctx)
      end
      local can_liberate = lily_liberation_available(self, ctx)
      lily_fill_concerto(self, ctx, can_liberate and 0.8 or 1.0)
      local liberated = ctx.click_liberation(self, { wait_if_cd_ready = 0, click_f = false }) == true
      if liberated then
        lily_arm_slumberland_block(self, ctx, LILY_SLUMBERLAND_DURATION)
      end
      if can_liberate and not liberated then
        lily_fill_concerto(self, ctx, 1.0)
      end
    elseif not lily_slumberland_block_active(self, ctx) then
      lily_arm_slumberland_block(self, ctx, LILY_SLUMBERLAND_SIGHTING_BLOCK)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 4. 椿 Camellya.py (360 行) ====================
-- 模板：camellya_budding（未收录时仅以 budding 计时窗口 5.1s 控制）。

local CAMELLYA_RED_COLOR = { r = { 234, 245 }, g = { 71, 82 }, b = { 168, 179 } }
local CAMELLYA_FORTE_COLOR = { r = { 193, 255 }, g = { 46, 93 }, b = { 127, 163 } }
local CAMELLYA_BUDDING_FORTE_COLOR = { r = { 220, 255 }, g = { 161, 213 }, b = { 168, 225 } }

local CAMELLYA_RES_BOX = make_box(2560, 1440, 2110, 1236, 2217, 1343)
local CAMELLYA_FORTE_BOX = make_box(3840, 2160, 1630, 2002, 2176, 2004)
local CAMELLYA_EPHEMERAL_RING_OPTS = {
  hue = 163,
  hue_tolerance = 10,
  min_saturation = 140,
  min_value = 200,
  inner_ratio = 0.395,
  outer_ratio = 0.496,
  bins = 72,
  min_pixels_per_bin = 2,
  bridge_single_gap = true,
}

local function camellya_click_echo(self, ctx)
  if ctx.echo_available(self) then
    ctx.send_echo_key(self)
    return true
  end
  return false
end

local function camellya_ephemeral_ready(ctx)
  if not ctx.is_real_mode then
    return false
  end
  if ctx.ring_coverage(CAMELLYA_RES_BOX, CAMELLYA_EPHEMERAL_RING_OPTS) > 0.1 then
    return true
  end
  return ctx.color_percent(CAMELLYA_RES_BOX, CAMELLYA_RED_COLOR) > 0.03
end

local function camellya_ephemeral_cast(self, ctx)
  local t0 = ctx.now()
  while not ctx.is_done() and camellya_ephemeral_ready(ctx) and (ctx.now() - t0) < 2.5 do
    ctx.send_resonance_key(self)
    ctx.sleep(100)
  end
  ctx.sleep(1100)
end

local function camellya_get_forte(ctx, budding)
  if not ctx.is_real_mode then
    return 0.5
  end
  local color = budding and CAMELLYA_BUDDING_FORTE_COLOR or CAMELLYA_FORTE_COLOR
  local ratio = ctx.color_percent(CAMELLYA_FORTE_BOX, color) * 2.0
  if ratio > 1.0 then
    ratio = 1.0
  end
  return ratio
end

--- 检测回路是否停滞（>0.6s 未下降则触发重按重击）。返回 true 表示应重按。
local function camellya_should_retry_heavy(self, ctx, budding)
  local current_forte = camellya_get_forte(ctx, budding)
  if current_forte < 0 then
    return false, true
  end
  local diff = (self.last_forte or 0) - current_forte
  if not self.waiting_for_forte_drop and diff >= 0 and diff <= 0.01 then
    self.waiting_for_forte_drop = true
    self.forte_drop_timestamp = ctx.now()
    self.forte_diff_sum = 0
  end
  if self.waiting_for_forte_drop then
    self.forte_diff_sum = (self.forte_diff_sum or 0) + diff
    if self.forte_diff_sum > 0.01 then
      self.waiting_for_forte_drop = false
    end
  end
  local retry = false
  if self.waiting_for_forte_drop and ctx.elapsed_freeze(self.forte_drop_timestamp or 0) > 0.6 then
    self.waiting_for_forte_drop = false
    retry = true
  end
  self.last_forte = current_forte
  return retry, false
end

local function camellya_heavy_attack(self, ctx, duration, until_con_full)
  self.last_forte = 0
  self.waiting_for_forte_drop = false
  local freeze_forte_check = false
  local freeze_forte_time = 0
  local start_t = ctx.now()
  while not ctx.is_done() and (ctx.now() - start_t) < duration do
    local forte = camellya_get_forte(ctx, false)
    if (until_con_full and ctx.is_con_full(self)) or (ctx.is_real_mode and forte >= 0 and forte <= 0.01) then
      break
    end
    local remain = duration - (ctx.now() - start_t)
    if remain <= 0 then
      break
    end
    ctx.heavy_attack(self, math.min(0.6, remain), { until_con_full = until_con_full })
    if freeze_forte_check and (ctx.now() - freeze_forte_time) >= 0.2 then
      freeze_forte_check = false
    end
    if not freeze_forte_check then
      local retry, err = camellya_should_retry_heavy(self, ctx, false)
      if err then
        freeze_forte_check = true
        freeze_forte_time = ctx.now()
      elseif retry then
        ctx.sleep(100)
      end
    end
  end
  ctx.sleep(100)
  self.waiting_for_forte_drop = false
end

M.camellya = {
  reset_state = function(self)
    self.last_heavy = 0
    self.waiting_for_forte_drop = false
    self.forte_drop_timestamp = 0
    self.forte_diff_sum = 0
    self.last_forte = 0
  end,
  get_switch_priority = function(_self, _ctx, _current_char, has_intro, _target_low_con)
    if has_intro then
      return P.MUST
    end
    return P.NORMAL
  end,
  on_combat_end = function(self, ctx, chars)
    ctx.switch_other_char(self, chars)
  end,
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.2)
      ctx.sleep(100)
      camellya_heavy_attack(self, ctx, 4.6, true)
    end
    if ctx.liberation_available(self) then
      ctx.click_liberation(self, { con_less_than = 0.82 })
    end
    local start_con = ctx.get_current_con(self)
    local loop_time
    if start_con < 0.82 then
      loop_time = 1.1
      if ctx.resonance_available(self) then
        ctx.click_resonance(self)
      end
    else
      loop_time = 4.6
    end
    local overall_start = ctx.now()
    local budding_start_time = overall_start
    local budding = false
    local freeze_forte_check = false
    local freeze_forte_time = 0
    self.last_forte = 0
    self.waiting_for_forte_drop = false

    while not ctx.is_done()
      and (ctx.now() - overall_start) < 16.0
      and ((ctx.now() - budding_start_time) < loop_time
        or ctx.find_one("camellya_budding", { threshold = 0.7 }) ~= nil) do
      if not budding then
        if camellya_ephemeral_ready(ctx) and ctx.is_con_full(self) then
          camellya_ephemeral_cast(self, ctx)
          budding = true
        else
          ctx.click(0.1)
          local current_con = ctx.get_current_con(self)
          if current_con < 0.82 then
            if not ctx.is_con_full(self) then
              camellya_click_echo(self, ctx)
              ctx.switch_next_char(self)
              return
            elseif loop_time < 3.1 then
              loop_time = loop_time + 1.0
            end
          end
        end
        if budding then
          budding_start_time = ctx.now()
          loop_time = 5.1
        end
      end

      if budding then
        if (ctx.now() - budding_start_time) < 1.5 and ctx.liberation_available(self) then
          if ctx.click_liberation(self) then
            ctx.sleep(200)
          end
        end
        ctx.heavy_attack(self, 0.55)
        if freeze_forte_check and (ctx.now() - freeze_forte_time) >= 0.2 then
          freeze_forte_check = false
        end
        if not freeze_forte_check then
          local retry, err = camellya_should_retry_heavy(self, ctx, true)
          if err then
            freeze_forte_check = true
            freeze_forte_time = ctx.now()
          elseif retry then
            ctx.sleep(100)
          end
        end
      end
      ctx.sleep(50)
    end

    self.waiting_for_forte_drop = false
    if budding then
      ctx.click_resonance(self)
      ctx.sleep(100)
    end
    camellya_click_echo(self, ctx)
    ctx.switch_next_char(self)
  end,
}

-- ==================== 5. 珂莱塔 Carlotta.py (341 行) ====================
-- 与折枝共享 interlock 状态（carlotta_get_ready）。

local CARLOTTA_FORTE_COLOR = { r = { 70, 100 }, g = { 195, 225 }, b = { 235, 255 } }
local CARLOTTA_FORTE_BOX = make_box(5120, 2880, 2164, 2670, 2900, 2680)

local function carlotta_get_forte(self, ctx)
  if ctx.is_mouse_forte_full(self) then
    self.forte = 4
    return 4
  end
  self.forte = measure_segmented_forte(ctx, CARLOTTA_FORTE_COLOR, CARLOTTA_FORTE_BOX, 4, 0.08)
  return self.forte
end

local function carlotta_get_ready(self, ctx)
  if self == nil then
    return false
  end
  local f = self.forte or 0
  return (f > 2) or (ctx.resonance_available(self) and f > 0) or (self.liberation_ready == true)
end

local function carlotta_decide_teammate(self, ctx)
  self.press_w = 0
  local team = ctx.chars()
  if type(team) == "table" then
    for _, c in ipairs(team) do
      if c and c.id == "zhezhi" then
        self.char_zhezhi = c
        c.char_carlotta = self
        break
      end
    end
  end
end

local function carlotta_echo_available(self, ctx)
  return not ctx.has_cd(self, "echo")
end

local function carlotta_click_liberation(self, ctx)
  if self.press_w == 1 then
    ctx.hold_key("w", 0.25)
  end
  return ctx.click_liberation(self, { wait_if_cd_ready = 0, click_f = true }) == true
end

local function carlotta_liberation_barrage(self, ctx, on_cast)
  local auto_dodge = -1
  local start_t = ctx.now()
  while not ctx.is_done() and ctx.liberation_available(self) and (ctx.now() - start_t) < 12.0 do
    if auto_dodge ~= -1 and (ctx.now() - auto_dodge) > 0.5 and ctx.flying(self) then
      ctx.shorekeeper_auto_dodge(function() return ctx.flying(self) end)
    end
    if carlotta_click_liberation(self, ctx) then
      auto_dodge = ctx.now()
      if type(on_cast) == "function" then
        on_cast()
      end
    else
      ctx.sleep(80)
    end
  end
end

local function carlotta_do_perform_outro(self, ctx)
  if self.char_zhezhi ~= nil then
    self.char_zhezhi.forte = 0
  end
  carlotta_get_forte(self, ctx)
  local lp = self.last_perform or ctx.now()
  if not self.liberation_ready then
    local f_start = ctx.now()
    while not ctx.is_done()
      and not ctx.is_mouse_forte_full(self)
      and ctx.elapsed_freeze(lp) <= 6.0
      and (ctx.now() - f_start) < 12.0 do
      if ctx.resonance_available(self) then
        ctx.click_resonance(self, { send_click = true })
      else
        ctx.click(0.1)
      end
    end
  end
  if heavy_click_mouse_forte(self, ctx) then
    self.liberation_ready = true
    self.forte = 0
  end
  local click_done = false
  local liber = false
  if self.liberation_ready then
    local o_start = ctx.now()
    while not ctx.is_done()
      and ctx.elapsed_freeze(lp) < 14.0
      and (ctx.now() - o_start) < 25.0 do
      if ctx.liberation_available(self) and not liber then
        carlotta_liberation_barrage(self, ctx, function()
          self.liberation_ready = false
          liber = true
          self.forte = 0
        end)
        if liber then
          ctx.sleep(200)
        end
      end
      if ctx.click_resonance(self, { send_click = true }) then
        ctx.continues_normal_attack(self, 0.8)
        self.forte = (self.forte or 0) + 1
        click_done = true
      end
      ctx.click(0.1)
      if not ctx.liberation_available(self) and not ctx.resonance_available(self) and click_done then
        break
      end
    end
  end
  if ctx.click_echo(self, { time_out = 2.0 }) then
    self.switch_lock = ctx.now()
  end
  self.continue_liberation = not liber
end

local function carlotta_do_perform_interlock(self, ctx)
  self.bullet = 0
  if self.has_intro then
    self.bullet = 1
    ctx.continues_normal_attack(self, 1.3)
    if ctx.check_outro(self) == "char_zhezhi" then
      carlotta_do_perform_outro(self, ctx)
      ctx.switch_next_char(self)
      return
    end
  end
  if carlotta_get_forte(self, ctx) < 4 and ctx.resonance_available(self) and not self.liberation_ready then
    if self.bullet == 0 then
      ctx.heavy_attack(self, 0.6)
    end
    if ctx.click_resonance(self, { send_click = true }) then
      self.forte = (self.forte or 0) + 2
      self.switch_lock = ctx.now()
      ctx.switch_next_char(self)
      return
    end
  end
  if carlotta_get_ready(self, ctx) then
    self.continue_liberation = false
  end
  if heavy_click_mouse_forte(self, ctx) then
    self.liberation_ready = true
    ctx.switch_next_char(self)
    return
  end
  if ctx.liberation_available(self) and self.continue_liberation then
    carlotta_liberation_barrage(self, ctx, function()
      self.continue_liberation = false
      self.liberation_ready = false
    end)
  end
  if carlotta_echo_available(self, ctx) then
    ctx.click_echo(self)
  end
  ctx.continues_normal_attack(self, 0.31)
  ctx.switch_next_char(self)
end

M.carlotta = {
  reset_state = function(self)
    self.switch_lock = -1
    self.press_w = -1
    self.char_zhezhi = nil
    self.forte = 0
    self.bullet = 0
    self.continue_liberation = false
    self.liberation_ready = false
  end,
  get_switch_priority = function(self, ctx, current_char, has_intro, _target_low_con)
    if (self.press_w or -1) == -1 then
      carlotta_decide_teammate(self, ctx)
    end
    if has_intro and current_char and (current_char.id == "zhezhi" or current_char.canonical_template == "char_zhezhi") then
      return P.MUST
    end
    return P.NORMAL
  end,
  do_perform = function(self, ctx)
    if (self.press_w or -1) == -1 then
      carlotta_decide_teammate(self, ctx)
    end
    if self.char_zhezhi ~= nil then
      carlotta_do_perform_interlock(self, ctx)
      return
    end
    self.bullet = 0
    if self.has_intro then
      self.bullet = 1
      ctx.continues_normal_attack(self, 1.3)
    end
    if heavy_click_mouse_forte(self, ctx) then
      ctx.switch_next_char(self)
      return
    end
    if ctx.liberation_available(self) and not ctx.need_fast_perform(self) then
      carlotta_liberation_barrage(self, ctx)
      ctx.click_echo(self)
      self.switch_lock = ctx.now()
      ctx.switch_next_char(self)
      return
    end
    if ctx.resonance_available(self) then
      if self.bullet == 0 then
        ctx.heavy_attack(self, 0.6)
      end
      if ctx.click_resonance(self, { send_click = true }) then
        ctx.switch_next_char(self)
        return
      end
    end
    if ctx.click_echo(self) then
      ctx.switch_next_char(self)
      return
    end
    ctx.continues_normal_attack(self, 0.31)
    ctx.switch_next_char(self)
  end,
}

-- ==================== 6. 长离 Changli.py (219 行) ====================

local CHANGLI_RED_COLOR = { r = { 240, 255 }, g = { 85, 105 }, b = { 95, 115 } }
local CHANGLI_FORTE_BOX = make_box(3840, 2160, 1633, 2004, 2160, 2016)

local function changli_judge_forte(self, ctx)
  if ctx.is_mouse_forte_full(self) then
    return 4
  end
  return measure_segmented_forte(ctx, CHANGLI_RED_COLOR, CHANGLI_FORTE_BOX, 4, 0.08)
end

local function changli_flick_resonance(self, ctx, time_out, send_click)
  local limit = time_out or 0.2
  local do_click = (send_click ~= false)
  if do_click and ctx.resonance_available(self) then
    ctx.wait_until(function()
      return ctx.current_resonance() > 0
    end, 0.2, {
      post_action = function() ctx.click(0.1) end,
      interval = 0.05,
    })
  end
  if ctx.current_resonance() > 0 and ctx.resonance_available(self) then
    ctx.wait_until(function()
      return not ctx.resonance_available(self)
    end, limit, {
      post_action = function() ctx.send_resonance_key(self) end,
      interval = 0.05,
    })
    return true
  end
  return false
end

local function changli_liberation_and_heavy(self, ctx, con_less_than, send_click, wait_if_cd_ready)
  if con_less_than and con_less_than > 0 and ctx.get_current_con(self) > con_less_than then
    return false
  end
  local clicked = ctx.click_liberation(self, {
    con_less_than = con_less_than or -1,
    send_click = send_click == true,
    wait_if_cd_ready = wait_if_cd_ready or 0,
  }) == true
  if clicked then
    -- 大招演出结束后立刻接满离火重击（焚身以火）
    ctx.wait_until(function()
      return ctx.is_in_team() and ctx.is_mouse_forte_full(self)
    end, 0.6, { interval = 0.06 })
    if not heavy_click_mouse_forte(self, ctx) then
      ctx.heavy_attack(self, 0.65)
    end
    ctx.wait_until(function()
      return ctx.is_in_team() and not ctx.is_mouse_forte_full(self)
    end, 0.6, { interval = 0.06 })
  end
  return clicked
end

local function changli_do_perform_outro(self, ctx, forte)
  local f = forte or 0
  if f == 3 then
    local start_t = ctx.now()
    local forte_time = start_t
    local res = true
    while not ctx.is_done() and (ctx.now() - start_t) < 5.0 do
      if res and changli_flick_resonance(self, ctx, 0.2, false) then
        res = false
        goto continue_cl_outro
      end
      ctx.click(0.1)
      if ctx.is_mouse_forte_full(self) then
        if (ctx.now() - forte_time) > 0.2 then
          break
        end
      else
        forte_time = ctx.now()
      end
      ctx.sleep(50)
      ::continue_cl_outro::
    end
    if ctx.is_mouse_forte_full(self) then
      heavy_click_mouse_forte(self, ctx)
      ctx.sleep(1000)
    end
  elseif f >= 4 or ctx.is_mouse_forte_full(self) then
    if ctx.flying(self) then
      ctx.heavy_attack(self, 0.6)
    end
    heavy_click_mouse_forte(self, ctx)
    f = 0
    ctx.sleep(1000)
  end
  if ctx.liberation_available(self) and changli_liberation_and_heavy(self, ctx) then
    ctx.sleep(600)
    f = 0
  end
  if f < 3 and changli_flick_resonance(self, ctx, 0.2, false) then
    self.enhanced_normal = true
    return
  end
  ctx.click_echo(self)
end

M.changli = {
  reset_state = function(self)
    self.enhanced_normal = false
    self.check_f_on_switch = true
  end,
  get_switch_priority = function(_self, _ctx, current_char, has_intro, _target_low_con)
    if has_intro and current_char and (current_char.id == "brant" or current_char.canonical_template == "char_brant") then
      return P.MUST
    end
    return P.NORMAL
  end,
  do_perform = function(self, ctx)
    self.check_f_on_switch = true
    if self.has_intro then
      ctx.continues_normal_attack(self, 0.3)
      self.enhanced_normal = true
    end
    local forte = changli_judge_forte(self, ctx)
    if self.enhanced_normal then
      ctx.continues_normal_attack(self, 0.2)
      ctx.sleep(200)
      if ctx.check_outro(self) == "char_brant" then
        ctx.sleep(200)
        changli_do_perform_outro(self, ctx, changli_judge_forte(self, ctx))
        ctx.switch_next_char(self)
        return
      end
      if forte == 3 then
        ctx.sleep(200)
        forte = changli_judge_forte(self, ctx)
      end
    end
    self.enhanced_normal = false

    if forte == 4 or ctx.is_mouse_forte_full(self) then
      if ctx.flying(self) then
        ctx.heavy_attack(self, 0.6)
      end
      heavy_click_mouse_forte(self, ctx)
      self.check_f_on_switch = false
      ctx.switch_next_char(self)
      return
    end
    if not (forte >= 3 and ctx.resonance_available(self)) and ctx.liberation_available(self) then
      if changli_liberation_and_heavy(self, ctx) then
        self.check_f_on_switch = false
        ctx.switch_next_char(self)
        return
      end
    end
    if changli_flick_resonance(self, ctx, 0.2, false) then
      self.enhanced_normal = true
      ctx.switch_next_char(self)
      return
    end
    if ctx.click_echo(self) then
      ctx.switch_next_char(self)
      return
    end
    ctx.continues_normal_attack(self, 0.1)
    ctx.switch_next_char(self)
  end,
}

-- ==================== 7. 折枝 Zhezhi.py (172 行) ====================

local ZHEZHI_FORTE_COLOR = { r = { 185, 215 }, g = { 240, 255 }, b = { 235, 255 } }
local ZHEZHI_FORTE_BOX = make_box(5120, 2880, 2164, 2675, 2900, 2685)
local ZHEZHI_KAGANE_BOX = make_box(5120, 2880, 2242, 2664, 2300, 2690)

local function zhezhi_resonance_blue(ctx)
  if not ctx.is_real_mode then
    return false
  end
  return ctx.color_percent(ZHEZHI_KAGANE_BOX, char_db.TEXT_WHITE_COLOR) > 0.3
end

local function zhezhi_resonance_available(self, ctx)
  if self.is_current_char and zhezhi_resonance_blue(ctx) then
    return true
  end
  return ctx.resonance_available(self) == true
end

local function zhezhi_judge_forte(self, ctx)
  self.forte = measure_segmented_forte(ctx, ZHEZHI_FORTE_COLOR, ZHEZHI_FORTE_BOX, 3, 0.08)
  return self.forte
end

local function zhezhi_con_lock(self, ctx)
  if self.char_carlotta == nil then
    return true
  end
  local ready = carlotta_get_ready(self.char_carlotta, ctx)
  return ready or ctx.get_current_con(self) < 0.6 or (ctx.is_con_full(self) and not ready)
end

local function zhezhi_resonance_until_not_blue(self, ctx)
  local start_t = ctx.now()
  while not ctx.is_done() and not zhezhi_resonance_blue(ctx) and (ctx.now() - start_t) <= 0.3 do
    ctx.sleep(50)
  end
  local jump_interval = ctx.now() + 0.4
  while not ctx.is_done()
    and zhezhi_resonance_available(self, ctx)
    and zhezhi_resonance_blue(ctx)
    and (ctx.now() - start_t) <= 4.0 do
    ctx.send_resonance_key(self)
    if ctx.need_fast_perform(self) and (ctx.now() - start_t) > 1.1 then
      break
    end
    if ctx.is_con_full(self) and (self.char_carlotta == nil or zhezhi_con_lock(self, ctx)) then
      break
    end
    if ctx.now() > jump_interval then
      ctx.jump()
      jump_interval = jump_interval + 0.4
    end
    ctx.heavy_attack(self, 0.22)
    ctx.sleep(40)
  end
end

local function zhezhi_do_perform_interlock(self, ctx)
  if self.has_intro then
    ctx.continues_normal_attack(self, 1.3)
  end
  if ctx.flying(self) then
    ctx.wait_until(function()
      return not ctx.flying(self)
    end, 1.2, {
      post_action = function() ctx.click(0.1) end,
      interval = 0.06,
    })
    ctx.continues_right_click(self, 0.05)
  end
  if not zhezhi_resonance_blue(ctx)
    and zhezhi_judge_forte(self, ctx) < 3
    and not (ctx.is_con_full(self) and carlotta_get_ready(self.char_carlotta, ctx)) then
    ctx.continues_normal_attack(self, 1.4)
    if not carlotta_get_ready(self.char_carlotta, ctx) then
      ctx.switch_next_char(self)
      return
    end
  end
  if not zhezhi_resonance_blue(ctx)
    and zhezhi_resonance_available(self, ctx)
    and zhezhi_judge_forte(self, ctx) > 1
    and not (ctx.is_con_full(self) and carlotta_get_ready(self.char_carlotta, ctx)) then
    if zhezhi_con_lock(self, ctx) and ctx.click_liberation(self) then
      ctx.sleep(200)
    end
    ctx.click_resonance(self)
    ctx.continues_normal_attack(self, 0.8)
  end
  if zhezhi_con_lock(self, ctx) then
    if zhezhi_resonance_blue(ctx) and zhezhi_resonance_available(self, ctx) then
      zhezhi_resonance_until_not_blue(self, ctx)
      if zhezhi_con_lock(self, ctx) and ctx.click_liberation(self, { wait_if_cd_ready = 0.5 }) then
        ctx.sleep(200)
      elseif ctx.echo_available(self) then
        ctx.continues_right_click(self, 0.05)
      end
    end
  end
  ctx.click_echo(self, { time_out = 2.0 })
  ctx.switch_next_char(self)
end

M.zhezhi = {
  reset_state = function(self)
    self._resonance_blue = false
    self.char_carlotta = nil
    self.forte = 0
  end,
  get_switch_priority = function(self, ctx, _current_char, _has_intro, _target_low_con)
    if self.char_carlotta ~= nil and carlotta_get_ready(self.char_carlotta, ctx) then
      return P.MUST
    end
    return P.NORMAL
  end,
  do_perform = function(self, ctx)
    if self.char_carlotta ~= nil then
      zhezhi_do_perform_interlock(self, ctx)
      return
    end
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.5)
    end
    ctx.click_liberation(self)
    if (self._resonance_blue or zhezhi_resonance_blue(ctx)) and zhezhi_resonance_available(self, ctx) then
      self._resonance_blue = false
      zhezhi_resonance_until_not_blue(self, ctx)
      ctx.switch_next_char(self)
      return
    elseif zhezhi_resonance_available(self, ctx) and not ctx.is_forte_full(self) then
      -- 回路未满时不提前释放印鹤 E
    elseif zhezhi_resonance_available(self, ctx) and ctx.is_forte_full(self) then
      ctx.click_resonance(self)
      ctx.continues_normal_attack(self, 0.8)
      self._resonance_blue = true
      ctx.switch_next_char(self)
      return
    end
    if not ctx.click_echo(self) then
      ctx.continues_normal_attack(self, 0.1)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 8. 今汐 Jinhsi.py (114 行) ====================

local function jinhsi_switch_next_char(self, ctx)
  ctx.switch_next_char(self, {
    free_intro = self.has_free_intro == true,
    target_low_con = true,
  })
  self.has_free_intro = false
end

local function jinhsi_handle_incarnation(self, ctx)
  self.incarnation = false
  local start_t = ctx.now()
  local animation_start = 0
  local last_op = "resonance"
  while not ctx.is_done() and (ctx.now() - start_t) <= 6.0 do
    if ctx.is_in_team() then
      if last_op == "resonance" then
        ctx.click(0.1)
        last_op = "click"
      else
        ctx.send_resonance_key(self)
        last_op = "resonance"
      end
      if animation_start ~= 0 then
        break
      end
    else
      if animation_start == 0 then
        animation_start = ctx.now()
      end
    end
    ctx.sleep(60)
  end
  if not ctx.click_echo(self) then
    ctx.click(0)
  end
  if animation_start > 0 then
    ctx.add_freeze_duration(animation_start)
  end
end

local function jinhsi_handle_intro(self, ctx)
  local start_t = ctx.now()
  while not ctx.is_done() and (ctx.now() - start_t) < 6.0 do
    local elapsed = ctx.now() - start_t
    if ctx.has_cd(self, "resonance") then
      if elapsed > 0.3 and elapsed < 1.5 then
        self.incarnation_cd = true
        if not ctx.click_echo(self) then
          ctx.click(0)
        end
        return
      elseif elapsed >= 1.5 then
        break
      end
    else
      ctx.send_resonance_key(self)
      ctx.sleep(100)
    end
    ctx.sleep(50)
  end
  self.last_fly_e_time = start_t
  if ctx.click_liberation(self, { send_click = true }) then
    ctx.continues_normal_attack(self, 0.3)
  else
    ctx.continues_normal_attack(self, 1.4)
  end
  self.incarnation = true
  self.incarnation_cd = false
end

M.jinhsi = {
  reset_state = function(self)
    self.last_free_intro = 0
    self.has_free_intro = false
    self.incarnation = false
    self.incarnation_cd = false
    self.last_fly_e_time = 0
  end,
  get_switch_priority = function(self, _ctx, _current_char, has_intro, _target_low_con)
    if has_intro or self.incarnation or self.incarnation_cd then
      return P.MUST
    end
    return P.NO
  end,
  do_perform = function(self, ctx)
    if self.incarnation then
      jinhsi_handle_incarnation(self, ctx)
      jinhsi_switch_next_char(self, ctx)
      return
    elseif self.has_intro or self.incarnation_cd then
      jinhsi_handle_intro(self, ctx)
      jinhsi_switch_next_char(self, ctx)
      return
    end
    ctx.click_echo(self)
    jinhsi_switch_next_char(self, ctx)
  end,
}

return M
