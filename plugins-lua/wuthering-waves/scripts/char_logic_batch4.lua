-- 鸣潮角色状态机 batch 4（1:1 参考 .local/ww512/*.py）：
-- aemeath / sigrika / luuk / hiyuki / lucilla / lucy / lumi / rebecca / qingxiao / jingran

local char_db = require("char_db")
local P = char_db.SWITCH_PRIORITY
local M = {}

local function is_mouse_key(key_name)
  local upper = tostring(key_name or "LMB"):upper()
  return upper == "LMB" or upper == "RMB" or upper == "MMB"
    or upper == "MOUSE_LEFT" or upper == "MOUSE_RIGHT" or upper == "MOUSE_MIDDLE"
end

local function match_char(char_obj, targets)
  if type(char_obj) ~= "table" or type(targets) ~= "table" then
    return false
  end
  if char_obj.id ~= nil and targets[char_obj.id] then
    return true
  end
  if char_obj.canonical_template ~= nil and targets[char_obj.canonical_template] then
    return true
  end
  return false
end

local function parse_cd_value(text)
  if type(text) ~= "string" then
    return nil
  end
  local cleaned = text:gsub("%s+", ""):gsub(",", "."):gsub("[sS]$", "")
  local num = tonumber(cleaned)
  if num ~= nil and num >= 0 and num < 100 then
    return num
  end
  local m = cleaned:match("(%d+%.%d)")
  if m ~= nil then
    return tonumber(m)
  end
  return nil
end

-- 通过 box_cd_liberation OCR 读取大招剩余 CD（秒）；无 CD 返回 0，识别失败返回 nil。
local function get_lib_cd(ctx, self)
  if not ctx.is_real_mode then
    return 0
  end
  if not ctx.has_cd(self, "liberation") then
    return 0
  end
  local lines = ctx.ocr_box("box_cd_liberation", { color_mask = char_db.CD_WHITE_MASK })
  if type(lines) ~= "table" or #lines == 0 then
    lines = ctx.ocr_box("box_cd_liberation", { color_mask = char_db.CD_DIM_MASK })
  end
  if type(lines) == "table" then
    for _, line in ipairs(lines) do
      if type(line) == "table" then
        local cd = parse_cd_value(line.text)
        if cd ~= nil then
          return cd
        end
      end
    end
  end
  return nil
end

-- 按住普攻键直到 cond_fn 返回 false 或超时。
-- 鼠标键因 ctx.heavy_attack 不接受 cond_fn 回调，按 slice_sec（默认整段）长按避免提前松键断蓄力。
local function hold_basic_while(ctx, self, timeout_sec, cond_fn, slice_sec)
  local basic_key = (ctx.keys and ctx.keys.basic) or "LMB"
  if not is_mouse_key(basic_key) then
    ctx.hold_key(basic_key, timeout_sec, cond_fn)
    return not cond_fn()
  end
  local start_t = ctx.now()
  local step = slice_sec or timeout_sec
  while not ctx.is_done() and cond_fn() and (ctx.now() - start_t) < timeout_sec do
    local rem = timeout_sec - (ctx.now() - start_t)
    if rem <= 0 then
      break
    end
    ctx.heavy_attack(self, math.min(step, rem))
  end
  return not cond_fn()
end

-- 优先用 ctx.heavy_click_forte（自带 is_forte_full 回调），若仅鼠标强化图标亮则兜底长按。
local function hold_mouse_forte(ctx, self)
  if not ctx.heavy_click_forte(self) and ctx.is_mouse_forte_full(self) then
    hold_basic_while(ctx, self, 1.2, function()
      return ctx.is_mouse_forte_full(self)
    end)
  end
end

-- ==================== 爱弥斯 Aemeath.py ====================
local AEMEATH_HEAVY_TIMEOUT = 1.2
local AEMEATH_PERFORM_TIMEOUT = 12.0
local AEMEATH_MAX_TOTAL_TIME = 36.0

local function aemeath_lib2_available(ctx)
  return ctx.find_one("aemeath_lib2", { threshold = 0.7 }) ~= nil
end

local function aemeath_enhance_e_available(ctx)
  return ctx.find_one({ "aemeath_e1", "aemeath_e2" }, { threshold = 0.7 }) ~= nil
end

-- 有副 C 时只在变奏入场输出；两个队友都不是副 C 时允许爱弥斯站场输出。
local function aemeath_waits_for_intro(self, ctx)
  local chars = ctx.chars() or {}
  local count = 0
  local has_sub = false
  for _, c in ipairs(chars) do
    if c and c ~= self then
      count = count + 1
      if c.is_sub_dps then
        has_sub = true
      end
    end
  end
  return count ~= 2 or has_sub
end

local function aemeath_handle_heavy(self, ctx)
  if not ctx.has_long_action() then
    return false
  end
  local ret = hold_basic_while(ctx, self, AEMEATH_HEAVY_TIMEOUT, function()
    return ctx.has_long_action()
  end)
  ctx.sleep(10)
  return ret
end

local function aemeath_lib(self, ctx)
  local is_lib2 = aemeath_lib2_available(ctx)
  local liberated = ctx.click_liberation(self, { wait_if_cd_ready = 0 })
  if liberated and is_lib2 then
    self.lib2_cast_this_turn = true
  end
  return liberated
end

local function aemeath_required_action_pending(self)
  return (self.has_intro and not self.enhance_e_cast_this_turn)
    or (self.must_cast_lib2_this_turn and not self.lib2_cast_this_turn)
end

local function aemeath_continue_after_action(self, ctx, start_t)
  if ctx.has_long_action() then
    return ctx.now()
  end
  if aemeath_required_action_pending(self) then
    return start_t
  end
  return nil
end

local function aemeath_perform_everything(self, ctx)
  local loop_start = ctx.now()
  local start_t = loop_start
  while not ctx.is_done()
    and start_t ~= nil
    and ctx.elapsed_freeze(start_t) < AEMEATH_PERFORM_TIMEOUT
    and (ctx.now() - loop_start) < AEMEATH_MAX_TOTAL_TIME
  do
    ctx.cycle_start(self)
    if aemeath_handle_heavy(self, ctx) then
      start_t = ctx.now()
      if not ctx.f_break(self) then
        ctx.sleep(100)
      end
    else
      local action_performed = false
      if aemeath_lib(self, ctx) then
        if self.lib2_cast_this_turn then
          return
        end
        action_performed = true
      elseif aemeath_enhance_e_available(ctx) then
        local clicked = ctx.click_resonance(self, {
          has_animation = true,
          send_click = true,
          animation_min_duration = 0.5,
          time_out = 1.5,
        })
        if clicked then
          self.enhance_e_cast_this_turn = true
          ctx.click_echo(self, { time_out = 0 })
        end
        aemeath_lib(self, ctx)
        if self.lib2_cast_this_turn then
          return
        end
        action_performed = true
      else
        ctx.click()
      end
      if action_performed then
        start_t = aemeath_continue_after_action(self, ctx, start_t)
        if start_t == nil then
          return
        end
      end
      ctx.cycle_sleep(self)
    end
  end
end

M.aemeath = {
  reset_state = function(self)
    self.enhance_e_cast_this_turn = false
    self.lib2_cast_this_turn = false
    self.must_cast_lib2_this_turn = false
  end,
  do_perform = function(self, ctx)
    self.enhance_e_cast_this_turn = false
    self.lib2_cast_this_turn = false
    self.must_cast_lib2_this_turn = ctx.has_all_buff(self) and (self.has_intro == true)
    if not self.must_cast_lib2_this_turn and aemeath_waits_for_intro(self, ctx) then
      local hw_start = ctx.now()
      local misses = 0
      while not ctx.is_done() and ctx.has_long_action() and (ctx.now() - hw_start) < 6.0 do
        if aemeath_handle_heavy(self, ctx) then
          misses = 0
          ctx.sleep(300)
        else
          misses = misses + 1
          if misses >= 2 then
            break
          end
        end
      end
      ctx.switch_next_char(self)
      return
    elseif self.has_intro then
      ctx.continues_normal_attack(self, 2.1)
    end
    aemeath_perform_everything(self, ctx)
    ctx.switch_next_char(self)
  end,
  on_combat_end = function(self, ctx, chars)
    ctx.switch_other_char(self, chars)
  end,
}

-- ==================== 西格莉卡 Xigelika.py ====================
local SIGRIKA_FORTE_BOX = {
  x = 3032 / 5120,
  y = 2654 / 2880,
  w = (3076 - 3032) / 5120,
  h = (2700 - 2654) / 2880,
}

local function sigrika_is_forte_full(ctx)
  if not ctx.is_real_mode then
    return false
  end
  return ctx.color_percent(SIGRIKA_FORTE_BOX, char_db.FORTE_WHITE_COLOR) > 0.1
end

local function sigrika_heavy_wait_highlight_down(self, ctx)
  local use_mouse = ctx.has_long_action()
  local ret = false
  if use_mouse then
    ret = hold_basic_while(ctx, self, 1.2, function()
      return ctx.has_long_action()
    end)
  else
    if ctx.has_cd(self, "resonance") then
      ctx.click(0.1)
      ctx.sleep(50)
      return false
    end
    ctx.hold_resonance(self, 1.2, function()
      return sigrika_is_forte_full(ctx)
    end)
    ret = not sigrika_is_forte_full(ctx)
  end
  ctx.sleep(10)
  return ret
end

local function sigrika_handle_heavy(self, ctx)
  local handled = false
  local start_t = ctx.now()
  while not ctx.is_done() and sigrika_is_forte_full(ctx) and ctx.elapsed_freeze(start_t) < 3.0 do
    sigrika_heavy_wait_highlight_down(self, ctx)
    handled = true
  end
  return handled
end

local function sigrika_lib(self, ctx)
  if ctx.click_liberation(self, { wait_if_cd_ready = 0 }) then
    ctx.f_break(self)
    return true
  end
  return false
end

M.sigrika = {
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 0.77)
    else
      ctx.wait_down(self, false)
    end
    local loop_start = ctx.now()
    local start_t = loop_start
    local time_out = self.has_sub_dps_intro and 15.0 or 0.5
    while not ctx.is_done()
      and ctx.elapsed_freeze(start_t) < time_out
      and (ctx.now() - loop_start) < 32.0
    do
      ctx.click_echo(self, { time_out = 0 })
      if ctx.flying(self) then
        -- 守岸人 auto_dodge 未在 char_logic.lua 暴露，此处安全跳过
      end
      if sigrika_handle_heavy(self, ctx) then
        break
      elseif not self.has_intro and sigrika_lib(self, ctx) then
        time_out = 15.0
        start_t = ctx.now()
      elseif ctx.click_resonance(self, { send_click = false, time_out = 2.0 }) then
        -- E 已释放
      else
        ctx.click(0.1)
      end
      ctx.sleep(50)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 卢赫西 Luhesi.py ====================
local function luuk_lib_available(self, ctx)
  return ctx.find_one("luhesi_lib", { threshold = 0.7 }) ~= nil
    and not ctx.has_cd(self, "liberation")
end

local function luuk_lib(self, ctx)
  if luuk_lib_available(self, ctx) and ctx.click_liberation(self, { wait_if_cd_ready = 0 }) then
    ctx.f_break(self)
    return true
  end
  return false
end

local function luuk_detect_elbow_strike(self, ctx, detect_ready)
  return detect_ready and not ctx.available("echo", self, true)
end

-- 原代码在 target_box_long2 中匹配 ['has_target', 'no_target']；未收录该 box 时仅看 has_target / has_long_action2 以避免全屏误命中 no_target。
local function luuk_check_res(ctx)
  if not ctx.is_in_team() then
    return false
  end
  if ctx.has_long_action2() then
    return true
  end
  return ctx.find_one("has_target", { box = "target_box_long2", threshold = 0.6 }) ~= nil
end

local function luuk_handle_heavy(self, ctx, res_count)
  local start_t = ctx.now()
  local have_kick = false
  while not ctx.is_done()
    and ctx.find_one("luhesi_kick", { threshold = 0.7 }) ~= nil
    and (ctx.now() - start_t) < 3.0
  do
    have_kick = true
    if res_count < 3 then
      ctx.f_break(self)
    end
    ctx.click(0.1)
  end
  return have_kick
end

M.luuk = {
  reset_state = function(self)
    self.last_intro = -1
  end,
  get_switch_priority = function(self, ctx, _current_char, has_intro, _target_low_con)
    local last = self.last_intro or -1
    if has_intro and (last < 0 or (ctx.now() - last) > 24.0) then
      return P.MUST
    end
    return P.NORMAL
  end,
  do_perform = function(self, ctx)
    ctx.continues_normal_attack(self, 1.1)
    if not self.has_sub_dps_intro then
      ctx.send_resonance_key(self)
      ctx.sleep(100)
      ctx.switch_next_char(self)
      return
    end
    self.last_intro = ctx.now()
    if not ctx.flying(self) then
      ctx.wait_until(function()
        return ctx.flying(self)
      end, 0.2, {
        post_action = function()
          ctx.jump()
        end,
        interval = 0.05,
      })
    end
    local detect_ready = ctx.echo_available(self)
    local start_t = ctx.now()
    local res_count = 0
    local try_jump = false
    while not ctx.is_done() and ctx.elapsed_freeze(start_t) < 12.0 do
      if luuk_detect_elbow_strike(self, ctx, detect_ready) then
        ctx.wait_until(function()
          return not luuk_detect_elbow_strike(self, ctx, detect_ready)
        end, 1.5, {
          post_action = function()
            ctx.continues_right_click(self, 0.05)
          end,
          interval = 0.05,
        })
      elseif luuk_handle_heavy(self, ctx, res_count) and res_count > 2 then
        luuk_lib(self, ctx)
        ctx.switch_next_char(self)
        return
      elseif try_jump and not luuk_check_res(ctx) then
        ctx.wait_until(function()
          return (ctx.find_one("luhesi_kick", { threshold = 0.7 }) ~= nil)
            or luuk_detect_elbow_strike(self, ctx, detect_ready)
        end, 1.0, {
          post_action = function()
            ctx.send_resonance_key(self)
          end,
          interval = 0.05,
        })
        if not luuk_detect_elbow_strike(self, ctx, detect_ready) then
          try_jump = false
          if ctx.find_one("luhesi_kick", { threshold = 0.7 }) ~= nil then
            res_count = res_count + 1
          else
            if res_count == 2 then
              ctx.wait_down(self, false)
            end
            luuk_lib(self, ctx)
            ctx.switch_next_char(self)
            return
          end
        end
      elseif luuk_check_res(ctx) then
        ctx.jump()
        try_jump = true
      else
        ctx.click()
      end
      ctx.sleep(10)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 绯雪 Hiyuki.py ====================
local HIYUKI_FIELD_TIME_OUT = 16.0
local HIYUKI_LINNAI_FIELD_TIME_OUT = 18.0
local HIYUKI_HOLD_LIB_TIME_OUT = 8.0
local HIYUKI_STANDARD_LIB_CD_MAX = 3.5
local HIYUKI_INTRO_NORMAL_ATTACK_TIME = 1.0
local HIYUKI_POST_RES_NORMAL_ATTACK_TIME = 0.3
local HIYUKI_POST_LIB_SETTLE = 0.5
local HIYUKI_LIB2_KENDO_COUNT = 4
local HIYUKI_HOLD_LIB_CD_WAIT = 1.5
local HIYUKI_WAIT_LOCK_TIME_OUT = 2.0

local function hiyuki_lib_heavy_available(ctx)
  return ctx.find_one("hiyuki_lib_forte", { threshold = 0.7 }) ~= nil
end

local function hiyuki_wait_locked(ctx, timeout_sec)
  return ctx.wait_until(function()
    return ctx.has_long_action2()
  end, timeout_sec, {
    post_action = function()
      ctx.click()
    end,
    interval = 0.05,
  })
end

local function hiyuki_hold_liberation(self, ctx)
  if not ctx.is_real_mode then
    return ctx.click_liberation(self, { wait_if_cd_ready = 0 })
  end
  local start_t = ctx.now()
  local ok = ctx.hold_liberation(self, HIYUKI_HOLD_LIB_TIME_OUT, function()
    if not ctx.is_in_team() then
      return false
    end
    if ctx.liberation_available(self) then
      return true
    end
    local cd = get_lib_cd(ctx, self)
    return cd ~= nil and cd <= HIYUKI_HOLD_LIB_CD_WAIT
  end)
  if not ok then
    return false
  end
  ctx.wait_in_team(3.0)
  ctx.add_freeze_duration(start_t, ctx.now() - start_t)
  return true
end

local function hiyuki_perform_standard(self, ctx)
  local timeout = HIYUKI_FIELD_TIME_OUT
  if self.has_intro and ctx.check_outro(self) == "char_linnai" then
    timeout = HIYUKI_LINNAI_FIELD_TIME_OUT
  end
  local last_p = (self.last_perform and self.last_perform > 0) and self.last_perform or ctx.now()
  while not ctx.is_done() and ctx.has_long_action() and ctx.elapsed_freeze(last_p) < timeout do
    ctx.click_echo(self, { time_out = 0 })
    ctx.click_resonance(self, { send_click = false, time_out = 0 })
    if ctx.liberation_available(self) then
      if ctx.click_liberation(self) then
        return
      end
    end
    if ctx.is_mouse_forte_full(self) then
      ctx.click_right(0)
      hold_mouse_forte(ctx, self)
      ctx.wait_until(function()
        return ctx.liberation_available(self)
      end, HIYUKI_FIELD_TIME_OUT, {
        post_action = function()
          ctx.click(0.1)
        end,
        interval = 0.05,
      })
      if ctx.click_liberation(self) then
        return
      end
    else
      ctx.click(0.1)
    end
    ctx.sleep(50)
  end
end

local function hiyuki_perform_lib(self, ctx)
  local start_t = ctx.now()
  local timeout = HIYUKI_FIELD_TIME_OUT
  if self.has_intro and ctx.check_outro(self) == "char_linnai" then
    timeout = HIYUKI_LINNAI_FIELD_TIME_OUT
  end
  local lib_perm = self.lib_permission ~= false
  local lib2_count = self.lib2_count or 0
  while not ctx.is_done() and ctx.has_long_action2() and ctx.elapsed_freeze(start_t) < timeout do
    ctx.f_break(self)
    ctx.click_echo(self, { time_out = 0 })
    local is_timeout = ctx.elapsed_freeze(start_t) >= (timeout - 0.5)
    if lib_perm and ctx.liberation_available(self) and (lib2_count >= HIYUKI_LIB2_KENDO_COUNT or is_timeout) then
      if hiyuki_hold_liberation(self, ctx) then
        self.lib2_count = 0
        return true
      end
    end
    local clicked_res = ctx.click_resonance(self, { send_click = false, time_out = 0 })
    if clicked_res then
      if is_timeout then
        break
      end
      ctx.continues_normal_attack(self, HIYUKI_POST_RES_NORMAL_ATTACK_TIME)
    elseif hiyuki_lib_heavy_available(ctx) then
      if is_timeout then
        break
      end
      if hiyuki_wait_locked(ctx, HIYUKI_WAIT_LOCK_TIME_OUT) then
        hold_basic_while(ctx, self, 2.0, function()
          return hiyuki_lib_heavy_available(ctx)
        end, 1.0)
      end
      if ctx.wait_until(function()
        return ctx.liberation_available(self)
      end, 0.5, {
        post_action = function()
          ctx.click()
        end,
        interval = 0.05,
      }) then
        if hiyuki_wait_locked(ctx, HIYUKI_WAIT_LOCK_TIME_OUT) and hiyuki_hold_liberation(self, ctx) then
          self.lib2_count = 0
          return true
        end
      end
      lib2_count = lib2_count + 1
      self.lib2_count = lib2_count
      ctx.sleep(100)
    elseif ctx.find_one("hiyuki_left", { threshold = 0.5 }) ~= nil then
      ctx.wait_until(function()
        return ctx.find_one("hiyuki_left", { threshold = 0.5 }) == nil
      end, 3.0, {
        post_action = function()
          ctx.click()
        end,
        interval = 0.05,
      })
      if is_timeout then
        break
      end
      ctx.sleep(100)
    elseif ctx.find_one("hiyuki_right", { threshold = 0.5 }) ~= nil then
      ctx.click(1.0, { key = "right" })
      ctx.sleep(100)
    else
      ctx.click()
    end
    ctx.sleep(50)
  end
  if lib_perm and ctx.liberation_available(self) then
    if hiyuki_hold_liberation(self, ctx) then
      self.lib2_count = 0
      return true
    end
  end
  return false
end

M.hiyuki = {
  reset_state = function(self)
    self.lib_permission = true
    self.lib2_count = 0
  end,
  get_switch_priority = function(_self, _ctx, current_char, has_intro, _target_low_con)
    if has_intro and match_char(current_char, { char_linnai = true, lynae = true, char_lucilla = true, lucilla = true }) then
      return P.MUST
    end
    return P.NORMAL
  end,
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, HIYUKI_INTRO_NORMAL_ATTACK_TIME)
    end
    local lib_cd = get_lib_cd(ctx, self)
    if ctx.has_long_action() and lib_cd ~= nil and lib_cd <= HIYUKI_STANDARD_LIB_CD_MAX then
      hiyuki_perform_standard(self, ctx)
    end
    if ctx.has_long_action2() then
      local lib_perm = self.lib_permission ~= false
      local lib_success = hiyuki_perform_lib(self, ctx)
      if lib_success then
        ctx.sleep(math.floor(HIYUKI_POST_LIB_SETTLE * 1000))
        self.lib2_count = 0
        ctx.switch_next_char(self)
        return
      elseif lib_perm and ctx.liberation_available(self) then
        if hiyuki_hold_liberation(self, ctx) then
          ctx.sleep(math.floor(HIYUKI_POST_LIB_SETTLE * 1000))
          self.lib2_count = 0
          ctx.switch_next_char(self)
          return
        end
      end
    end
    -- 切出时重置居合计数（对应 Python switch_out）
    self.lib2_count = 0
    ctx.switch_next_char(self)
  end,
}

-- ==================== 露西拉 Lucilla.py ====================
local LUCILLA_HOLD_TIME = 1.4
local LUCILLA_LIBERATION_ANIMATION_TIME = 3.0
local LUCILLA_LIBERATION_HEAVY_TIME = 15.0
local LUCILLA_HEAVY_PULSE_TIME = 0.6
local LUCILLA_CHARGE_TIME_OUT = 7.2
local LUCILLA_LIBERATION_CD_SKIP = 1.5
local LUCILLA_SWITCH_IN_SETTLE = 0.5

local function lucilla_energy_full(ctx)
  return ctx.box_highlighted("liberation")
end

-- 变身后脉冲式重击：每拍重按防止被打断，con 归零提前收招。
local function lucilla_pulse_heavy_attack(self, ctx, total_time)
  local end_t = ctx.now() + total_time
  local seen_active = false
  while not ctx.is_done() and ctx.now() < end_t do
    local rem = end_t - ctx.now()
    if rem <= 0 then
      break
    end
    ctx.heavy_attack(self, math.min(LUCILLA_HEAVY_PULSE_TIME, rem))
    local con = ctx.get_current_con(self)
    if con > 0.1 then
      seen_active = true
    elseif seen_active and con < 0.05 then
      break
    end
    ctx.sleep(20)
  end
end

-- 变身期间技能栏隐藏会导致 click_liberation 的 in_team 等待误判，改为轮询图标消失。
local function lucilla_perform_liberation(self, ctx)
  local start_t = ctx.now()
  while not ctx.is_done() and ctx.liberation_available(self) and (ctx.now() - start_t) < 1.5 do
    ctx.send_liberation_key(self)
    ctx.sleep(100)
  end
  self.last_liberation = ctx.now()
  ctx.sleep(math.floor(LUCILLA_LIBERATION_ANIMATION_TIME * 1000))
  lucilla_pulse_heavy_attack(self, ctx, LUCILLA_LIBERATION_HEAVY_TIME)
end

local function lucilla_try_liberation(self, ctx)
  if not ctx.liberation_available(self) then
    return false
  end
  if ctx.echo_available(self) then
    ctx.click_echo(self, { time_out = 0 })
  end
  lucilla_perform_liberation(self, ctx)
  ctx.switch_next_char(self)
  return true
end

local function lucilla_charge_once(self, ctx)
  if ctx.resonance_available(self) then
    ctx.hold_resonance(self, LUCILLA_HOLD_TIME)
    self.last_res = ctx.now()
  else
    ctx.heavy_attack(self, LUCILLA_HOLD_TIME)
  end
end

M.lucilla = {
  get_switch_priority = function(_self, _ctx, current_char, has_intro, _target_low_con)
    if has_intro and match_char(current_char, { char_verina = true, verina = true, char_shorekeeper = true, shorekeeper = true }) then
      return P.MUST
    end
    return P.NORMAL
  end,
  do_perform = function(self, ctx)
    local start_t = ctx.now()
    ctx.wait_in_team(0.8)
    ctx.sleep(math.floor(LUCILLA_SWITCH_IN_SETTLE * 1000))
    if lucilla_try_liberation(self, ctx) then
      return
    end
    while not ctx.is_done() and (ctx.now() - start_t) < LUCILLA_CHARGE_TIME_OUT do
      if lucilla_energy_full(ctx) and not ctx.liberation_available(self) then
        break
      end
      if not ctx.liberation_available(self) then
        local cd = get_lib_cd(ctx, self)
        if cd ~= nil and cd > LUCILLA_LIBERATION_CD_SKIP then
          break
        end
      end
      if lucilla_try_liberation(self, ctx) then
        return
      end
      lucilla_charge_once(self, ctx)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 露西 Lucy.py ====================
local LUCY_FORTE_TIMEOUT = 8.5
local LUCY_LIB_CD_WAIT = 1.5
local LUCY_NORMAL_ATTACK_DURATION = 0.1
local LUCY_HEAVY_ATTACK_DURATION = 0.4
local LUCY_CLICK_INTERVAL = 0.1
local LUCY_ENHANCED_HEAVY_INTERVAL = 0.2
local LUCY_LIB_CLICK_COUNT = 11

local function lucy_perform_standard(self, ctx)
  if ctx.is_forte_full(self) then
    return false
  end
  local start_t = ctx.now()
  while not ctx.is_done() and not ctx.is_forte_full(self) do
    if (ctx.now() - start_t) > LUCY_FORTE_TIMEOUT then
      break
    end
    if ctx.resonance_available(self) then
      ctx.click_resonance(self)
    end
    ctx.heavy_attack(self, LUCY_HEAVY_ATTACK_DURATION)
    if ctx.resonance_available(self) then
      ctx.click_resonance(self)
    end
  end
  ctx.continues_normal_attack(self, LUCY_NORMAL_ATTACK_DURATION)
  return true
end

local function lucy_perform_enhanced_heavy(self, ctx)
  if ctx.is_mouse_forte_full(self) then
    ctx.heavy_attack(self, LUCY_HEAVY_ATTACK_DURATION)
    ctx.sleep(math.floor(LUCY_ENHANCED_HEAVY_INTERVAL * 1000))
    ctx.heavy_attack(self, LUCY_HEAVY_ATTACK_DURATION)
  end
end

local function lucy_perform_liberation(self, ctx)
  if ctx.resonance_available(self) then
    ctx.click_resonance(self)
  end
  ctx.f_break(self)
  lucy_perform_enhanced_heavy(self, ctx)

  -- 重击后若蓄力图标仍未亮，边普攻边等最多 6s。
  if not ctx.is_mouse_forte_full(self) then
    local fill_start = ctx.now()
    while not ctx.is_done() and not ctx.is_mouse_forte_full(self) and (ctx.now() - fill_start) < 6.0 do
      ctx.click(0.1)
    end
  end

  if ctx.is_mouse_forte_full(self) then
    ctx.heavy_attack(self, 2.5)
    ctx.sleep(100)
    -- 等黄条变红（大招就绪，最多 2s）
    local wait_start = ctx.now()
    while not ctx.is_done() and (ctx.now() - wait_start) < 2.0 and not ctx.liberation_available(self) do
      ctx.sleep(100)
    end
    if ctx.echo_available(self) then
      ctx.click_echo(self, { time_out = 0 })
    end
  else
    if ctx.echo_available(self) then
      ctx.click_echo(self, { time_out = 0 })
    end
  end

  if ctx.liberation_available(self) then
    ctx.click_liberation(self, { send_click = true, wait_if_cd_ready = LUCY_LIB_CD_WAIT })
    self.last_liberation = ctx.now()
    for _ = 1, LUCY_LIB_CLICK_COUNT do
      if ctx.is_done() then
        break
      end
      ctx.click(LUCY_CLICK_INTERVAL)
    end
  end
  return true
end

M.lucy = {
  get_switch_priority = function(_self, _ctx, current_char, has_intro, _target_low_con)
    if has_intro and match_char(current_char, { char_rebecca = true, rebecca = true }) then
      return P.MUST
    end
    return P.NORMAL
  end,
  do_perform = function(self, ctx)
    ctx.f_break(self)
    if not ctx.is_forte_full(self) then
      lucy_perform_standard(self, ctx)
    end
    lucy_perform_liberation(self, ctx)
    ctx.switch_next_char(self)
  end,
}

-- ==================== 灯灯 Lumi.py ====================
local LUMI_FIELD_TIME_OUT = 5.0

M.lumi = {
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 0.5)
    end
    ctx.wait_down(self, false)

    local start_t = ctx.now()
    ctx.click_echo(self, { time_out = 0 })
    ctx.click_liberation(self, { send_click = true, wait_if_cd_ready = 0 })

    while not ctx.is_done() and ctx.elapsed_freeze(start_t) < LUMI_FIELD_TIME_OUT do
      if ctx.is_con_full(self) and ctx.elapsed_freeze(start_t) > 1.5 then
        break
      end
      local did_step = false
      if ctx.resonance_available(self) then
        if ctx.click_resonance(self, { send_click = true, time_out = 1.0 }) then
          ctx.continues_normal_attack(self, 0.4)
          did_step = true
        end
      end
      if not did_step and ctx.is_mouse_forte_full(self) then
        hold_mouse_forte(ctx, self)
        did_step = true
      end
      if not did_step and ctx.liberation_available(self) then
        ctx.click_liberation(self, { send_click = true, wait_if_cd_ready = 0 })
        did_step = true
      end
      if not did_step then
        ctx.click(0.1)
        ctx.sleep(50)
      end
    end

    ctx.switch_next_char(self)
  end,
}

-- ==================== 瑞贝卡 Rebecca.py ====================
local REBECCA_LIB_HOLD_DURATION = 5.2
local REBECCA_LIB_ENTER_DURATION = 0.8
local REBECCA_LIB_REENTER_WINDOW = 17.0
local REBECCA_NORMAL_ATTACK_DURATION = 0.5
local REBECCA_ATTACK_DURATION = 1.0
local REBECCA_ATTACK_TIMEOUT = 2.2

local function rebecca_in_reenter_window(self, ctx)
  local last = self.last_liberation_at
  if last == nil or last < 0 then
    return false
  end
  return (ctx.now() - last) < REBECCA_LIB_REENTER_WINDOW
end

local function rebecca_perform_hmg_mode(self, ctx)
  local enter_start = ctx.now()
  while not ctx.is_done() and (ctx.now() - enter_start) < REBECCA_LIB_ENTER_DURATION do
    ctx.send_liberation_key(self)
    ctx.sleep(100)
  end
  self.last_liberation = ctx.now()
  local start_t = ctx.now()
  local last_lib = start_t
  while not ctx.is_done() and (ctx.now() - start_t) < REBECCA_LIB_HOLD_DURATION do
    ctx.click(0.08)
    local now = ctx.now()
    if (now - last_lib) > 0.9 then
      ctx.send_liberation_key(self)
      last_lib = now
    end
    ctx.sleep(10)
  end
  -- 大招完成，启动快速让位窗口
  self.last_liberation_at = ctx.now()
end

local function rebecca_build_forte_sequence(self, ctx)
  if self.has_intro then
    ctx.continues_normal_attack(self, 1.3)
  else
    ctx.continues_normal_attack(self, 1.8)
  end

  if self.has_intro then
    ctx.wait_until(function()
      return ctx.resonance_available(self)
    end, 2.0, { interval = 0.08 })
    ctx.click_resonance(self, { post_sleep = 1.5 })
    ctx.click_resonance(self, { post_sleep = 1.5 })
  else
    ctx.wait_until(function()
      return ctx.resonance_available(self)
    end, 2.0, { interval = 0.08 })
    ctx.click_resonance(self, { post_sleep = 1.5 })
    ctx.click_resonance(self, { post_sleep = 1.5 })
    ctx.click_resonance(self, { post_sleep = 1.0 })
  end

  -- 末次 E 后普攻攒能直到蓄力图标出现（最多 4s）
  ctx.send_resonance_key(self)
  local wait_start = ctx.now()
  while not ctx.is_done() and not ctx.is_mouse_forte_full(self) and (ctx.now() - wait_start) < 4.0 do
    ctx.click(0.1)
  end
  if ctx.is_mouse_forte_full(self) then
    ctx.heavy_attack(self, 1.5)
  end
  ctx.click_echo(self)
  rebecca_perform_hmg_mode(self, ctx)
end

M.rebecca = {
  reset_state = function(self)
    self.check_f_on_switch = false
    self.last_liberation_at = -999.0
  end,
  do_perform = function(self, ctx)
    if rebecca_in_reenter_window(self, ctx) then
      ctx.click_resonance(self)
      ctx.continues_normal_attack(self, REBECCA_NORMAL_ATTACK_DURATION)
      local start_t = ctx.now()
      while not ctx.is_done() and not ctx.is_con_full(self) and (ctx.now() - start_t) < REBECCA_ATTACK_TIMEOUT do
        ctx.continues_normal_attack(self, REBECCA_ATTACK_DURATION)
        ctx.sleep(100)
      end
    else
      rebecca_build_forte_sequence(self, ctx)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 青宵 Qingxiao.py ====================
local QINGXIAO_HEAVY_TIMEOUT = 2.0
local QINGXIAO_HEAVY_CONFIRM = 0.25

local function qingxiao_enhanced_resonance_available(ctx)
  return ctx.find_one("qingxiao_e", { threshold = 0.7 }) ~= nil
end

local function qingxiao_cast_enhanced_resonance(self, ctx)
  if not qingxiao_enhanced_resonance_available(ctx) then
    return false
  end
  local clicked = ctx.click_resonance(self, {
    has_animation = true,
    animation_min_duration = 0.5,
    time_out = 1.5,
  })
  return clicked == true
end

local function qingxiao_heavy_available(ctx)
  return ctx.find_one({ "qingxiao_h1", "qingxiao_h2" }, { threshold = 0.7 })
end

local function qingxiao_handle_heavy(self, ctx)
  local heavy = qingxiao_heavy_available(ctx)
  if heavy == nil then
    return nil
  end
  local start_t = ctx.now()
  local exited_confirm = false
  local basic_key = (ctx.keys and ctx.keys.basic) or "LMB"
  if not is_mouse_key(basic_key) then
    local dark_since = nil
    ctx.hold_key(basic_key, QINGXIAO_HEAVY_TIMEOUT, function()
      if ctx.elapsed_freeze(start_t) >= QINGXIAO_HEAVY_TIMEOUT then
        return false
      end
      if qingxiao_heavy_available(ctx) ~= nil then
        dark_since = nil
        return true
      end
      local now = ctx.now()
      if dark_since == nil then
        dark_since = now
      end
      if (now - dark_since) >= QINGXIAO_HEAVY_CONFIRM then
        exited_confirm = true
        return false
      end
      return true
    end)
  else
    -- 鼠标键无法向 ctx.heavy_attack 传入 cond_fn：按 1.0s 分段蓄力并在间隙做 0.25s 熄灭去抖复核。
    while not ctx.is_done() and ctx.elapsed_freeze(start_t) < QINGXIAO_HEAVY_TIMEOUT do
      local rem = QINGXIAO_HEAVY_TIMEOUT - ctx.elapsed_freeze(start_t)
      if rem <= 0 then
        break
      end
      ctx.heavy_attack(self, math.min(1.0, rem))
      if qingxiao_heavy_available(ctx) == nil then
        ctx.sleep(math.floor(QINGXIAO_HEAVY_CONFIRM * 1000))
        if qingxiao_heavy_available(ctx) == nil then
          exited_confirm = true
          break
        end
      end
    end
  end
  ctx.sleep(10)
  if exited_confirm then
    return heavy.name
  end
  return nil
end

M.qingxiao = {
  reset_state = function(self)
    self.must_cast_lib_this_turn = false
  end,
  do_perform = function(self, ctx)
    self.must_cast_lib_this_turn = ctx.has_all_buff(self) and (self.has_intro == true)
    if not self.must_cast_lib_this_turn then
      qingxiao_cast_enhanced_resonance(self, ctx)
      ctx.switch_next_char(self)
      return
    end

    local start_t = ctx.now()
    local broke_on_h2 = false
    while not ctx.is_done() and ctx.elapsed_freeze(start_t) < 18.0 do
      ctx.cycle_start(self)
      local heavy_name = qingxiao_handle_heavy(self, ctx)
      if heavy_name ~= nil then
        ctx.f_break(self)
        if heavy_name == "qingxiao_h2" then
          -- 第二次强化重击确认释放后，等 R 图标亮（最多 1.5s）再开大
          if not ctx.liberation_available(self) then
            ctx.wait_until(function()
              return ctx.liberation_available(self)
            end, 1.5, { interval = 0.08 })
          end
          ctx.click_liberation(self)
          broke_on_h2 = true
          break
        end
      elseif qingxiao_cast_enhanced_resonance(self, ctx) then
        -- 强化 E 已施放
      else
        ctx.click()
      end
      ctx.cycle_sleep(self)
    end
    if not broke_on_h2 then
      qingxiao_handle_heavy(self, ctx)
    end
    if broke_on_h2 then
      ctx.wait_in_team(1.0)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 景然 JingRan.py ====================
local JINGRAN_BUILD_TIMEOUT = 8.0
local JINGRAN_YINGHUO_DURATION = 15.0

M.jingran = {
  do_perform = function(self, ctx)
    ctx.wait_intro(self)
    ctx.click_echo(self, { time_out = 0 })

    local start_t = ctx.now()
    local liberation_start = nil
    while not ctx.is_done() and ctx.elapsed_freeze(start_t) < (JINGRAN_BUILD_TIMEOUT + JINGRAN_YINGHUO_DURATION) do
      if liberation_start == nil then
        if ctx.elapsed_freeze(start_t) >= JINGRAN_BUILD_TIMEOUT then
          break
        end
      elseif ctx.elapsed_freeze(liberation_start) >= JINGRAN_YINGHUO_DURATION then
        break
      end

      ctx.cycle_start(self)
      -- 先倾泻 300 气（重击切形态），再放 R 补 200 气；E 后接普攻派生空中追击回 100 气。
      if ctx.is_forte_full(self) then
        ctx.heavy_click_forte(self)
      elseif liberation_start == nil and ctx.click_liberation(self, { wait_if_cd_ready = 0 }) then
        liberation_start = ctx.now()
      elseif ctx.click_resonance(self, { send_click = false, time_out = 1.0 }) then
        ctx.continues_normal_attack(self, 0.8)
      else
        ctx.click(0.1)
      end
      ctx.cycle_sleep(self)
    end

    ctx.switch_next_char(self)
  end,
}

return M
