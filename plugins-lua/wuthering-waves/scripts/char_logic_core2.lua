-- 鸣潮其余 8 名核心角色 1:1 OK-WW Lua 5.4 状态机（参考 .local/ww512/*.py）：
-- verina, shorekeeper, encore, cantarella, sanhua, yinlin, baizhi, mortefi。
-- 约定：char_logic.lua 会先调用 base_reset(self)，再调用本模块可选的 reset_state(self)。

local char_db = require("char_db")
local P = char_db.SWITCH_PRIORITY
local M = {}

-- ==================== 共享工具 ====================

local BASE_LIB_WAIT_CD = 0.1

local function norm_box(ref_w, ref_h, x1, y1, x2, y2)
  return {
    x = x1 / ref_w,
    y = y1 / ref_h,
    w = (x2 - x1) / ref_w,
    h = (y2 - y1) / ref_h,
  }
end

local function elapsed_if_set(ctx, t, intro_freeze)
  if type(t) ~= "number" or t <= 0 then
    return 10000
  end
  return ctx.elapsed_freeze(t, intro_freeze)
end

local function char_matches(char_obj, id_set)
  if type(char_obj) ~= "table" or type(id_set) ~= "table" then
    return false
  end
  if char_obj.id ~= nil and id_set[char_obj.id] then
    return true
  end
  if char_obj.canonical_template ~= nil and id_set[char_obj.canonical_template] then
    return true
  end
  return false
end

-- 消耗重击型回路：1:1 对应 BaseChar.heavy_click_forte(self.is_mouse_forte_full)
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

-- ==================== 维里奈 Verina.py ====================

local VERINA_NORMAL_ATTACK_TIME = 0.6
local VERINA_JUMP_ATTACK_TIME = 0.5
local VERINA_HEAVY_ATTACK_TIME = 0.7
local VERINA_RECOVER_TIME_MS = 800
local VERINA_FIELD_TIME = 6.5
local VERINA_HEAVY_ATTACK_INTERVAL = 8.0

local VERINA_HIYUKI_SET = {
  hiyuki = true,
  char_hiyuki = true,
  char_hiyuki2 = true,
}

M.verina = {
  reset_state = function(self)
    self.last_heavy = -1
  end,

  get_switch_priority = function(_self, _ctx, current_char, has_intro, _target_low_con)
    if has_intro and char_matches(current_char, VERINA_HIYUKI_SET) then
      return P.MUST
    end
    return P.NORMAL
  end,

  do_perform = function(self, ctx)
    local start_t = ctx.now()

    local function should_stop()
      return ctx.is_done() or ctx.is_con_full(self) or ctx.elapsed_freeze(start_t) >= VERINA_FIELD_TIME
    end

    local function can_heavy_attack()
      return elapsed_if_set(ctx, self.last_heavy) >= VERINA_HEAVY_ATTACK_INTERVAL
    end

    -- 3A -> 大招 -> E -> 声骸 -> (重击) -> 跳跃 -> 2A；协奏满/超时则提前结束去切人
    ctx.continues_normal_attack(self, VERINA_NORMAL_ATTACK_TIME)

    local skills = {
      function()
        if ctx.liberation_available(self) then
          ctx.click_liberation(self, { wait_if_cd_ready = BASE_LIB_WAIT_CD })
        end
      end,
      function()
        if ctx.resonance_available(self) then
          ctx.click_resonance(self, { send_click = true, time_out = 0 })
        end
      end,
      function()
        if ctx.echo_available(self) then
          ctx.click_echo(self, { time_out = 0 })
        end
      end,
    }

    for i = 1, #skills do
      if should_stop() then
        ctx.switch_next_char(self)
        return
      end
      skills[i]()
    end

    if not should_stop() then
      ctx.wait_in_team(2.0)
      ctx.sleep(VERINA_RECOVER_TIME_MS)
      if ctx.is_mouse_forte_full(self) and can_heavy_attack() then
        ctx.heavy_attack(self, VERINA_HEAVY_ATTACK_TIME)
        self.last_heavy = ctx.now()
      end
      ctx.jump(0.01)
      ctx.continues_normal_attack(self, VERINA_JUMP_ATTACK_TIME)
    end

    ctx.switch_next_char(self)
  end,
}

-- ==================== 守岸人 ShoreKeeper.py ====================

local SK_AUGUSTA_SET = {
  augusta = true,
  char_augusta = true,
  Augusta = true,
}

local function shorekeeper_decide_teammate(self, ctx)
  if (self.attribute or 0) > 0 then
    return
  end
  if ctx.has_char("augusta") then
    self.attribute = 2
  else
    self.attribute = 1
  end
end

M.shorekeeper = {
  check_f_on_switch = true,

  reset_state = function(self)
    self.outrotime = -1
    self.dodge_count = 0
    self.attribute = 0
    self.check_f_on_switch = true
  end,

  skip_combat_check = function(self, ctx)
    return self.has_intro or ctx.flying(self)
  end,

  get_switch_priority = function(self, ctx, current_char, has_intro, _target_low_con)
    shorekeeper_decide_teammate(self, ctx)
    if (self.attribute or 0) == 2 and has_intro and char_matches(current_char, SK_AUGUSTA_SET) then
      return P.MUST
    end
    return P.NORMAL
  end,

  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.set_skip_combat_check(true)
      local ok, err = pcall(function()
        ctx.sleep(100)
        if not ctx.is_in_team() then
          ctx.wait_in_team(4.0)
        else
          ctx.continues_normal_attack(self, 1.2)
        end
      end)
      ctx.set_skip_combat_check(false)
      if not ok then error(err) end
    end

    ctx.click_echo(self, { time_out = 0 })
    ctx.click_liberation(self, { wait_if_cd_ready = BASE_LIB_WAIT_CD })
    -- 修复 OK-WW Bug #9：click_resonance 返回 bool（非恒真元组），未施放时才执行重击回路
    if not ctx.click_resonance(self, { send_click = true }) then
      heavy_click_mouse_forte(self, ctx)
    end

    -- 满协奏切人时置位 outrotime / dodge_count，供 ctx.shorekeeper_auto_dodge 读取
    if ctx.is_con_full(self) then
      self.outrotime = ctx.now()
      self.dodge_count = 5
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 安可 Encore.py ====================

local function encore_still_in_liberation(self, ctx)
  return elapsed_if_set(ctx, self.liberation_time) < 9.5
end

local function encore_can_resonance_step2(self, ctx, delay)
  return elapsed_if_set(ctx, self.last_resonance, true) < (delay or 2.0)
end

local function encore_n4(self, ctx)
  local clicked_e = ctx.click_resonance(self, { send_click = true })
  local duration = clicked_e and 2.7 or 2.4
  if elapsed_if_set(ctx, self.liberation_time) < 6.0 then
    ctx.continues_normal_attack(self, duration)
  elseif ctx.is_mouse_forte_full(self) then
    ctx.heavy_attack(self, 0.6)
    self.last_heavy = ctx.now()
  else
    ctx.click_resonance(self, { send_click = true })
  end
end

M.encore = {
  reset_state = function(self)
    self.last_heavy = 0
    self.liberation_time = 0
    self.last_resonance = 0
  end,

  get_switch_priority = function(self, ctx, _current_char, _has_intro, _target_low_con)
    if elapsed_if_set(ctx, self.last_heavy, true) < 4.6 then
      return P.NO
    end
    if encore_still_in_liberation(self, ctx) or encore_can_resonance_step2(self, ctx, 2.0) then
      return P.MUST
    end
    return P.NORMAL
  end,

  do_perform = function(self, ctx)
    if self.has_intro then
      local elapsed = elapsed_if_set(ctx, self.liberation_time)
      if elapsed > 6.0 and elapsed < 10.0 and ctx.is_mouse_forte_full(self) then
        ctx.heavy_attack(self, 1.2)
        ctx.sleep(100)
        self.last_heavy = ctx.now()
        self.last_resonance = 0
        ctx.switch_next_char(self)
        return
      else
        ctx.wait_down(self, true)
      end
    end

    if encore_still_in_liberation(self, ctx) then
      encore_n4(self, ctx)
      self.last_resonance = 0
      ctx.switch_next_char(self)
      return
    end

    -- 修复 OK-WW Bug #12：切出时不覆盖刚置位的 last_resonance，保留 can_resonance_step2(2s/4s) 判定
    if ctx.click_resonance(self, { send_click = true }) then
      if not encore_can_resonance_step2(self, ctx, 4.0) then
        self.last_resonance = ctx.now()
        ctx.switch_next_char(self)
        return
      end
    end

    if not ctx.need_fast_perform(self)
      and not ctx.is_open_world_auto_combat()
      and ctx.click_liberation(self, { wait_if_cd_ready = 0.4 }) then
      self.liberation_time = ctx.now()
      encore_n4(self, ctx)
      self.last_resonance = 0
      ctx.switch_next_char(self)
      return
    end

    if ctx.echo_available(self) then
      ctx.click_echo(self)
      self.last_resonance = 0
      ctx.switch_next_char(self)
      return
    end

    self.last_resonance = 0
    ctx.switch_next_char(self)
  end,
}

-- ==================== 坎特蕾拉 Cantarella.py ====================

local CANTARELLA_FORTE_BOX = norm_box(5120, 2880, 3034, 2640, 3090, 2700)

local CANTARELLA_BUFF_SET = {
  roccia = true,
  char_roccia = true,
  sanhua = true,
  char_sanhua = true,
  char_sanhua2 = true,
}

local function cantarella_is_forte_full(_self, ctx)
  if not ctx.is_real_mode then
    return false
  end
  local white_percent = ctx.color_percent(CANTARELLA_FORTE_BOX, char_db.FORTE_WHITE_COLOR)
  return white_percent > 0.06
end

local function cantarella_resonance_available(self, ctx)
  if not ctx.is_mouse_forte_full(self) and cantarella_is_forte_full(self, ctx) then
    return not ctx.has_cd(self, "resonance")
  end
  return ctx.resonance_available(self)
end

M.cantarella = {
  check_f_on_switch = true,

  reset_state = function(self)
    self.last_heavy = -1
    self.check_f_on_switch = true
  end,

  get_switch_priority = function(_self, _ctx, current_char, has_intro, _target_low_con)
    if has_intro and char_matches(current_char, CANTARELLA_BUFF_SET) then
      return P.MUST
    end
    return P.NORMAL
  end,

  on_combat_end = function(self, ctx, chars)
    local count = (type(chars) == "table" and #chars > 0) and #chars or 3
    local cur_idx = tonumber(self.index) or 1
    local next_idx = (cur_idx % count) + 1
    local key = (ctx.keys and ctx.keys["switch" .. tostring(next_idx)]) or tostring(next_idx)
    ctx.press(key, 50)
  end,

  do_perform = function(self, ctx)
    local perform_under_outro = false
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.2)
      local outro = ctx.check_outro(self)
      if self.has_sub_dps_intro and CANTARELLA_BUFF_SET[outro] then
        perform_under_outro = true
      end
    end

    ctx.click_liberation(self, { wait_if_cd_ready = BASE_LIB_WAIT_CD })

    if ctx.is_mouse_forte_full(self) or not cantarella_is_forte_full(self, ctx) then
      ctx.click_resonance(self, { send_click = true })
      if perform_under_outro and ctx.flying(self) then
        ctx.wait_down(self, true)
      end
      if not ctx.flying(self) and ctx.is_mouse_forte_full(self) then
        if heavy_click_mouse_forte(self, ctx) then
          self.last_heavy = ctx.now()
        end
      elseif ctx.click_echo(self) then
        ctx.switch_next_char(self)
        return
      else
        ctx.continues_normal_attack(self, 0.1)
        ctx.switch_next_char(self)
        return
      end
    end

    -- 蜃境阶段：1:1 对齐 Cantarella.py:35-57，持续按住左键并按 1s 间隔松手复核（pcall 兜底抬起，配合引擎 HeldSet）
    local forte_delay = ctx.now()
    local count = -0.1
    local res_switched = false
    local ok_m, err_m = pcall(function()
      while not ctx.is_done()
        and elapsed_if_set(ctx, self.last_heavy) < 8.0
        and not ctx.is_mouse_forte_full(self) do
        local now = ctx.now()
        -- 修复 OK-WW Bug #9：click_resonance 返回 bool（非恒真元组）
        if cantarella_resonance_available(self, ctx)
          and ctx.click_resonance(self, { send_click = false }) then
          if not perform_under_outro then
            res_switched = true
            break
          end
        end
        if not perform_under_outro
          and ctx.need_fast_perform(self)
          and elapsed_if_set(ctx, self.last_perform) > 1.1 then
          break
        end
        if (now - forte_delay) > count then
          ctx.mouse_up("left")
          ctx.sleep(200)
          if ctx.is_done() then
            break
          end
          ctx.mouse_down("left")
          count = count + 1
        end
        if cantarella_is_forte_full(self, ctx) then
          forte_delay = ctx.now()
        elseif (ctx.now() - forte_delay) > 0.5 then
          break
        end
        ctx.sleep(50)
      end
    end)
    ctx.mouse_up("left")
    if not ok_m then error(err_m) end
    if res_switched then
      ctx.switch_next_char(self)
      return
    end

    ctx.click_echo(self)
    ctx.switch_next_char(self)
  end,
}

-- ==================== 散华 Sanhua.py ====================

M.sanhua = {
  do_perform = function(self, ctx)
    local liber_clicked = false
    local sleep_time = 0.85
    ctx.sleep(20)
    local start_t = ctx.now()
    -- 1:1 对齐 Sanhua.py:12-28：在 wait_down/大招/E 期间持续预蓄力左键（pcall 兜底抬起）
    local ok_s, err_s = pcall(function()
      ctx.mouse_down("left")
      ctx.wait_down(self, false)
      if ctx.click_liberation(self, { send_click = false, wait_if_cd_ready = BASE_LIB_WAIT_CD }) then
        liber_clicked = true
        sleep_time = sleep_time + 0.1
        ctx.sleep(150)
      elseif ctx.resonance_available(self) then
        ctx.mouse_up("left")
        ctx.click_resonance(self, { send_click = false })
        start_t = ctx.now()
        ctx.mouse_down("left")
        ctx.sleep(100)
      end
      local rem = sleep_time - ctx.elapsed_freeze(start_t)
      if rem > 0 then
        ctx.sleep(math.floor(rem * 1000))
      end
    end)
    ctx.mouse_up("left")
    if not ok_s then error(err_s) end

    ctx.sleep(800)
    if liber_clicked then
      ctx.click_resonance(self, { send_click = false })
      ctx.sleep(300)
    end
    if ctx.is_con_full(self) then
      ctx.click_echo(self)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 吟霖 Yinlin.py ====================

M.yinlin = {
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.sleep(400)
    end
    local liberation = ctx.click_liberation(self, { wait_if_cd_ready = BASE_LIB_WAIT_CD })
    if ctx.is_mouse_forte_full(self) then
      if not self.has_intro and not liberation then
        ctx.normal_attack(self)
      end
      ctx.heavy_attack(self, 0.6)
      ctx.sleep(400)
    elseif ctx.click_resonance(self, { send_click = false }) then
      ctx.sleep(100)
    elseif ctx.echo_available(self) then
      ctx.click_echo(self)
    else
      ctx.heavy_attack(self, 0.6)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 白芷 Baizhi.py ====================

M.baizhi = {
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.2, { click_resonance_if_ready_and_return = true })
    end
    ctx.click_liberation(self, { con_less_than = 1, wait_if_cd_ready = BASE_LIB_WAIT_CD })
    ctx.click_resonance(self, { send_click = true })
    ctx.click_echo(self)
    ctx.switch_next_char(self)
  end,
}

-- ==================== 莫特斐 Mortefi.py ====================

M.mortefi = {
  do_perform = function(self, ctx)
    ctx.wait_down(self, true)
    local liberated = ctx.click_liberation(self, { wait_if_cd_ready = BASE_LIB_WAIT_CD })
    ctx.click_resonance(self, { send_click = true })
    ctx.click_echo(self)
    if not liberated then
      ctx.click_liberation(self, { wait_if_cd_ready = 1.0 })
    end
    ctx.switch_next_char(self)
  end,
}

return M
