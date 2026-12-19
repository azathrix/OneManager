-- 鸣潮批次 2 角色状态机（1:1 参考 .local/ww512/*.py）：
-- jiyan, lingyang, xiangliyao, youhu, roccia, phoebe, brant, zani, ciaccona, cartethyia, lupa

local char_db = require("char_db")
local P = char_db.SWITCH_PRIORITY
local M = {}

-- ==================== 共享工具 ====================

local function norm_box(ref_w, ref_h, x1, y1, x2, y2)
  return {
    x = x1 / ref_w,
    y = y1 / ref_h,
    w = (x2 - x1) / ref_w,
    h = (y2 - y1) / ref_h,
  }
end

local function find_teammate(ctx, id)
  local list = ctx.chars()
  if type(list) ~= "table" then
    return nil
  end
  for _, c in ipairs(list) do
    if c and c.id == id then
      return c
    end
  end
  return nil
end

local function elapsed_if_set(ctx, t, intro_freeze)
  if type(t) ~= "number" or t <= 0 then
    return 10000
  end
  return ctx.elapsed_freeze(t, intro_freeze)
end

local function click_jump_with_click(ctx, delay_sec, init_click, early_stop_fn)
  local start_t = ctx.now()
  local click_flag = init_click or 0
  local limit = tonumber(delay_sec) or 0.1
  while not ctx.is_done() and (ctx.now() - start_t) <= limit do
    if click_flag == 0 then
      ctx.jump()
      ctx.sleep(10)
    else
      ctx.click(0)
    end
    click_flag = 1 - click_flag
    if early_stop_fn and early_stop_fn() then
      return
    end
    ctx.sleep(40)
  end
end

--- 1:1 对齐 OK-WW calculate_forte_num（使用 ctx.dft_peak_count；修复 Phoebe.py:422 错用循环终值 i 的上游 bug）。
local function count_forte_segments(ctx, box, color_range, num, from_right, min_freq, max_freq, min_amp)
  local step = box.w / num
  local f_lo = tonumber(min_freq) or 9
  local f_hi = tonumber(max_freq) or 11
  local amp_th = tonumber(min_amp) or 100
  local function hit_seg(idx)
    local sub = { x = box.x + (idx - 1) * step, y = box.y, w = step, h = box.h }
    local freq, amp = ctx.dft_peak_count(sub, color_range, 1, nil, nil)
    return (freq >= f_lo and freq <= f_hi) or (amp >= amp_th)
  end
  if from_right then
    for idx = num, 1, -1 do
      if hit_seg(idx) then
        return idx
      end
    end
    return 0
  end
  local count = 0
  for idx = 1, num do
    if hit_seg(idx) then
      count = count + 1
    else
      break
    end
  end
  return count
end

-- ==================== 赞妮 / 菲比 联动共享常量与函数 ====================

local ZANI_STATE = {
  FORTE_FULL = 1,
  CON_FULL = 2,
  DONE = 3,
  FAILED = 4,
  INTERRUPTED = 5,
}

local ZANI_NOT_LIBER_BOX = norm_box(2560, 1440, 1909, 1274, 1957, 1322)
local ZANI_LIBER_BOX = norm_box(2560, 1440, 1779, 1273, 1830, 1322)
local ZANI_ATTACK_BOX = norm_box(2560, 1440, 1853, 1233, 1964, 1344)
local ZANI_FORTE_BOX = norm_box(3840, 2160, 1628, 1997, 2183, 2003)
local ZANI_BLAZES_BOX = norm_box(3840, 2160, 1627, 2014, 2176, 2017)

local ZANI_BLAZES_COLOR = { r = { 231, 255 }, g = { 239, 255 }, b = { 171, 201 } }
local ZANI_FORTE_COLOR = { r = { 239, 255 }, g = { 222, 255 }, b = { 156, 196 } }
local ZANI_LIGHT_COLOR = { r = { 245, 255 }, g = { 245, 255 }, b = { 205, 225 } }

local function round_up_2(v)
  return math.ceil((tonumber(v) or 0) * 100 - 1e-9) / 100
end

local function round_half_up_3(v)
  return math.floor((tonumber(v) or 0) * 1000 + 0.5) / 1000
end

local function zani_liberation_time_left(self, ctx)
  if not self.in_liberation or (self.liberation_time or -1) <= 0 then
    return 0
  end
  return 20 - ctx.elapsed_freeze(self.liberation_time)
end

local function zani_get_state(self, ctx)
  if self.state == 1 and zani_liberation_time_left(self, ctx) <= 0 then
    self.blazes = -1
    self.state = 0
  end
  return self.state or 0
end

-- ==================== 忌炎 Jiyan.py ====================

M.jiyan = {
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 2.0)
    end
    if ctx.click_liberation(self) then
      local start_t = ctx.now()
      while not ctx.is_done() and (ctx.now() - start_t) < 12.0 do
        if ctx.click_resonance(self) then
          ctx.click(0, { button = "middle" })
        end
        ctx.normal_attack(self)
        ctx.sleep(40)
      end
      ctx.switch_next_char(self)
      return
    end
    local i = 0
    local loop_start = ctx.now()
    while not ctx.is_done()
      and (ctx.now() - loop_start) < 12.0
      and not ctx.is_forte_full(self)
      and not ctx.is_con_full(self)
    do
      if i % 4 == 0 then
        ctx.heavy_attack(self, 0.6)
        if ctx.resonance_available(self) or ctx.echo_available(self) then
          ctx.click(0, { button = "middle" })
          break
        end
        i = 0
      end
      ctx.normal_attack(self)
      ctx.sleep(40)
      i = i + 1
    end
    if not ctx.is_forte_full(self) and ctx.resonance_available(self) then
      ctx.click_resonance(self, { post_sleep = 1.0 })
    end
    if ctx.echo_available(self) then
      ctx.click_echo(self)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 凌阳 Lingyang.py ====================

local LINGYANG_FIELD_TIME_OUT = 8.0
local LINGYANG_INTRO_ATTACK_TIME = 0.8
local LINGYANG_POST_LIB_ATTACK_TIME = 1.0

local function lingyang_perform_lion_cycle(self, ctx)
  local start_t = ctx.now()
  while not ctx.is_done() and ctx.elapsed_freeze(start_t) < LINGYANG_FIELD_TIME_OUT do
    if ctx.is_con_full(self) and ctx.elapsed_freeze(start_t) > 2.0 then
      break
    end
    if ctx.is_mouse_forte_full(self) then
      if ctx.heavy_click_forte(self, function() return ctx.is_mouse_forte_full(self) end) then
        ctx.continues_normal_attack(self, 0.4)
      else
        ctx.sleep(40)
      end
    elseif ctx.resonance_available(self) then
      if ctx.click_resonance(self, { send_click = true, time_out = 1 }) then
        ctx.continues_normal_attack(self, 0.35)
      else
        ctx.sleep(40)
      end
    elseif ctx.liberation_available(self) then
      if not ctx.click_liberation(self, { send_click = true, wait_if_cd_ready = 0 }) then
        ctx.sleep(40)
      end
    else
      ctx.click(0.1)
      ctx.sleep(50)
    end
  end
end

M.lingyang = {
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, LINGYANG_INTRO_ATTACK_TIME)
    end
    ctx.wait_down(self)
    ctx.click_echo(self, { time_out = 0 })
    if ctx.liberation_available(self) then
      if ctx.click_liberation(self, { send_click = true }) then
        ctx.continues_normal_attack(self, LINGYANG_POST_LIB_ATTACK_TIME)
      end
    end
    lingyang_perform_lion_cycle(self, ctx)
    ctx.switch_next_char(self)
  end,
}

-- ==================== 相里要 Xiangliyao.py ====================

M.xiangliyao = {
  reset_state = function(self)
    self.liberation_time = -1
  end,
  do_perform = function(self, ctx)
    ctx.wait_down(self)
    if ctx.click_liberation(self) then
      self.liberation_time = ctx.now()
    end
    if elapsed_if_set(ctx, self.liberation_time, false) < 25.0 then
      local t0 = ctx.now()
      while not ctx.is_done() and (ctx.now() - t0) < 10.0 do
        if ctx.click_resonance(self, { send_click = true }) then
          break
        end
        ctx.continues_normal_attack(self, 1.0)
      end
    elseif ctx.echo_available(self) then
      ctx.click_echo(self)
    else
      ctx.click_resonance(self, { send_click = true })
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 釉瑚 Youhu.py ====================

M.youhu = {
  do_perform = function(self, ctx)
    ctx.wait_intro(self, 1.2, true)
    ctx.click_echo(self, { time_out = 0 })
    ctx.click_liberation(self)
    if not ctx.click_resonance(self, { send_click = true }) then
      ctx.heavy_click_forte(self, function() return ctx.is_mouse_forte_full(self) end)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 洛可可 Roccia.py ====================

local ROCCIA_AIR_FORTE_AREA = norm_box(3840, 2160, 1580, 1930, 2190, 2040)

local function roccia_air_forte_ready(self, ctx)
  local first = ctx.find_one("roccia_air_forte", { box = ROCCIA_AIR_FORTE_AREA, threshold = 0.7 })
  local second = ctx.find_one("roccia_air_forte_second", { box = ROCCIA_AIR_FORTE_AREA, threshold = 0.8 })
  self._air_forte_charges = (first or second) and 1 or 0
  if first and second then
    local fx = tonumber(first.x) or 0
    local sx = tonumber(second.x) or 0
    local fw = tonumber(first.width) or tonumber(first.w) or 0
    local sw = tonumber(second.width) or tonumber(second.w) or 0
    if math.abs(fx - sx) > math.max(fw, sw) then
      self._air_forte_charges = 2
    end
  end
  return (self._air_forte_charges or 0) > 0
end

local function roccia_switch_next_char(self, ctx, opts)
  local switched = ctx.switch_next_char(self, opts)
  if switched then
    local next_char = ctx.get_current_char()
    if next_char and next_char ~= self and next_char.has_intro then
      next_char.has_tool_box = true
    end
  end
  return switched
end

local function roccia_plunge(self, ctx)
  if ctx.need_fast_perform(self) then
    ctx.normal_attack_until_can_switch(self)
    return false
  end
  local start_t = ctx.now()
  local last_ready = start_t
  local entered_air = false
  local last_air_seen = start_t
  local pending_air_charges = 0
  while not ctx.is_done() and (ctx.now() - start_t) < 8.0 do
    local visible_air = roccia_air_forte_ready(self, ctx)
    local airborne = visible_air
    local mouse_ready = (not airborne) and (ctx.is_mouse_forte_full(self) and true or false)
    local now = ctx.now()
    if visible_air then
      last_air_seen = now
      -- 仅预留本次长按消耗后仍剩余的空中段数
      pending_air_charges = math.max(0, (self._air_forte_charges or 0) - 1)
    elseif pending_air_charges > 0 and (now - last_air_seen) < 0.9 and mouse_ready then
      airborne = true
      pending_air_charges = pending_air_charges - 1
    end
    local ready = airborne or mouse_ready
    if ready then
      last_ready = now
    elseif (now - last_ready) > 0.45 then
      if pending_air_charges == 0 or (now - last_air_seen) >= 0.9 then
        break
      end
    end
    entered_air = entered_air or visible_air
    if not ready then
      ctx.sleep(50)
    else
      -- 1:1 对齐 Roccia.py:53, 83-92：持续按住 W 叠加左键重击（pcall 兜底松开 W）
      local ok_rc, err_rc = pcall(function()
        ctx.key_down("w")
        ctx.heavy_attack(self, airborne and 0.4 or 1.6)
      end)
      ctx.key_up("w")
      if not ok_rc then error(err_rc) end
      ctx.sleep(80)
    end
  end
  return entered_air
end

M.roccia = {
  reset_state = function(self)
    self.plunge_count = 0
    self.last_e = -1
    self.last_intro = -1
    self.can_plunge = false
    self._air_forte_charges = 0
  end,
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.heavy_attack(self, 1.6)
      ctx.sleep(100)
      self.last_intro = ctx.now()
      roccia_plunge(self, ctx)
      if not ctx.liberation_available(self) and not ctx.resonance_available(self) then
        roccia_switch_next_char(self, ctx)
        return
      end
    end
    local liberated = ctx.click_liberation(self)
    if ctx.click_resonance(self) or not liberated then
      roccia_plunge(self, ctx)
      roccia_switch_next_char(self, ctx)
      return
    end
    ctx.click_echo(self)
    roccia_switch_next_char(self, ctx)
  end,
}

-- ==================== 菲比 Phoebe.py ====================

local PHOEBE_STATE = {
  SUCCESS = 1,
  UNAVAILABLE = 2,
  TIMEOUT = 3,
}

local PHOEBE_MIDDLE_STAR_BOX = norm_box(3840, 2160, 1890, 2010, 1915, 2030)
local PHOEBE_FORTE_BOX = norm_box(3840, 2160, 1633, 2004, 2160, 2014)
local PHOEBE_RESONANCE_BOX = norm_box(2560, 1440, 2110, 1236, 2217, 1343)

local PHOEBE_BLUE_COLOR = { r = { 124, 134 }, g = { 176, 186 }, b = { 250, 255 } }

local PHOEBE_FORTE_LIGHT_COLOR = { r = { 240, 255 }, g = { 240, 255 }, b = { 165, 195 } }
local PHOEBE_FORTE_BLUE_COLOR = { r = { 225, 255 }, g = { 225, 255 }, b = { 190, 225 } }
local PHOEBE_STAR_LIGHT_COLOR = { r = { 235, 255 }, g = { 220, 250 }, b = { 160, 190 } }
local PHOEBE_STAR_BLUE_COLOR = { r = { 240, 255 }, g = { 240, 255 }, b = { 240, 255 } }

local function phoebe_state_tbl(self)
  if type(self.state) ~= "table" then
    self.state = {
      enter_status = 0,
      starflash_combo = 0,
      liberation = 0,
      outro = 0,
      priority_liberation_cast = 0,
    }
  end
  return self.state
end

local function phoebe_reset_action(self)
  if self.attribute == 2 then
    self.state = {
      enter_status = 0,
      starflash_combo = 0,
      liberation = 0,
      outro = 0,
      priority_liberation_cast = 0,
    }
  end
end

local function phoebe_is_forte_full(self, ctx)
  if not self.star_available then
    return ctx.is_forte_full(self)
  end
  return ctx.is_mouse_forte_full(self)
end

local function phoebe_confession_ready(ctx)
  return ctx.color_percent_ring(PHOEBE_RESONANCE_BOX, PHOEBE_BLUE_COLOR, 0.425, 0.490) > 0.15
end

local function phoebe_check_middle_star(self, ctx)
  if self.star_available then
    return true
  end
  if self.attribute == 1 then
    if ctx.color_percent(PHOEBE_MIDDLE_STAR_BOX, PHOEBE_STAR_LIGHT_COLOR) > 0.25 then
      self.star_available = true
      return true
    end
  elseif self.attribute == 2 then
    if ctx.color_percent(PHOEBE_MIDDLE_STAR_BOX, PHOEBE_STAR_BLUE_COLOR) > 0.25 then
      self.star_available = true
      return true
    end
  end
  return false
end

local function phoebe_get_prayer_condition(self, ctx)
  if not phoebe_check_middle_star(self, ctx) then
    return function() return phoebe_is_forte_full(self, ctx) end
  elseif phoebe_confession_ready(ctx) then
    return function() return phoebe_confession_ready(ctx) end
  else
    return function() return false end
  end
end

local function phoebe_judge_forte(self, ctx)
  if self.attribute == 1 then
    return count_forte_segments(ctx, PHOEBE_FORTE_BOX, PHOEBE_FORTE_LIGHT_COLOR, 4, false, 9, 11, 25)
  end
  return count_forte_segments(ctx, PHOEBE_FORTE_BOX, PHOEBE_FORTE_BLUE_COLOR, 2, false, 18, 20, 50)
end

local function phoebe_decide_teammate(self, ctx)
  local zani = find_teammate(ctx, "zani")
  if zani then
    self.char_zani = zani
    self.attribute = 2
  elseif ctx.has_char("cartethyia") and ctx.has_char("rover") then
    self.attribute = 2
  else
    self.attribute = 1
  end
end

local function phoebe_get_zani_state(self, ctx)
  if self.attribute == 2 and self.char_zani ~= nil then
    return zani_get_state(self.char_zani, ctx)
  end
  return nil
end

local function phoebe_absolution_or_confession(self, ctx)
  ctx.wait_in_team(3.0)
  local cond = phoebe_get_prayer_condition(self, ctx)
  if not cond() then
    return PHOEBE_STATE.UNAVAILABLE
  end
  local outer_start = ctx.now()
  while not ctx.is_done() and cond() do
    if (ctx.now() - outer_start) > 2.0 then
      return PHOEBE_STATE.TIMEOUT
    end
    if self.attribute == 2 then
      local hold_start = ctx.now()
      local min_until = hold_start + 0.4
      ctx.hold_resonance(self, 1.0, function()
        local now = ctx.now()
        return (cond() or now < min_until) and (now - hold_start) <= 1.0
      end)
    else
      -- 1:1 对齐 Phoebe.py:299-311：主 C 赦罪形态持续按住并在满足条件且 >=0.4s 后实时松手
      local hold_start = ctx.now()
      local min_until = hold_start + 0.4
      ctx.heavy_attack(self, 1.0, {
        check_fn = function()
          local now = ctx.now()
          return (cond() or now < min_until) and (now - hold_start) <= 1.0
        end,
      })
    end
    if ctx.flying(self) then
      ctx.wait_until(function() return not ctx.flying(self) end, 2.0, {
        post_action = function()
          ctx.click(0.1)
          ctx.sleep(100)
        end,
      })
      outer_start = ctx.now()
    end
    ctx.sleep(40)
  end
  if ctx.is_done() then
    return PHOEBE_STATE.TIMEOUT
  end
  ctx.continues_right_click(self, 0.05)
  self.star_available = true
  phoebe_reset_action(self)
  local st = phoebe_state_tbl(self)
  st.enter_status = (st.enter_status or 0) + 1
  return PHOEBE_STATE.SUCCESS
end

local function phoebe_perform_heavy_attack(self, ctx)
  if phoebe_absolution_or_confession(self, ctx) ~= PHOEBE_STATE.UNAVAILABLE then
    return false
  end
  local outer_start = ctx.now()
  while not ctx.is_done() and phoebe_is_forte_full(self, ctx) do
    if (ctx.now() - outer_start) > 2.0 then
      return false
    end
    local hit_fly = false
    ctx.heavy_attack(self, 0.5, {
      check_fn = function()
        if ctx.flying(self) then
          hit_fly = true
          return false
        end
        return phoebe_is_forte_full(self, ctx)
      end,
    })
    if not hit_fly and not phoebe_is_forte_full(self, ctx) then
      return true
    end
    if hit_fly or ctx.flying(self) then
      ctx.wait_until(function() return not ctx.flying(self) end, 2.0, {
        post_action = function()
          ctx.click(0.1)
          ctx.sleep(100)
        end,
      })
      outer_start = ctx.now()
    end
    ctx.sleep(40)
  end
  return true
end

local function phoebe_starflash_combo(self, ctx)
  local start_t = ctx.now()
  local check_forte = start_t
  local cond = phoebe_get_prayer_condition(self, ctx)
  if not cond() and not phoebe_is_forte_full(self, ctx) then
    while not ctx.is_done() and not phoebe_is_forte_full(self, ctx) do
      if ctx.flying(self) then
        ctx.shorekeeper_auto_dodge(function() return ctx.flying(self) end)
      end
      ctx.click(0)
      if (ctx.now() - start_t) > 5.0 then
        return
      end
      if (ctx.now() - check_forte) > 1.0 then
        if cond() or phoebe_judge_forte(self, ctx) == 0 then
          return
        end
      else
        check_forte = ctx.now()
      end
      ctx.sleep(40)
    end
    ctx.continues_right_click(self, 0.05)
  end
  if phoebe_perform_heavy_attack(self, ctx) then
    local st = phoebe_state_tbl(self)
    st.starflash_combo = (st.starflash_combo or 0) + 1
  end
end

local function phoebe_click_resonance_once(self, ctx)
  local start_t = ctx.now()
  while not ctx.is_done() and ctx.resonance_available(self) do
    if (ctx.now() - start_t) > 0.5 then
      return true
    end
    ctx.send_resonance_key(self)
    ctx.sleep(40)
  end
  return false
end

local function phoebe_cast_remaining_skills(self, ctx, liber)
  if liber == nil then
    liber = true
  end
  local skill_count = (self.attribute == 1) and 4 or ((self.attribute == 2) and 2 or 0)
  if skill_count == 0 then
    return -1
  end
  local start_t = -1
  local st = phoebe_state_tbl(self)
  for _ = 1, skill_count do
    if ctx.is_done() then
      break
    end
    if liber and (st.liberation or 0) < 1 then
      if ctx.liberation_available(self) and ctx.click_liberation(self, { send_click = false }) then
        st.liberation = (st.liberation or 0) + 1
      end
    end
    if phoebe_judge_forte(self, ctx) > 0 then
      phoebe_starflash_combo(self, ctx)
      ctx.sleep(40)
      start_t = ctx.now()
    end
  end
  return start_t
end

local function phoebe_check_attribute_mismatch(self, ctx)
  local star_light_pct = ctx.color_percent(PHOEBE_MIDDLE_STAR_BOX, PHOEBE_STAR_LIGHT_COLOR)
  local star_blue_pct = ctx.color_percent(PHOEBE_MIDDLE_STAR_BOX, PHOEBE_STAR_BLUE_COLOR)
  local attribute
  if star_light_pct > 0.25 or star_blue_pct > 0.25 then
    attribute = (star_light_pct > star_blue_pct) and 1 or 2
  else
    self.star_available = false
    return false
  end
  if self.attribute ~= attribute then
    local old_attr = self.attribute
    self.attribute = attribute
    phoebe_cast_remaining_skills(self, ctx, false)
    self.attribute = old_attr
    return true
  end
  return false
end

local function phoebe_try_liberation_now(self, ctx)
  if self.star_available and not ctx.flying(self) and ctx.liberation_available(self) then
    if ctx.click_liberation(self, { send_click = true }) then
      local st = phoebe_state_tbl(self)
      st.liberation = (st.liberation or 0) + 1
      st.priority_liberation_cast = 1
      return true
    end
  end
  return false
end

local function phoebe_try_cast_liberation_before_switch(self, ctx)
  local st = phoebe_state_tbl(self)
  if self.attribute ~= 2 or (st.priority_liberation_cast or 0) ~= 0 then
    return false
  end
  if not self.star_available or ctx.flying(self) or not ctx.liberation_available(self) then
    return false
  end
  if ctx.click_liberation(self, { send_click = true }) then
    st.priority_liberation_cast = 1
    st.liberation = (st.liberation or 0) + 1
    return true
  end
  return false
end

local function phoebe_ensure_first_rotation_con(self, ctx)
  if not self.first_rotation_done then
    self.first_rotation_done = true
    if not ctx.is_con_full(self) then
      ctx.continues_normal_attack(self, 5.0, { until_con_full = true })
    end
  end
end

local function phoebe_switch_next_char(self, ctx, opts)
  phoebe_try_cast_liberation_before_switch(self, ctx)
  if self.attribute == 2 and ctx.is_con_full(self) then
    ctx.click_echo(self)
    local st = phoebe_state_tbl(self)
    st.outro = (st.outro or 0) + 1
  end
  return ctx.switch_next_char(self, opts)
end

local function phoebe_zani_linkage(self, ctx)
  local result = phoebe_get_zani_state(self, ctx)
  if self.char_zani and (self.char_zani.blazes or -1) >= 0.9 then
    if not ctx.resonance_available(self) then
      if result == 0 or zani_liberation_time_left(self.char_zani, ctx) > 3 then
        ctx.continues_normal_attack(self, 1.0, { interval = 0.15 })
      end
    elseif self.first_rotation_done and not phoebe_confession_ready(ctx) then
      -- 首轮跳过 E；告解就绪时不短按 E 避免打断协奏轴
      ctx.click_resonance(self, { send_click = false })
    end
    return true
  end
  if result == 1 then
    phoebe_cast_remaining_skills(self, ctx, true)
    return true
  end
  return false
end

M.phoebe = {
  reset_state = function(self)
    self.perform_intro = 0
    self.attribute = 0
    self.star_available = false
    self.char_zani = nil
    self.attribute_mismatch = false
    self.first_rotation_done = false
    self.state = {
      enter_status = 0,
      starflash_combo = 0,
      liberation = 0,
      outro = 0,
      priority_liberation_cast = 0,
    }
  end,
  get_switch_priority = function(self, ctx, _current_char, has_intro, _target_low_con)
    if not has_intro and (self.last_outro_time or -1) > 0 and ctx.elapsed_freeze(self.last_outro_time, true) < 4.5 then
      return P.NO
    end
    return P.NORMAL
  end,
  do_perform = function(self, ctx)
    self.last_outro_time = -1
    local start_t = ctx.now()
    if (self.attribute or 0) == 0 then
      phoebe_decide_teammate(self, ctx)
    end
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.5)
    else
      ctx.sleep(10)
    end
    phoebe_try_liberation_now(self, ctx)

    if self.attribute == 1 then
      ctx.click_echo(self, { time_out = 0 })
    end
    if ctx.flying(self) then
      ctx.continues_normal_attack(self, 0.1)
      phoebe_switch_next_char(self, ctx)
      return
    end

    local attribute_mismatch = phoebe_check_attribute_mismatch(self, ctx)
    if self.attribute == 2 and self.char_zani ~= nil then
      if not self.star_available then
        phoebe_absolution_or_confession(self, ctx)
      end
      if phoebe_zani_linkage(self, ctx) then
        phoebe_switch_next_char(self, ctx)
        return
      end
    end

    local wait_ui_time = 0.35 - (ctx.now() - start_t)
    if wait_ui_time > 0 and self.star_available and phoebe_judge_forte(self, ctx) == 0 then
      ctx.continues_normal_attack(self, wait_ui_time)
    end

    local status_entered = phoebe_absolution_or_confession(self, ctx)
    if (not attribute_mismatch or status_entered == PHOEBE_STATE.SUCCESS)
      and self.star_available
      and ctx.click_liberation(self, { send_click = true })
    then
      local st = phoebe_state_tbl(self)
      st.liberation = (st.liberation or 0) + 1
      st.priority_liberation_cast = 1
    end
    if status_entered == PHOEBE_STATE.SUCCESS or phoebe_judge_forte(self, ctx) > 0 then
      phoebe_starflash_combo(self, ctx)
      phoebe_try_liberation_now(self, ctx)
      local st = phoebe_state_tbl(self)
      if self.attribute == 2
        and (st.starflash_combo or 0) < 2
        and phoebe_get_zani_state(self, ctx) ~= 1
      then
        phoebe_starflash_combo(self, ctx)
      end
    end
    phoebe_try_liberation_now(self, ctx)
    if ctx.resonance_available(self) then
      if self.attribute == 2 then
        if not phoebe_confession_ready(ctx) and self.first_rotation_done then
          phoebe_click_resonance_once(self, ctx)
        end
      else
        ctx.click_resonance(self)
      end
      phoebe_ensure_first_rotation_con(self, ctx)
      phoebe_switch_next_char(self, ctx)
      return
    end
    ctx.continues_normal_attack(self, 0.1)
    phoebe_ensure_first_rotation_con(self, ctx)
    phoebe_switch_next_char(self, ctx)
  end,
}

-- ==================== 布兰特 Brant.py ====================

local function brant_still_in_liberation(self, ctx)
  return elapsed_if_set(ctx, self.last_liberation, false) < 12.0
end

local function brant_decide_teammate(self, ctx)
  if (self.attribute or 0) > 0 then
    return
  end
  self.char_lupa = find_teammate(ctx, "lupa")
  self.attribute = 1
end

local function brant_resonance_forte_full(self, ctx)
  local start_t = ctx.now()
  while not ctx.is_done() and ctx.resonance_available(self) and ctx.is_forte_full(self) do
    ctx.send_resonance_key(self)
    if (ctx.now() - start_t) > 1.0 then
      break
    end
    ctx.sleep(40)
  end
end

local function brant_wait_down(self, ctx, time_out, click)
  if click == nil then
    click = true
  end
  ctx.wait_until(function() return not ctx.flying(self) end, time_out or 1.2, {
    post_action = click and function() ctx.click(0.1) end or nil,
  })
end

local function brant_perform_in_outro(self, ctx)
  local start_t = ctx.now()
  local timeout = 1.5
  local liber = false
  if brant_still_in_liberation(self, ctx) then
    timeout = 10.0
    liber = true
  end
  while not ctx.is_done() do
    if ctx.is_forte_full(self) and ctx.resonance_available(self) then
      brant_resonance_forte_full(self, ctx)
      self.last_liberation = -1
      brant_wait_down(self, ctx, 4.0)
      if liber then
        break
      end
    end
    if ctx.liberation_available(self) and ctx.click_liberation(self) then
      start_t = ctx.now()
      timeout = 10.0
      liber = true
    end
    if (ctx.now() - start_t) > timeout then
      break
    end
    -- 1:1 对齐 Brant.py:91-106：有悬浮器且不在空中时先 flick_resonance 再跳 A
    if ctx.has_lavitator() and not ctx.flying(self) then
      if ctx.resonance_available(self) then
        ctx.wait_until(function() return ctx.current_resonance() > 0 end, 0.2, {
          post_action = function() ctx.click(0.1) end,
          interval = 0.05,
        })
      end
      if ctx.current_resonance() > 0 and ctx.resonance_available(self) then
        ctx.wait_until(function() return not ctx.resonance_available(self) end, 0.2, {
          post_action = function() ctx.send_resonance_key(self) end,
          interval = 0.05,
        })
      end
      ctx.sleep(200)
    end
    ctx.jump()
    ctx.click(0)
    ctx.sleep(40)
  end
  ctx.click_echo(self)
  return true
end

M.brant = {
  check_f_on_switch = false,
  reset_state = function(self)
    self.perform_anchor = -1
    self.attribute = 0
    self.char_lupa = nil
    self.check_f_on_switch = false
  end,
  get_switch_priority = function(self, ctx, current_char, has_intro, _target_low_con)
    brant_decide_teammate(self, ctx)
    if elapsed_if_set(ctx, self.perform_anchor, true) < 4.0 then
      return P.NO
    end
    if brant_still_in_liberation(self, ctx) then
      return P.MUST
    end
    if has_intro and current_char and (current_char.id == "lupa" or current_char.canonical_template == "char_lupa") then
      return P.MUST
    end
    return P.NORMAL
  end,
  do_perform = function(self, ctx)
    brant_decide_teammate(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.3)
      if self.has_sub_dps_intro and ctx.check_outro(self) == "char_lupa" and brant_perform_in_outro(self, ctx) then
        ctx.switch_next_char(self)
        return
      end
    end
    ctx.f_break(self)
    if ctx.is_forte_full(self) and ctx.resonance_available(self) then
      brant_resonance_forte_full(self, ctx)
      self.last_liberation = -1
      self.perform_anchor = ctx.now()
      if ctx.echo_available(self) then
        ctx.click_echo(self)
      end
    end
    if not ctx.need_fast_perform(self) and not ctx.is_forte_full(self) and ctx.click_liberation(self) then
      ctx.continues_normal_attack(self, 0.8)
    end
    click_jump_with_click(ctx, 1.3, 0)
    if ctx.is_forte_full(self) and ctx.resonance_available(self) then
      brant_resonance_forte_full(self, ctx)
      self.perform_anchor = ctx.now()
      ctx.switch_next_char(self)
      return
    end
    if not brant_still_in_liberation(self, ctx) and ctx.echo_available(self) then
      ctx.click_echo(self)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 赞妮 Zani.py ====================

local function zani_crisis_time_left(self, ctx)
  if (self.crisis_time or -1) <= 0 then
    return 0
  end
  return 1.6 - ctx.elapsed_freeze(self.crisis_time, true)
end

local function zani_update_blazes(self, ctx)
  self.blazes = round_up_2(ctx.color_percent(ZANI_BLAZES_BOX, ZANI_BLAZES_COLOR))
end

local function zani_get_forte(ctx)
  return round_half_up_3(ctx.color_percent(ZANI_FORTE_BOX, ZANI_FORTE_COLOR))
end

local function zani_decide_teammate(self, ctx)
  local phoebe = find_teammate(ctx, "phoebe")
  if phoebe then
    self.char_phoebe = phoebe
    self.blazes_threshold = 0.6
  else
    self.blazes_threshold = 0.4
  end
end

local function zani_check_liber(self, ctx)
  if not ctx.is_in_team() then
    return self.in_liberation == true
  end
  if ctx.find_one("target_enemy_long_inner", { box = ZANI_NOT_LIBER_BOX, threshold = 0.75 }) then
    self.in_liberation = false
  elseif ctx.find_one("target_enemy_long_inner", { box = ZANI_LIBER_BOX, threshold = 0.75 }) then
    self.in_liberation = true
  end
  return self.in_liberation == true
end

local function zani_is_nightfall_ready(ctx, threshold)
  local pct = ctx.color_percent_ring(ZANI_ATTACK_BOX, ZANI_LIGHT_COLOR, 0.425, 0.490)
  return pct > (threshold or 0.15)
end

local function zani_wait_until(ctx, cond_fn, cond2_fn, post_action, time_out, settle_time)
  local limit = tonumber(time_out) or 0
  if limit <= 0 then
    return false
  end
  local settle = tonumber(settle_time) or 0
  local start_t = ctx.now()
  local stable_start = nil
  while not ctx.is_done() and (ctx.now() - start_t) < limit do
    if cond_fn() then
      if settle == 0 then
        return true
      end
      if stable_start == nil then
        stable_start = ctx.now()
      elseif (ctx.now() - stable_start) >= settle then
        return true
      end
    else
      stable_start = nil
    end
    if cond2_fn and cond2_fn() then
      return ZANI_STATE.INTERRUPTED
    end
    if post_action then
      post_action()
    end
    ctx.sleep(40)
  end
  return false
end

local function zani_wait_resonance_not_gray(self, ctx, send_click, liber_time_check, timeout)
  local cond = function() return ctx.current_resonance() ~= 0 end
  local cond2 = liber_time_check and function() return zani_liberation_time_left(self, ctx) < 1.7 end or nil
  local post = send_click and function() ctx.click(0.1) end or nil
  return zani_wait_until(ctx, cond, cond2, post, timeout or 2.5, 0.1)
end

local function zani_wait_crisis_protocol_end(self, ctx)
  if zani_crisis_time_left(self, ctx) <= 0 then
    return ZANI_STATE.DONE
  end
  if elapsed_if_set(ctx, self.last_res, false) < 5.0 then
    zani_wait_until(ctx, function() return zani_crisis_time_left(self, ctx) <= 0 end, nil, nil, 2.0, 0)
  else
    zani_wait_resonance_not_gray(self, ctx, false, false, 2.5)
  end
end

local function zani_check_forte_action(self, ctx)
  local start_t = ctx.now()
  local last_check_time = 0
  local last_value = -1
  local started_checking = false
  return function()
    local now = ctx.now()
    if (now - start_t) > 0.8 then
      started_checking = true
    end
    if not started_checking then
      return false
    end
    if (now - last_check_time) >= 0.2 then
      local current_value = zani_get_forte(ctx)
      if last_value > 0 then
        local gap = current_value - last_value
        if gap < 0.01 and not ctx.is_e_forte_full(self) then
          ctx.continues_right_click(self, 0.05)
          self.dodge_time = ctx.now()
          return true
        end
      end
      last_value = current_value
      last_check_time = now
    end
    return false
  end
end

local function zani_wait_forte_full(self, ctx, timeout, send_click, check_forte, settle_time)
  if (tonumber(timeout) or 0) <= 0 then
    return ZANI_STATE.DONE
  end
  local cond2 = function() return ctx.flying(self) end
  if check_forte then
    local pre_action_fn = zani_check_forte_action(self, ctx)
    cond2 = function() return ctx.flying(self) or pre_action_fn() end
  end
  local post = send_click and function() ctx.click(0.1) end or nil
  local res = zani_wait_until(ctx, function() return ctx.is_e_forte_full(self) end, cond2, post, timeout, settle_time or 0)
  if res == ZANI_STATE.INTERRUPTED then
    return ZANI_STATE.INTERRUPTED
  elseif res then
    return ZANI_STATE.FORTE_FULL
  end
  return ZANI_STATE.DONE
end

local function zani_click_liber2(self, ctx)
  local start_t = ctx.now()
  local abs_start = start_t
  local send_key = true
  ctx.set_in_liberation(true)
  local ok_z2, err_z2 = pcall(function()
    while not ctx.is_done() and not ctx.find_one("target_enemy_long_inner", { box = ZANI_NOT_LIBER_BOX, threshold = 0.75 }) do
      if (ctx.now() - start_t) > 6.0 or (ctx.now() - abs_start) > 12.0 then
        if not zani_check_liber(self, ctx) then
          zani_update_blazes(self, ctx)
        end
        return false
      end
      if ctx.current_resonance() == 0 then
        start_t = ctx.now()
      elseif (ctx.now() - start_t) > 1.5 then
        send_key = false
      end
      if send_key then
        ctx.send_liberation_key(self)
      end
      ctx.sleep(40)
    end
    return true
  end)
  ctx.set_in_liberation(false)
  if not ok_z2 then error(err_z2) end
  if err_z2 ~= true or ctx.is_done() then
    return false
  end
  local current = ctx.now()
  local duration = 2.25
  if (current - start_t) >= duration then
    self.last_liber2 = current
    ctx.add_freeze_duration(current - duration, duration, 0)
  end
  self.in_liberation = false
  self.blazes = -1
  self.liberation_time = -1
  self.state = 0
  return true
end

local function zani_should_end_liberation(self, ctx, time_only)
  if zani_liberation_time_left(self, ctx) < 1.7 then
    return true
  end
  if time_only or zani_is_nightfall_ready(ctx) then
    return false
  end
  if zani_wait_resonance_not_gray(self, ctx, true, true, 2.5) == ZANI_STATE.INTERRUPTED then
    return true
  end
  if not ctx.is_mouse_forte_full(self) then
    return true
  end
  return false
end

local function zani_nightfall_combo(self, ctx, cancel_last_smash)
  local start_t = ctx.now()
  if not zani_is_nightfall_ready(ctx) then
    while not ctx.is_done() and (not zani_is_nightfall_ready(ctx) or (ctx.now() - start_t) < 1.6) do
      ctx.click(0)
      if (ctx.now() - start_t) > 3.5 or not self.in_liberation then
        return
      end
      if zani_should_end_liberation(self, ctx, true) and zani_click_liber2(self, ctx) then
        return
      end
      ctx.sleep(40)
    end
  end
  ctx.continues_normal_attack(self, 0.5)
  if cancel_last_smash then
    local smash_start = ctx.now()
    while not ctx.is_done() and zani_is_nightfall_ready(ctx, 0.035) do
      if (ctx.now() - smash_start) > 2.5 then
        break
      end
      ctx.click(0)
      ctx.sleep(40)
    end
    ctx.sleep(250)
    ctx.continues_right_click(self, 0.1)
  else
    self.nightfall_time = ctx.now()
  end
end

local function zani_standard_defense_protocol_combo(self, ctx)
  if ctx.is_e_forte_full(self) then
    return ZANI_STATE.FORTE_FULL
  end
  if ctx.resonance_available(self) then
    ctx.click_resonance(self, { send_click = false })
    ctx.sleep(200)
    ctx.continues_normal_attack(self, 0.2)
    return ZANI_STATE.DONE
  end
  return ZANI_STATE.FAILED
end

local function zani_basic_attack_breakthrough(self, ctx)
  local wait_chair = 1.2
  if (self.chair_time or -1) == -1 then
    local res = zani_standard_defense_protocol_combo(self, ctx)
    if res == ZANI_STATE.FAILED then
      local dodge_elapsed = (self.dodge_time or -1) > 0 and (ctx.now() - self.dodge_time) or 10000
      local sleep_t = 0.3 - dodge_elapsed
      local r1 = zani_wait_forte_full(self, ctx, sleep_t, false, false, 0)
      if r1 ~= ZANI_STATE.DONE then
        return r1
      end
      if ctx.is_e_forte_full(self) then
        return ZANI_STATE.FORTE_FULL
      end
      local hit_full, hit_fly = false, false
      ctx.heavy_attack(self, 0.6, {
        check_fn = function()
          if ctx.is_e_forte_full(self) then
            hit_full = true
            return false
          end
          if ctx.flying(self) then
            hit_fly = true
            return false
          end
          return true
        end,
      })
      if hit_fly then
        return ZANI_STATE.INTERRUPTED
      end
      if hit_full or ctx.is_e_forte_full(self) then
        return ZANI_STATE.FORTE_FULL
      end
      wait_chair = 1.15
      local r2 = zani_wait_forte_full(self, ctx, 0.85, true, false, 0)
      if r2 ~= ZANI_STATE.DONE then
        return r2
      end
    elseif res == ZANI_STATE.FORTE_FULL then
      return ZANI_STATE.FORTE_FULL
    end
  else
    wait_chair = wait_chair - (ctx.now() - self.chair_time)
    self.chair_time = -1
  end
  local r3 = zani_wait_forte_full(self, ctx, wait_chair, false, false, 0)
  if r3 ~= ZANI_STATE.DONE then
    return r3
  end
  ctx.continues_normal_attack(self, 0.2)
  return r3
end

local function zani_crisis_response_protocol_combo(self, ctx)
  if not ctx.is_e_forte_full(self) then
    local result = zani_basic_attack_breakthrough(self, ctx)
    if result == ZANI_STATE.DONE then
      result = zani_wait_forte_full(self, ctx, 2.2, false, true, 0)
      if result == ZANI_STATE.DONE then
        ctx.continues_right_click(self, 0.05)
        self.dodge_time = ctx.now()
      end
    end
    if result ~= ZANI_STATE.FORTE_FULL and not ctx.is_e_forte_full(self) then
      return false
    end
  end
  local start_t = ctx.now()
  ctx.wait_until(function() return not ctx.is_e_forte_full(self) end, 1.0, {
    post_action = function() ctx.send_resonance_key(self) end,
  })
  local current = ctx.now()
  if (current - start_t) < 0.35 then
    return false
  end
  self.crisis_time = current
  return true
end

local function zani_liberation_followup(self, ctx)
  self.crisis_time = -1
  self.state = 1
  self.in_liberation = true
  self.liberation_time = ctx.now()
  zani_check_liber(self, ctx)
  ctx.continues_right_click(self, 0.05)
  ctx.continues_normal_attack(self, 0.15)
  zani_nightfall_combo(self, ctx, true)
  ctx.sleep(100)
  if ctx.is_mouse_forte_full(self) then
    zani_nightfall_combo(self, ctx, false)
  end
end

local function zani_try_liberation(self, ctx, wait_crisis)
  if wait_crisis then
    zani_wait_crisis_protocol_end(self, ctx)
    zani_update_blazes(self, ctx)
  end
  if ctx.echo_available(self) then
    ctx.click_echo(self, { time_out = 0 })
  end
  if ctx.click_liberation(self, { send_click = true }) then
    zani_liberation_followup(self, ctx)
    return true
  end
  return false
end

M.zani = {
  check_f_on_switch = false,
  reset_state = function(self)
    self.intro_motion_freeze_duration = 1.42
    self.liberation_time = -1
    self.in_liberation = false
    self.blazes = -1
    self.blazes_threshold = -1
    self.char_phoebe = nil
    self.crisis_time = -1
    self.nightfall_time = -1
    self.state = 0
    self.chair_time = -1
    self.last_liber2 = -1
    self.dodge_time = -1
    self.attack_breakthrough_time = -1
    self.check_f_on_switch = false
  end,
  wait_switch = function(self, ctx)
    local nf_left = ((self.nightfall_time or -1) > 0) and (2.2 - ctx.elapsed_freeze(self.nightfall_time, true)) or 0
    if self.has_intro and nf_left > 0 and zani_liberation_time_left(self, ctx) >= 2 then
      return true
    end
    return false
  end,
  get_switch_priority = function(self, ctx, _current_char, has_intro, _target_low_con)
    if self.in_liberation then
      return P.MUST
    end
    if has_intro and zani_crisis_time_left(self, ctx) > 0 then
      return P.NO
    end
    return P.NORMAL
  end,
  do_perform = function(self, ctx)
    if (self.blazes_threshold or -1) == -1 then
      zani_decide_teammate(self, ctx)
    end
    ctx.wait_down(self)
    zani_check_liber(self, ctx)

    if self.in_liberation then
      self.state = 1
      if zani_should_end_liberation(self, ctx, false) then
        zani_click_liber2(self, ctx)
      else
        zani_nightfall_combo(self, ctx, false)
      end
      ctx.switch_next_char(self)
      return
    end

    self.state = 0
    ctx.f_break(self)
    self.crisis_time = -1

    zani_update_blazes(self, ctx)
    local forte_full = ctx.is_e_forte_full(self)
    local e_available = ctx.current_resonance() > 0.05
    local liber_avail = ctx.liberation_available(self)
    if self.has_intro and (self.blazes or -1) >= 1 and not liber_avail then
      ctx.sleep(200)
      liber_avail = ctx.liberation_available(self)
      e_available = ctx.current_resonance() > 0.05
    end
    local predicted = (self.blazes or 0) + 0.1

    -- 场景 3：焰光拉满（1.0）且大招就绪，直接开大
    if (self.blazes or -1) >= 1 and liber_avail then
      if not zani_try_liberation(self, ctx, false) then
        ctx.sleep(100)
        zani_try_liberation(self, ctx, false)
      end
      ctx.switch_next_char(self)
      return
    end

    -- 场景 4：强化 E 就绪
    if forte_full then
      local should_liberate = predicted >= self.blazes_threshold
      local success = zani_crisis_response_protocol_combo(self, ctx)
      if success and should_liberate and ctx.liberation_available(self) then
        zani_try_liberation(self, ctx, true)
      end
      ctx.switch_next_char(self)
      return
    end

    -- 场景 1：普通 E 可用，打完强化 E 后即时检查大招
    if e_available then
      local success = zani_crisis_response_protocol_combo(self, ctx)
      if success and (self.blazes or -1) >= self.blazes_threshold and ctx.liberation_available(self) then
        zani_try_liberation(self, ctx, true)
      end
      ctx.switch_next_char(self)
      return
    end

    -- 场景 2：E 在 CD，普攻直到可切人
    ctx.normal_attack_until_can_switch(self)
    ctx.switch_next_char(self)
  end,
}

-- ==================== 夏空 Ciaccona.py ====================

local CIACCONA_FORTE_BOX = norm_box(3840, 2160, 1612, 1987, 2188, 2008)
local CIACCONA_FORTE_COLOR = { r = { 70, 100 }, g = { 240, 255 }, b = { 180, 210 } }

local function ciaccona_decide_teammate(self, ctx)
  local list = ctx.chars()
  if type(list) == "table" then
    for _, c in ipairs(list) do
      if c then
        if c.id == "cartethyia" then
          self.cartethyia = c
          self.attribute = 3
          return
        end
        if c.id == "phoebe" or c.id == "zani" then
          self.attribute = 2
          return
        end
      end
    end
  end
  self.attribute = 1
end

local function ciaccona_judge_forte(self, ctx)
  if ctx.is_mouse_forte_full(self) then
    return 3
  end
  return count_forte_segments(ctx, CIACCONA_FORTE_BOX, CIACCONA_FORTE_COLOR, 3, true, 12, 14, 100)
end

-- 原 Python 使用 hasattr(Cartethyia, 'is_cartethyia') 存在类属性误判；这里按实例小卡状态判定快切
local function ciaccona_need_fast_perform(self, ctx)
  local cart = self.cartethyia or find_teammate(ctx, "cartethyia")
  if cart then
    return cart.is_cartethyia ~= false
  end
  return false
end

local function ciaccona_switch_next_char(self, ctx, opts)
  if ctx.is_con_full(self) then
    self.outrotime = ctx.now()
  end
  local switched = ctx.switch_next_char(self, opts)
  if switched then
    self.recital_on_field = false
  end
  return switched
end

M.ciaccona = {
  reset_state = function(self)
    self.intro_motion_freeze_duration = 0.73
    self.attribute = 0
    self.in_liberation = false
    self.cartethyia = nil
    self.outrotime = -1
    self.recital_on_field = false
  end,
  skip_combat_check = function(self, ctx)
    return elapsed_if_set(ctx, self.last_liberation, false) < 2.0
  end,
  switch_out = function(self, _ctx)
    self.recital_on_field = false
  end,
  get_switch_priority = function(self, ctx, _current_char, _has_intro, _target_low_con)
    if (self.attribute or 0) == 0 then
      ciaccona_decide_teammate(self, ctx)
    end
    if self.attribute == 2 and self.in_liberation and elapsed_if_set(ctx, self.last_liberation, false) < 20.0 then
      return P.NO
    end
    if self.attribute == 3 and self.in_liberation then
      local cart_small = (self.cartethyia == nil) or (self.cartethyia.is_cartethyia ~= false)
      if elapsed_if_set(ctx, self.last_liberation, false) < 8.0 or not cart_small then
        return P.NO
      end
    end
    return P.NORMAL
  end,
  on_combat_end = function(self, ctx, chars)
    if self.recital_on_field then
      self.recital_on_field = false
      ctx.switch_other_char(self, chars)
    end
  end,
  do_perform = function(self, ctx)
    self.in_liberation = false
    local wait_flag = false
    local jump_flag = true
    if (self.attribute or 0) == 0 then
      ciaccona_decide_teammate(self, ctx)
    end
    local fast = ciaccona_need_fast_perform(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 0.8)
      if not fast then
        ctx.continues_normal_attack(self, 0.7)
      end
    end
    if ctx.current_echo() < 0.22 then
      ctx.click_echo(self, { time_out = 0 })
    end
    if not self.has_intro and not fast and not ctx.is_mouse_forte_full(self) then
      click_jump_with_click(ctx, 0.4, 1)
      ctx.wait_until(function() return not ctx.flying(self) end, 1.2, {
        post_action = function() ctx.click(0.1) end,
      })
      ctx.continues_normal_attack(self, 0.2)
    end
    if ctx.click_resonance(self) then
      jump_flag = false
      wait_flag = true
    end
    if ciaccona_judge_forte(self, ctx) >= 3 then
      if jump_flag then
        local t0 = ctx.now()
        while not ctx.is_done() and not ctx.flying(self) do
          ctx.jump()
          ctx.sleep(10)
          if (ctx.now() - t0) > 0.3 then
            break
          end
        end
      end
      ctx.heavy_click_forte(self, function() return ctx.is_mouse_forte_full(self) end)
      wait_flag = true
    end
    if ctx.liberation_available(self) then
      if wait_flag then
        ctx.sleep(400)
      end
      if ctx.click_liberation(self) then
        self.recital_on_field = true
        self.in_liberation = true
        if self.attribute == 2 then
          ctx.continues_click(self, "a", 0.6, 0.05)
        end
      end
    end
    if not self.in_liberation and ctx.current_echo() > 0.25 then
      ctx.click_echo(self)
    end
    ciaccona_switch_next_char(self, ctx)
  end,
}

-- ==================== 卡提希娅 Cartethyia.py ====================

local CARTETHYIA_SPACE_BOX = norm_box(3840, 2160, 2298, 1997, 2361, 2022)

local function cartethyia_set_form(self, is_small)
  self.is_cartethyia = is_small
  self.intro_motion_freeze_duration = is_small and 0.6 or 0.78
end

local CARTETHYIA_TOP_HALF_CROP = { x = 0, y = 0, w = 1, h = 0.5 }

-- 1:1 对齐 Cartethyia.py:189-194：sword3 模板只取上半 50% 匹配，未命中直接复位为大卡
local function cartethyia_is_small(self, ctx)
  local hit = ctx.find_one("forte_cartethyia_sword3", {
    threshold = 0.5,
    template_crop = CARTETHYIA_TOP_HALF_CROP,
  })
  cartethyia_set_form(self, hit ~= nil)
  return self.is_cartethyia == true
end

local function cartethyia_is_lib_big_available(self, ctx)
  if ctx.find_one("lib_cartethyia_big") then
    self._liberation_available = true
    return true
  end
  return false
end

local function cartethyia_try_lib_big(self, ctx)
  if cartethyia_is_lib_big_available(self, ctx) then
    if ctx.click_liberation(self) then
      cartethyia_set_form(self, true)
      ctx.click_resonance(self)
      return true
    end
  end
  return false
end

local function cartethyia_get_sword_buffs(self, ctx)
  self.buffs = {
    sword1 = ctx.find_one("forte_cartethyia_sword1", { threshold = 0.9 }) ~= nil,
    sword2 = ctx.find_one("forte_cartethyia_sword2", { threshold = 0.9 }) ~= nil,
    sword3 = ctx.find_one("forte_cartethyia_sword3", { threshold = 0.9 }) ~= nil,
  }
  return self.buffs
end

local function cartethyia_is_mid_air_attack_available(self, ctx)
  if self.is_cartethyia == false then
    return false
  end
  local st_gray = ctx.gray_stats(CARTETHYIA_SPACE_BOX)
  if st_gray ~= nil then
    return (st_gray.mean or 0) > 190 and (st_gray.std_dev or st_gray.std or 999) < 45
  end
  return false
end

local function cartethyia_try_mid_air_attack(self, ctx, timeout)
  local limit = timeout or 2.0
  local buffs = cartethyia_get_sword_buffs(self, ctx)
  if not (ctx.liberation_available(self) or (buffs.sword1 and buffs.sword2 and buffs.sword3) or self.try_mid_air_attack_once) then
    return
  end
  if cartethyia_is_mid_air_attack_available(self, ctx) then
    local start_t = ctx.now()
    while not ctx.is_done() do
      ctx.jump()
      ctx.sleep(100)
      if ctx.echo_available(self) then
        ctx.click_echo(self, { time_out = 0 })
      end
      ctx.click(0.1)
      if not cartethyia_is_mid_air_attack_available(self, ctx) then
        ctx.sleep(400)
        break
      end
      if (ctx.now() - start_t) > limit then
        break
      end
      ctx.sleep(100)
    end
  elseif self.try_mid_air_attack_once then
    local start_t = ctx.now()
    while not ctx.is_done() and (ctx.now() - start_t) < 0.8 do
      ctx.jump()
      ctx.sleep(100)
      if ctx.echo_available(self) then
        ctx.click_echo(self, { time_out = 0 })
      end
      ctx.click(0.1)
    end
  end
  self.try_mid_air_attack_once = false
end

local function cartethyia_acquire_missing_buffs(self, ctx)
  local buffs = cartethyia_get_sword_buffs(self, ctx)
  if buffs.sword1 and buffs.sword2 and buffs.sword3 then
    return false
  end
  local has_perform_action = not (buffs.sword2 and buffs.sword3)
  if not buffs.sword2 then
    local try_once = ctx.find_one("forte_cartethyia_sword2", {
      threshold = 0.85,
      template_crop = CARTETHYIA_TOP_HALF_CROP,
    }) ~= nil
    local time_out = try_once and (ctx.is_first_engage(self) and 2.5 or 2.0) or 3.5
    local start_t = ctx.now()
    local interrupt_handled = false
    while not ctx.is_done() and (ctx.now() - start_t) < time_out do
      if not try_once and ctx.find_one("forte_cartethyia_sword2", {
        threshold = 0.85,
        template_crop = CARTETHYIA_TOP_HALF_CROP,
      }) then
        break
      end
      if not interrupt_handled and ctx.flying(self) then
        if time_out == 2.0 then
          time_out = 2.5
        end
        interrupt_handled = true
        ctx.wait_until(function() return not ctx.flying(self) end, 3.0)
        start_t = ctx.now()
      end
      ctx.click(0.1)
      ctx.sleep(10)
    end
  end
  local res = false
  if not buffs.sword3 then
    res = ctx.click_resonance(self) and true or false
  end
  if ctx.liberation_available(self) then
    if res then
      ctx.sleep(200)
    end
  elseif has_perform_action then
    return true
  end
  if not buffs.sword1 then
    if not ctx.find_one("forte_cartethyia_sword1", { threshold = 0.9 }) then
      ctx.heavy_attack(self, 1.5, {
        check_fn = function()
          return ctx.find_one("forte_cartethyia_sword1", { threshold = 0.9 }) == nil
        end,
      })
    end
  end
  if not buffs.sword1 and not buffs.sword2 and not buffs.sword3 then
    self.try_mid_air_attack_once = true
  end
  return not ctx.liberation_available(self)
end

local function cartethyia_click_resonance_with_lib_big(self, ctx)
  if ctx.has_cd(self, "resonance") then
    return false
  end
  local clicked = false
  local last_click = 0
  local res_click_time = 0
  local loop_start = ctx.now()
  while not ctx.is_done() do
    if res_click_time ~= 0 and (ctx.now() - res_click_time) > 8.0 then
      break
    end
    if (ctx.now() - loop_start) > 10.0 then
      break
    end
    local now = ctx.now()
    local cur_res = ctx.current_resonance()
    if not ctx.resonance_available(self) then
      break
    end
    local skipped = false
    if (now - last_click) > 0.1 then
      if cur_res > 0 and ctx.resonance_available(self) then
        if cur_res < 0.17 and res_click_time ~= 0 and (now - res_click_time) < 2.5 then
          ctx.click(0)
          ctx.sleep(40)
          skipped = true
        else
          if res_click_time == 0 then
            clicked = true
            res_click_time = now
          end
          ctx.send_resonance_key(self)
        end
      end
      if not skipped then
        last_click = now
      end
    end
    if not skipped then
      if cartethyia_try_lib_big(self, ctx) then
        break
      end
      ctx.sleep(40)
    end
  end
  if clicked then
    local now = ctx.now()
    self.last_res = now
    self.res_time = now
  end
  return clicked
end

local function cartethyia_fleurdelys_n4_duration(self, ctx)
  local duration
  local n4_elapsed = elapsed_if_set(ctx, self.n4_time, true)
  local res_elapsed = elapsed_if_set(ctx, self.res_time, true)
  if not self.transform and self.has_intro then
    duration = 3.9 - (ctx.now() - (self.last_perform or ctx.now()))
  elseif self.transform or ctx.is_first_engage(self) or n4_elapsed < 1.5 then
    duration = 3.25
  elseif res_elapsed < 2.5 then
    duration = 2.0 + math.max(0, 1.6 - res_elapsed)
  else
    duration = 1.9 - (ctx.now() - (self.last_perform or ctx.now()))
  end
  self.n4_time = -1
  self.res_time = -1
  return duration
end

M.cartethyia = {
  reset_state = function(self)
    cartethyia_set_form(self, true)
    self.buffs = { sword1 = false, sword2 = false, sword3 = false }
    self.try_mid_air_attack_once = false
    self.transform = false
    self.res_time = -1
    self.n4_time = -1
  end,
  get_switch_priority = function(self, _ctx, _current_char, _has_intro, _target_low_con)
    if self.is_cartethyia == false then
      return P.MUST
    end
    return P.NORMAL
  end,
  on_combat_end = function(self, ctx, chars)
    if self.is_cartethyia == false then
      local count = (type(chars) == "table" and #chars > 0) and #chars or 3
      local next_idx = ((self.index or 1) % count) + 1
      local key = ctx.keys["switch" .. tostring(next_idx)] or tostring(next_idx)
      local start_t = ctx.now()
      while not ctx.is_done() and (ctx.now() - start_t) < 6.0 do
        local in_team, cur_slot = ctx.is_in_team()
        if in_team and cur_slot ~= self.index then
          break
        end
        ctx.press(key, 200)
      end
    end
  end,
  do_perform = function(self, ctx)
    self.transform = false
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.2)
    else
      ctx.click_echo(self, { time_out = 0 })
    end
    if cartethyia_is_small(self, ctx) then
      ctx.wait_down(self)
      if cartethyia_acquire_missing_buffs(self, ctx) then
        ctx.switch_next_char(self)
        return
      end
      cartethyia_try_mid_air_attack(self, ctx, 2.0)
      if ctx.click_liberation(self) then
        cartethyia_set_form(self, false)
        self.last_res = -1
        self.transform = true
      elseif not cartethyia_is_small(self, ctx) then
        self.transform = true
      end
    end
    if not cartethyia_click_resonance_with_lib_big(self, ctx) then
      local time_out = cartethyia_is_small(self, ctx) and 1.1 or cartethyia_fleurdelys_n4_duration(self, ctx)
      local start_t = ctx.now()
      while not ctx.is_done() and (ctx.now() - start_t) < time_out do
        if cartethyia_try_lib_big(self, ctx) then
          ctx.switch_next_char(self)
          return
        end
        ctx.click(0.1)
        ctx.sleep(40)
      end
      self.n4_time = ctx.now()
    end
    cartethyia_try_lib_big(self, ctx)
    ctx.switch_next_char(self)
  end,
}

-- ==================== 露帕 Lupa.py ====================

local LUPA_FORTE_BOX = norm_box(3840, 2160, 1633, 2004, 2160, 2016)
local LUPA_RED_COLOR = { r = { 235, 255 }, g = { 75, 105 }, b = { 75, 105 } }

local function lupa_still_in_liberation(self, ctx)
  return elapsed_if_set(ctx, self.last_liberation, false) < 12.0
end

local function lupa_judge_forte(self, ctx)
  if not ctx.is_forte_full(self) then
    return 0
  end
  return count_forte_segments(ctx, LUPA_FORTE_BOX, LUPA_RED_COLOR, 2, true, 19, 21, 400)
end

local function lupa_res_wolf(self, ctx, timeout)
  local limit = timeout or 1.0
  local start_t = ctx.now()
  local clicked = false
  while not ctx.is_done() do
    if self.wolf and (ctx.now() - start_t) < 0.2 then
      -- 刚打完重击时短暂等待狼魂强化 E 图标出现
    elseif not ctx.find_one("lupa_wolf_icon2", { threshold = 0.85 }) then
      break
    end
    ctx.send_resonance_key(self)
    clicked = true
    if (ctx.now() - start_t) > limit then
      break
    end
    ctx.sleep(40)
  end
  if clicked then
    self.last_liberation = -1
    self.wolf = false
    ctx.sleep(1200)
  end
  return clicked
end

local function lupa_consume_forte(self, ctx, in_outro)
  if ctx.flying(self) then
    ctx.wait_until(function() return not ctx.is_forte_full(self) end, 2.0, {
      post_action = function() ctx.click(0.1) end,
    })
  else
    ctx.heavy_attack(self, 0.6)
    ctx.wait_until(function() return not ctx.is_forte_full(self) end, 1.4, {
      post_action = function() ctx.click(0.1) end,
    })
  end
  if not ctx.is_forte_full(self) then
    self.wolf = true
  end
  if in_outro then
    ctx.wait_until(function() return ctx.find_one("lupa_wolf_icon2", { threshold = 0.85 }) ~= nil end, 0.5)
    lupa_res_wolf(self, ctx, 1.0)
  end
end

M.lupa = {
  check_f_on_switch = false,
  reset_state = function(self)
    self.wolf = false
    self.check_f_on_switch = false
  end,
  get_switch_priority = function(self, ctx, current_char, has_intro, _target_low_con)
    if lupa_still_in_liberation(self, ctx) then
      return P.MUST
    end
    if has_intro and current_char and (
      current_char.id == "changli"
      or current_char.canonical_template == "chang_changli"
      or current_char.canonical_template == "char_changli2"
    ) then
      return P.MUST
    end
    return P.NORMAL
  end,
  do_perform = function(self, ctx)
    local in_outro = false
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.0)
      local outro = ctx.check_outro(self)
      if outro == "chang_changli" or outro == "char_changli2" then
        in_outro = true
      end
    end
    ctx.click_echo(self, { time_out = 0 })
    if lupa_res_wolf(self, ctx, 1.0) and not in_outro then
      ctx.switch_next_char(self)
      return
    end
    if lupa_judge_forte(self, ctx) == 2 and not ctx.find_one("lupa_wolf_icon2", { threshold = 0.85 }) then
      lupa_consume_forte(self, ctx, in_outro)
      if not in_outro then
        ctx.switch_next_char(self)
        return
      end
    end
    if ctx.current_resonance() > 0.05 and ctx.click_resonance(self) then
      self.last_liberation = -1
      if ctx.liberation_available(self) then
        ctx.wait_down(self)
      else
        ctx.switch_next_char(self)
        return
      end
    end
    ctx.f_break(self)
    if (in_outro or not ctx.need_fast_perform(self)) and ctx.click_liberation(self) then
      ctx.continues_normal_attack(self, 0.3)
      if in_outro then
        ctx.continues_normal_attack(self, 1.0)
      else
        ctx.switch_next_char(self)
        return
      end
    end
    if lupa_still_in_liberation(self, ctx) then
      click_jump_with_click(ctx, 4.0, 0, function() return lupa_judge_forte(self, ctx) == 2 end)
      lupa_consume_forte(self, ctx, in_outro)
      ctx.switch_next_char(self)
      return
    end
    ctx.continues_normal_attack(self, 0.1)
    ctx.switch_next_char(self)
  end,
}

return M
