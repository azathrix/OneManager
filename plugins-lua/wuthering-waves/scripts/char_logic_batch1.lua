-- 鸣潮角色状态机移植批次 1（1:1 参考 .local/ww512/*.py）：
-- aalto, yangyang, yangyang_sp, suisui, taoqi, rover, jianxin, yuanwu, chixia, danjin, calcharo。
-- 约定：char_logic.lua 会先调用 base_reset(self)，再调用本模块可选的 reset_state(self)。

local char_db = require("char_db")
local P = char_db.SWITCH_PRIORITY
local E = char_db.ELEMENTS
local T = char_db.CHAR_TYPE

local M = {}

-- 通用 BaseChar.click_liberation 的默认 wait_if_cd_ready（combat.lua 默认为 0）
local BASE_LIB_WAIT_CD = 0.1

-- 消耗重击型回路：优先走 mouse_forte 检测与 heavy_click_forte；若模板命中但通用 forte_full 未命中则补短重击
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

-- 通用 BaseChar.do_perform（供 Chixia / Calcharo 复用）
local function base_do_perform(self, ctx)
  ctx.wait_intro(self, 1.2, true)
  ctx.click_echo(self, { time_out = 0 })
  ctx.click_liberation(self, { wait_if_cd_ready = BASE_LIB_WAIT_CD })
  local clicked_e = ctx.click_resonance(self, { send_click = true })
  if not clicked_e then
    heavy_click_mouse_forte(self, ctx)
  end
  ctx.switch_next_char(self)
end

-- ==================== 秋水 Aalto.py ====================
local AALTO_FIELD_TIME_OUT = 4.5

M.aalto = {
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 0.4)
    end
    ctx.wait_down(self, true)

    local start_t = ctx.now()
    local skill_used = ctx.click_resonance(self, { send_click = true, time_out = 1 })
    ctx.click_echo(self, { time_out = 0 })
    local liberated = ctx.click_liberation(self, { send_click = true, wait_if_cd_ready = 0 })

    local last_click = -1
    while not ctx.is_done()
      and ctx.elapsed_freeze(start_t) < AALTO_FIELD_TIME_OUT
      and (ctx.now() - start_t) < 25.0 do
      if ctx.is_con_full(self) then
        break
      end
      if not skill_used and ctx.resonance_available(self) then
        skill_used = ctx.click_resonance(self, { send_click = true, time_out = 1 })
      elseif not liberated and ctx.liberation_available(self) then
        liberated = ctx.click_liberation(self, { send_click = true, wait_if_cd_ready = 0 })
      else
        local now = ctx.now()
        if last_click < 0 or (now - last_click) >= 0.1 then
          ctx.click(0)
          last_click = now
        end
        ctx.sleep(50)
      end
    end

    ctx.switch_next_char(self)
  end,
}

-- ==================== 秧秧 Yangyang.py ====================
M.yangyang = {
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 0.6)
    end
    ctx.wait_down(self, true)

    ctx.click_resonance(self, { send_click = true, time_out = 1 })
    if ctx.is_mouse_forte_full(self) then
      heavy_click_mouse_forte(self, ctx)
    end
    ctx.click_echo(self, { time_out = 0 })
    if ctx.click_liberation(self, { send_click = true, wait_if_cd_ready = 0 }) then
      ctx.continues_normal_attack(self, 0.5)
    else
      ctx.continues_normal_attack(self, 0.8, { click_resonance_if_ready_and_return = true })
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 秧秧·玄翎 YangYangSp.py ====================
local YANGYANG_SP_INTRO_DURATION = 8.0
local YANGYANG_SP_PERFORM_DURATION = 3.2
local YANGYANG_SP_RELEASE_DELAY_MS = 100

M.yangyang_sp = {
  do_perform = function(self, ctx)
    local base_dur = self.has_intro and YANGYANG_SP_INTRO_DURATION or YANGYANG_SP_PERFORM_DURATION
    local duration = base_dur
    local max_duration = base_dur + 4.0
    local start_t = ctx.now()
    local res_ready_at = 0
    local echo_used = false
    local lib_extensions = 0

    -- 用分段 ctx.heavy_attack 替代裸 mouse_down/mouse_up，避免取消或异常时卡键
    while not ctx.is_done()
      and ctx.elapsed_freeze(start_t) < duration
      and (ctx.now() - start_t) < (max_duration + 12.0) do
      if ctx.liberation_available(self) then
        if ctx.click_liberation(self, { send_click = false, wait_if_cd_ready = 0 }) then
          -- 限制延长次数，避免演练模式或误识别时无限拉长站场时间
          if lib_extensions < 2 then
            duration = math.min(max_duration, duration + 2.0)
            lib_extensions = lib_extensions + 1
          end
          res_ready_at = 0
        end
      elseif ctx.resonance_available(self) then
        local now = ctx.now()
        if res_ready_at == 0 then
          res_ready_at = now
        end
        if (now - res_ready_at) > 0.2 then
          ctx.click_resonance(self, { send_click = false, time_out = 1 })
          res_ready_at = 0
        end
      elseif not echo_used then
        res_ready_at = 0
        echo_used = ctx.click_echo(self, { time_out = 0 })
      else
        res_ready_at = 0
      end

      local remain = duration - ctx.elapsed_freeze(start_t)
      if remain <= 0 then
        break
      end
      local hold_sec = math.min(remain, res_ready_at > 0 and 0.22 or 0.35)
      if hold_sec >= 0.08 then
        ctx.heavy_attack(self, hold_sec)
      else
        ctx.sleep(50)
      end
    end

    -- 松开长按后短暂停顿收招，避免后续角色误读共享长动作条
    ctx.sleep(YANGYANG_SP_RELEASE_DELAY_MS)
    ctx.switch_next_char(self)
  end,
}

-- ==================== 穗穗 Suisui.py ====================
local SUISUI_ATTACK_INTERVAL = 0.1
local SUISUI_FORTE_TIMEOUT = 26.0
local SUISUI_CONCERTO_TIMEOUT = 12.0
local SUISUI_FORTE3_SWITCH_LOCKOUT = 16.0

local function suisui_forte3_available(ctx)
  return ctx.find_one("suisui_forte3", { threshold = 0.75 }) ~= nil
end

local function suisui_forte2_available(ctx)
  return ctx.find_one("suisui_forte2", { threshold = 0.75 }) ~= nil
end

local function suisui_try_e(self, ctx)
  if ctx.find_one("suisui_e1") ~= nil then
    local start_t = ctx.now()
    while not ctx.is_done()
      and ctx.find_one("suisui_e1") ~= nil
      and ctx.elapsed_freeze(start_t) < 2.0
      and (ctx.now() - start_t) < 6.0 do
      ctx.send_resonance_key(self)
      ctx.sleep(50)
    end
    return true
  end
  return false
end

local function suisui_perform_forte3_rotation(self, ctx)
  local start_t = ctx.now()
  if self.should_heavy then
    if self.has_intro then
      ctx.heavy_attack(self, 1.5)
    end
    ctx.click_resonance(self, { send_click = true })
    self.should_heavy = false
  end

  local matched_forte = false
  local forte_ready = false
  while not ctx.is_done()
    and ctx.elapsed_freeze(start_t) < SUISUI_FORTE_TIMEOUT
    and (ctx.now() - start_t) < 45.0 do
    if suisui_forte3_available(ctx) then
      matched_forte = true
      forte_ready = true
      break
    elseif suisui_forte2_available(ctx) then
      matched_forte = true
      for _ = 1, 7 do
        if ctx.is_done() or suisui_forte3_available(ctx) then
          break
        end
        ctx.click(0.1)
      end
      forte_ready = true
      break
    end
    ctx.cycle_start(self)
    if not self.has_intro and suisui_try_e(self, ctx) then
      -- do_perform 统一负责切人，避免二次切人
      return
    end
    -- 缺失 suisui_forte2/3 模板时，协奏已满则回退进入大招收尾阶段，避免空打满 26s
    if not matched_forte and ctx.is_con_full(self) then
      forte_ready = true
      break
    end
    ctx.click(0)
    ctx.cycle_sleep(self, SUISUI_ATTACK_INTERVAL)
  end

  if not forte_ready then
    return
  end

  local liberation_clicked = false
  local s2_start = ctx.now()
  while not ctx.is_done()
    and ctx.elapsed_freeze(s2_start) < SUISUI_CONCERTO_TIMEOUT
    and (ctx.now() - s2_start) < 25.0 do
    local skip_tick = false
    if not liberation_clicked then
      liberation_clicked = ctx.click_liberation(self, { wait_if_cd_ready = 0 })
      if liberation_clicked then
        ctx.sleep(50)
        skip_tick = true
      end
    end
    if not skip_tick then
      if ctx.is_con_full(self) then
        if suisui_forte3_available(ctx) then
          return
        end
        if not matched_forte and (liberation_clicked or ctx.elapsed_freeze(s2_start) >= 1.5) then
          return
        end
      end
      ctx.click(0.1)
    end
  end
end

M.suisui = {
  reset_state = function(self)
    self.last_forte3_switch = -1
    self.should_heavy = false
  end,
  get_switch_priority = function(self, ctx, current_char, has_intro, _target_low_con)
    -- 框架无 switch_out 钩子，回退读取满协奏切出时间戳
    local last_f3 = self.last_forte3_switch or -1
    if last_f3 < 0 then
      last_f3 = self.last_full_con_switch_time or -1
    end
    local since_last = ctx.elapsed_freeze(last_f3)
    if since_last > 40.0 then
      return P.MUST
    elseif since_last < SUISUI_FORTE3_SWITCH_LOCKOUT then
      return P.NO
    end
    local chars = ctx.chars()
    local has_main_dps = false
    if type(chars) == "table" then
      for _, char in ipairs(chars) do
        if char and char ~= self and char.is_main_dps then
          has_main_dps = true
          break
        end
      end
    end
    if has_main_dps and current_char and current_char.is_main_dps and has_intro then
      return P.MUST
    end
    return P.NORMAL
  end,
  do_perform = function(self, ctx)
    if not self.should_heavy then
      self.should_heavy = self.has_intro == true
    end
    suisui_perform_forte3_rotation(self, ctx)
    ctx.switch_next_char(self)
    local full_t = self.last_full_con_switch_time or -1
    if full_t >= 0 and full_t > (self.last_forte3_switch or -1) then
      self.last_forte3_switch = full_t
    end
  end,
}

-- ==================== 桃祈 Taoqi.py ====================
M.taoqi = {
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.wait_down(self, true)
      ctx.continues_normal_attack(self, 2.5)
    else
      ctx.click_liberation(self, { wait_if_cd_ready = BASE_LIB_WAIT_CD })
      ctx.click_resonance(self, { send_click = true })
      -- BaseChar.click_echo 实际忽略 sleep_time 参数，这里保持一致不额外休眠
      ctx.click_echo(self)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 漂泊者 Rover.py ====================
local ROVER_FORM_NAMES = {
  [E.SPECTRO] = "漂泊者·衍射",
  [E.ELECTRIC] = "漂泊者·导电",
  [E.WIND] = "漂泊者·气动",
  [E.HAVOC] = "漂泊者·湮灭",
}

local function rover_sync_identity(self)
  local ring = self.ring_index or -1
  local form = ring > 0 and ring or (self._last_known_form or -1)
  -- 首次识别前或导电形态按副 C 调度，其余已知形态按主 C 调度
  local target_type = (form <= 0 or form == E.ELECTRIC) and T.SUB_DPS or T.MAIN_DPS
  self.char_type = target_type
  self.is_main_dps = target_type == T.MAIN_DPS
  self.is_sub_dps = target_type == T.SUB_DPS
  self.is_healer = false
  self.name = ROVER_FORM_NAMES[ring] or "漂泊者"
end

local function rover_init(self, ctx)
  if (self.ring_index or -1) <= 0 then
    -- combat.lua 在 get_current_con 内通过协奏环颜色自动识别并写入 self.ring_index
    ctx.get_current_con(self)
  end
  rover_sync_identity(self)
  if self.ring_index == E.WIND then
    self.use_skyfall_severance = ctx.has_char("cartethyia") and ctx.has_char("phoebe")
  end
end

local function rover_electric_skill_ready(self, ctx)
  -- 小 E 提示可能误匹配，须同时确认回路满格标记
  return ctx.is_forte_full(self) and ctx.is_e_forte_full(self)
end

local function rover_short_electric_skill(self, ctx)
  -- 强化 E 可在普通 E 冷却期间触发，不以普通 CD 拦截
  for _ = 1, 2 do
    if ctx.is_done() or not rover_electric_skill_ready(self, ctx) then
      return false
    end
    local start_t = ctx.now()
    ctx.send_resonance_key(self)
    local consumed = ctx.wait_until(function()
      return ctx.elapsed_freeze(start_t) >= 1.5
        and (not ctx.is_forte_full(self))
        and (not ctx.is_e_forte_full(self))
    end, 2.6, { interval = 0.2 })
    if consumed then
      self.last_res = ctx.now()
      return true
    end
  end
  return false
end

local function rover_perform_electric(self, ctx)
  ctx.wait_down(self, false)
  ctx.click_echo(self)
  ctx.click_liberation(self, { click_f = false, wait_if_cd_ready = BASE_LIB_WAIT_CD })
  if not rover_electric_skill_ready(self, ctx) and ctx.resonance_available(self) then
    if ctx.click_resonance(self, { send_click = false, time_out = 1 }) then
      ctx.sleep(100)
    end
  end
  local start_t = ctx.now()
  local duration = self.has_intro and 8.0 or 12.0
  while not ctx.is_done()
    and not rover_electric_skill_ready(self, ctx)
    and ctx.elapsed_freeze(start_t) < duration
    and (ctx.now() - start_t) < (duration + 15.0) do
    ctx.click(0.1)
  end
  if not rover_electric_skill_ready(self, ctx) then
    return
  end
  if not rover_short_electric_skill(self, ctx) then
    return
  end
  if not ctx.is_con_full(self) then
    ctx.click_liberation(self, { click_f = false, wait_if_cd_ready = BASE_LIB_WAIT_CD })
  end
  if not ctx.is_con_full(self) then
    ctx.continues_normal_attack(self, 2.0, { until_con_full = true })
  end
end

local function rover_perform_spectro(self, ctx)
  if self.has_intro then
    ctx.continues_normal_attack(self, 1.0)
  end
  ctx.wait_down(self, true)
  -- aftertune_combo: 重击 + 停顿 + 连击
  ctx.heavy_attack(self, 0.6)
  ctx.sleep(400)
  ctx.continues_normal_attack(self, 0.7)
  ctx.click_echo(self, { time_out = 0 })
  if ctx.is_forte_full(self) then
    if ctx.resonance_available(self) and ctx.click_resonance(self, { send_click = true }) then
      ctx.continues_normal_attack(self, 1.4)
      ctx.sleep(100)
    end
  end
  if not ctx.click_liberation(self, { send_click = true, wait_if_cd_ready = BASE_LIB_WAIT_CD }) then
    ctx.click_resonance(self, { send_click = true })
  end
end

local function rover_perform_havoc(self, ctx)
  ctx.wait_down(self, true)
  heavy_click_mouse_forte(self, ctx)
  ctx.click_liberation(self, { send_click = true, wait_if_cd_ready = BASE_LIB_WAIT_CD })
  if ctx.click_resonance(self, { send_click = true }) then
    return false
  end
  if not ctx.click_echo(self) then
    ctx.click(0)
  end
  local rem = 1.1 - ctx.elapsed_freeze(self.last_switch_time or -1)
  if rem > 0 then
    ctx.continues_normal_attack(self, rem)
  end
  return false
end

local function rover_wind_flying(self, ctx)
  -- ctx 未暴露 has_lavitator 且 edge_levitator 区域未收录时，回退用共鸣图标亮度判断滞空
  if ctx.flying(self) then
    return true
  end
  return ctx.current_resonance() > 0.15
end

local function rover_wind_click_while_flying(self, ctx, duration, interval)
  local gap_ms = math.floor((interval or 0.1) * 1000)
  local start_t = ctx.now()
  while not ctx.is_done() and (ctx.now() - start_t) < duration do
    if not rover_wind_flying(self, ctx) then
      return false
    end
    ctx.click(0)
    ctx.sleep(gap_ms)
  end
  return true
end

local function rover_wind_wait_down(self, ctx, check_forte_full)
  if check_forte_full == nil then
    check_forte_full = true
  end
  if rover_wind_flying(self, ctx) then
    if ctx.flying(self) then
      ctx.wait_down(self, true)
    else
      local last_click = -1
      ctx.wait_until(function()
        return ctx.current_resonance() < 0.15
      end, 2.5, {
        interval = 0.05,
        post_action = function()
          local now = ctx.now()
          if last_click < 0 or (now - last_click) >= 0.1 then
            ctx.click(0.01)
            last_click = now
          end
        end,
      })
    end
  end
  if check_forte_full then
    ctx.sleep(30)
    if ctx.is_forte_full(self) then
      ctx.send_resonance_key(self)
    end
  else
    ctx.sleep(10)
  end
  return true
end

local function rover_perform_wind(self, ctx)
  if not (self.has_intro and rover_wind_click_while_flying(self, ctx, 2.0)) then
    rover_wind_wait_down(self, ctx, false)
    if ctx.resonance_available(self) and not ctx.is_forte_full(self) then
      ctx.click_echo(self, { time_out = 0 })
      local start_t = ctx.now()
      local flying = false
      while not ctx.is_done() and (ctx.now() - start_t) < 1.0 do
        ctx.send_resonance_key(self)
        ctx.click(0.1)
        flying = rover_wind_flying(self, ctx)
        if flying then
          break
        end
      end
      local use_skyfall = self.use_skyfall_severance == true
      if flying then
        rover_wind_click_while_flying(self, ctx, use_skyfall and 1.6 or 1.74)
      end
      if use_skyfall and ctx.click_resonance(self, { send_click = false }) then
        rover_wind_click_while_flying(self, ctx, 1.0)
      end
    end
  end
  ctx.click_liberation(self, { send_click = true, wait_if_cd_ready = BASE_LIB_WAIT_CD })
  rover_wind_wait_down(self, ctx, true)
end

local function rover_perform_basic(self, ctx)
  if self.has_intro then
    ctx.continues_normal_attack(self, (self.intro_motion_freeze_duration or 0.9) + 0.2)
  end
  ctx.wait_down(self, true)
  ctx.click_echo(self)
  local liber = ctx.click_liberation(self, { send_click = true, wait_if_cd_ready = BASE_LIB_WAIT_CD })
  local res = ctx.click_resonance(self, { send_click = true })
  if not (liber or res) then
    ctx.continues_normal_attack(self, 1.0)
  end
end

M.rover = {
  reset_state = function(self)
    if (self.ring_index or -1) > 0 then
      self._last_known_form = self.ring_index
    else
      self._last_known_form = self._last_known_form or -1
    end
    self.ring_index = -1
    self.use_skyfall_severance = false
    rover_sync_identity(self)
  end,
  do_perform = function(self, ctx)
    rover_init(self, ctx)
    if not self.has_intro then
      ctx.sleep(10)
    end
    local ring = self.ring_index or -1
    if ring == E.HAVOC then
      self.intro_motion_freeze_duration = 0.64
      if rover_perform_havoc(self, ctx) then
        return
      end
    elseif ring == E.SPECTRO then
      self.intro_motion_freeze_duration = 0.92
      rover_perform_spectro(self, ctx)
    elseif ring == E.WIND then
      self.intro_motion_freeze_duration = 0.52
      rover_perform_wind(self, ctx)
    elseif ring == E.ELECTRIC then
      rover_perform_electric(self, ctx)
    else
      rover_perform_basic(self, ctx)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 鉴心 Jianxin.py ====================
M.jianxin = {
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.0)
    end
    ctx.click_liberation(self, { wait_if_cd_ready = BASE_LIB_WAIT_CD })
    if ctx.resonance_available(self) then
      ctx.click_resonance(self, { send_click = true })
    end
    if ctx.echo_available(self) then
      ctx.click_echo(self)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 渊武 Yuanwu.py ====================
M.yuanwu = {
  do_perform = function(self, ctx)
    if ctx.click_liberation(self, { con_less_than = 1, wait_if_cd_ready = BASE_LIB_WAIT_CD }) then
      ctx.click_resonance(self, { send_click = true })
      ctx.switch_next_char(self)
      return
    end
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.2)
      ctx.switch_next_char(self)
      return
    end
    ctx.click_resonance(self, { send_click = true })
    ctx.click_echo(self)
    ctx.switch_next_char(self)
  end,
}

-- ==================== 炽霞 Chixia.py ====================
-- 上游 Chixia.do_perform 整体被注释，实际沿用 BaseChar.do_perform
M.chixia = {
  reset_state = function(self)
    self.bullets = 0
  end,
  do_perform = base_do_perform,
}

-- ==================== 丹瑾 Danjin.py ====================
M.danjin = {
  do_perform = function(self, ctx)
    if ctx.click_liberation(self, { wait_if_cd_ready = BASE_LIB_WAIT_CD }) then
      ctx.sleep(1200)
      ctx.click_echo(self, { time_out = 2 })
      ctx.switch_next_char(self)
      return
    end
    if ctx.is_forte_full(self) and self.has_intro then
      ctx.heavy_attack(self, 0.8)
      ctx.sleep(200)
      ctx.normal_attack(self)
      ctx.sleep(100)
      ctx.switch_next_char(self)
      return
    end
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.1)
    else
      ctx.wait_down(self, true)
      ctx.continues_normal_attack(self, 0.4)
    end
    ctx.continues_click(self, ctx.keys.skill, 1.1, 0.2)
    ctx.switch_next_char(self)
  end,
}

-- ==================== 卡卡罗 Calcharo.py ====================
M.calcharo = {
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.sleep(1000)
      -- 对应 wait_in_team_and_world(time_out=3, raise_if_not_found=False)
      ctx.wait_in_team(3.0)
    end
    base_do_perform(self, ctx)
  end,
}

return M
