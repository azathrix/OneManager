-- 鸣潮角色状态机 batch3（1:1 参考 .local/ww512/*.py）：
-- phrolova / augusta / iuno / galbrena / qiuyuan / chisa / denia / buling / lynae / mornye
-- 所有按键/鼠标按住操作均走 ctx 安全封装（heavy_attack / heavy_click_forte / hold_resonance / hold_liberation / continues_right_click）。

local char_db = require("char_db")
local P = char_db.SWITCH_PRIORITY

local M = {}

-- 卜灵卦象识别框（3840x2160 基准 1664,1776,2138,1869 归一化，对应 Douling.py douling_gua）。
local BULING_GUA_BOX = {
  x = 1664 / 3840,
  y = 1776 / 2160,
  w = (2138 - 1664) / 3840,
  h = (1869 - 1776) / 2160,
}

-- 琳奈流光/色彩能量条检测框（5120x2880 基准 2846,2602,2889,2690 归一化，对应 Linnai.py color_full）。
local LYNAE_COLOR_FULL_BOX = {
  x = 2846 / 5120,
  y = 2602 / 2880,
  w = (2889 - 2846) / 5120,
  h = (2690 - 2602) / 2880,
}

--- 判断角色对象是否匹配给定 id 或 canonical_template 列表。
local function char_matches(char_obj, ...)
  if not char_obj then
    return false
  end
  local id = char_obj.id
  local tpl = char_obj.canonical_template
  local count = select("#", ...)
  for i = 1, count do
    local target = select(i, ...)
    if id == target or tpl == target then
      return true
    end
  end
  return false
end

--- 安全读取角色开关配置（char_config 当前可能为空表）。
local function read_char_config_flag(self, ctx, key)
  local cfg = ctx.char_config(self)
  return type(cfg) == "table" and cfg[key] == true
end

--- 通用带自定义谓词的重击释放回路（1:1 对齐 BaseChar.heavy_click_forte(check_fun)）。
local function heavy_click_forte_with(self, ctx, check_fn, max_sec)
  return ctx.heavy_click_forte(self, check_fn, max_sec or 2.0)
end

--- 守岸人延奏后自动闪避联动（对应 Phrolova/Augusta/Galbrena/Qiuyuan.shorekeeper_auto_dodge）。
local function shorekeeper_auto_dodge(ctx, condition_fn)
  local list = ctx.chars()
  if type(list) ~= "table" then
    return false
  end
  local sk = nil
  for i = 1, #list do
    local c = list[i]
    if char_matches(c, "shorekeeper", "char_shorekeeper") then
      sk = c
      break
    end
  end
  if not sk then
    return false
  end
  local outro = sk.outrotime or -1
  local count = sk.dodge_count or 0
  if outro < 0 or ctx.elapsed_freeze(outro) >= 30 or count <= 0 then
    return false
  end
  local clicked = false
  local start_t = ctx.now()
  while not ctx.is_done() and (ctx.now() - start_t) < 1.5 do
    if not condition_fn() then
      break
    end
    ctx.continues_right_click(sk, 0.05)
    ctx.sleep(50)
    clicked = true
  end
  if clicked then
    sk.dodge_count = count - 1
  end
  return clicked
end

--- 1:1 对齐 Galbrena.py:39-46：仅检查 box_target_enemy_long 中的 ['has_target', 'no_target']（阈值 0.6）。
local function check_target_res_in_long_box(ctx)
  if not ctx.is_in_team() then
    return false
  end
  return ctx.find_one({ "has_target", "no_target" }, { box = "box_target_enemy_long", threshold = 0.6 }) ~= nil
end

--- 1:1 对齐 Linnai.py:96-110：按 target_box_long2 -> box_target_enemy_long -> target_box_short 顺序检测。
local function lynae_check_res(ctx)
  if not ctx.is_in_team() then
    return false
  end
  if ctx.find_one({ "has_target", "no_target" }, { box = "target_box_long2", threshold = 0.6 }) ~= nil then
    return true
  end
  if ctx.find_one({ "has_target", "no_target" }, { box = "box_target_enemy_long", threshold = 0.6 }) ~= nil then
    return true
  end
  return ctx.find_one("target_box_short", { threshold = 0.6 }) ~= nil
end

-- ==================== 弗洛洛 Phrolova.py ====================
local function phrolova_res_available(self, ctx)
  if self.sp then
    return not (ctx.flying(self) or ctx.has_cd(self, "resonance"))
  end
  return ctx.resonance_available(self)
end

local function phrolova_heavy_and_liber(self, ctx)
  if heavy_click_forte_with(self, ctx, function() return ctx.is_mouse_forte_full(self) end, 2.0) then
    ctx.wait_until(function()
      return ctx.click_liberation(self, { wait_if_cd_ready = 0 })
    end, 3.0)
    return true
  end
  return false
end

local function phrolova_cantarella_outro_ready(self, ctx, current_char, has_intro)
  return ctx.elapsed_freeze(self.last_liberation or -1) > 14
    and has_intro
    and char_matches(current_char, "cantarella", "char_cantarella")
end

M.phrolova = {
  reset_state = function(self)
    self.last_liberation = -1
    self.sp = false
    self.res_ready = false
  end,

  skip_combat_check = function(self, ctx)
    return ctx.elapsed_freeze(self.last_liberation or -1) < 2
  end,

  f_break = function(self, ctx, check_f_on_switch, force)
    -- 赫卡忒期间无法处决，保留切人后的 F 处决给队友
    if check_f_on_switch and not force
      and (self.last_liberation or -1) >= 0
      and ctx.elapsed_freeze(self.last_liberation or -1) < 24
    then
      local in_team, current_index = ctx.is_in_team()
      if in_team and current_index == self.index then
        return false
      end
    end
    return ctx.f_break(self, check_f_on_switch, force)
  end,

  get_switch_priority = function(self, ctx, current_char, has_intro, _target_low_con)
    if phrolova_cantarella_outro_ready(self, ctx, current_char, has_intro) then
      return P.MUST
    end
    if ctx.elapsed_freeze(self.last_liberation or -1) < 24 then
      return P.NO
    end
    return P.NORMAL
  end,

  do_perform = function(self, ctx)
    self.last_liberation = -1
    local perform_under_outro = false
    self.sp = false
    if self.has_intro then
      self.res_ready = false
      if ctx.check_outro(self) == "char_cantarella" then
        perform_under_outro = true
      end
      ctx.continues_normal_attack(self, 1.7)
      ctx.continues_right_click(self, 0.1)
    end
    if ctx.flying(self) then
      ctx.wait_down(self)
    end
    if ctx.liberation_available(self) and ctx.click_liberation(self, { wait_if_cd_ready = 0 }) then
      ctx.switch_next_char(self)
      return
    end
    if phrolova_heavy_and_liber(self, ctx) then
      ctx.switch_next_char(self)
      return
    end
    if phrolova_res_available(self, ctx) or self.res_ready then
      ctx.continues_normal_attack(self, 0.1)
      ctx.click_resonance(self)
      ctx.continues_normal_attack(self, 0.1)
      ctx.wait_until(function()
        return not phrolova_res_available(self, ctx)
      end, 0.3, {
        post_action = function() ctx.click() end,
      })
      if not ctx.click_echo(self) then
        ctx.continues_right_click(self, 0.1)
      end
    end
    self.res_ready = false

    local start_t = ctx.now()
    local perf_anchor = (self.last_perform and self.last_perform > 0) and self.last_perform or start_t
    if perform_under_outro then
      self.sp = true
    end
    while not ctx.is_done() do
      -- 坎特蕾拉延奏窗口延长至 16s（扣除冻结），否则站场 4s，另加绝对上限防死循环
      if perform_under_outro then
        if ctx.elapsed_freeze(perf_anchor) >= 16 or (ctx.now() - start_t) >= 24 then
          break
        end
      elseif (ctx.now() - start_t) >= 4 then
        break
      end

      if ctx.liberation_available(self) and ctx.click_liberation(self, { wait_if_cd_ready = 0 }) then
        ctx.switch_next_char(self)
        return
      end
      if ctx.flying(self) then
        shorekeeper_auto_dodge(ctx, function() return ctx.flying(self) end)
      end
      if phrolova_heavy_and_liber(self, ctx) then
        ctx.switch_next_char(self)
        return
      end
      if phrolova_res_available(self, ctx) and (ctx.now() - start_t) > 1 then
        if perform_under_outro then
          ctx.continues_normal_attack(self, 0.3)
          if ctx.click_resonance(self) then
            ctx.continues_normal_attack(self, 0.1)
            ctx.wait_until(function()
              return not phrolova_res_available(self, ctx)
            end, 0.3, {
              post_action = function() ctx.click() end,
            })
            if not ctx.click_echo(self) then
              ctx.continues_right_click(self, 0.1)
            end
          end
        else
          self.res_ready = true
          break
        end
      end
      ctx.click()
      ctx.sleep(50)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 奥古斯塔 Augusta.py ====================
local AUGUSTA_SWITCH_TIME = 3

local function augusta_check_majesty(ctx)
  return ctx.current_liberation() > 0
    and ctx.find_one("Augusta_lib2", { threshold = 0.5 }) ~= nil
end

local function augusta_lib_available(self, ctx)
  if ctx.current_liberation() <= 0 then
    return false
  end
  return ctx.find_one("Augusta_lib1", { threshold = 0.5 }) ~= nil
end

local function augusta_check_prowess(ctx)
  return ctx.find_one("target_enemy_long_inner", { threshold = 0.8 }) ~= nil
end

local function augusta_perform_prowess(self, ctx)
  if not heavy_click_forte_with(self, ctx, function() return augusta_check_prowess(ctx) end, 2.0) then
    return false
  end
  ctx.continues_normal_attack(self, 0.3)
  return true
end

local function augusta_perform_majesty(self, ctx, time_out, wait_down)
  local limit = time_out or 0.6
  if wait_down then
    ctx.hold_liberation(self, 2.0, function()
      return ctx.is_in_team() and ctx.flying(self)
    end)
    limit = 0.2
  end
  -- 以 hold_liberation 替代裸 send_key_down/send_key_up，避免异常时卡键
  ctx.hold_liberation(self, limit, function()
    return ctx.is_in_team()
  end)
  local start_t = ctx.now()
  if ctx.is_real_mode and ctx.is_in_team() then
    ctx.set_in_liberation(false)
    return false
  end
  if ctx.is_real_mode then
    ctx.set_in_liberation(true)
    local ok_m, err_m = pcall(function()
      ctx.wait_until(function()
        return ctx.is_in_team()
      end, 10.0, {
        post_action = function() ctx.click() end,
      })
    end)
    ctx.set_in_liberation(false)
    if not ok_m then error(err_m) end
    ctx.add_freeze_duration(start_t, ctx.now() - start_t)
  end
  return true
end

M.augusta = {
  do_perform = function(self, ctx)
    local time_out = AUGUSTA_SWITCH_TIME
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.13)
      if self.has_sub_dps_intro and ctx.check_outro(self) == "char_iuno" then
        time_out = 14
      end
    end
    if ctx.flying(self) then
      ctx.wait_down(self)
    end

    local start_t = ctx.now()
    while not ctx.is_done() and (ctx.now() - start_t) < (time_out + 3) do
      ctx.cycle_start(self)
      if augusta_check_majesty(ctx) then
        if augusta_perform_majesty(self, ctx, 0.6, false) then
          ctx.send_echo_key(self)
          ctx.switch_next_char(self)
          return
        end
      end
      if ctx.flying(self) then
        shorekeeper_auto_dodge(ctx, function() return ctx.flying(self) end)
      end
      if augusta_check_prowess(ctx) and augusta_perform_prowess(self, ctx) then
        if (ctx.now() - start_t) > time_out then
          ctx.switch_next_char(self)
          return
        end
      end

      local skip_rest = false
      if not ctx.has_cd(self, "resonance") then
        local res_t0 = ctx.now()
        ctx.click_resonance(self)
        if (ctx.now() - res_t0) < 1.4 then
          if ctx.flying(self) then
            skip_rest = true
          elseif ctx.wait_until(function() return augusta_check_prowess(ctx) end, 1.0)
            and augusta_perform_prowess(self, ctx)
          then
            if (ctx.now() - start_t) > time_out and not ctx.flying(self) then
              ctx.switch_next_char(self)
              return
            end
          end
        else
          if augusta_check_majesty(ctx) then
            ctx.wait_down(self)
            if augusta_perform_majesty(self, ctx, 0.6, false) then
              ctx.send_echo_key(self)
            end
            ctx.switch_next_char(self)
            return
          end
        end
      end

      if not skip_rest then
        if augusta_lib_available(self, ctx) then
          if ctx.wait_until(function()
            return not augusta_lib_available(self, ctx)
          end, 2.0, {
            post_action = function() ctx.send_liberation_key(self) end,
          }) then
            self.last_liberation = ctx.now()
            if time_out < 14 then
              ctx.switch_next_char(self)
              return
            end
          end
        end
        ctx.click()
        ctx.cycle_sleep(self)
      end
    end
    ctx.send_echo_key(self)
    ctx.switch_next_char(self)
  end,

  on_combat_end = function(self, ctx, chars)
    if type(chars) ~= "table" or #chars == 0 then
      return
    end
    -- Lua 下标从 1 开始，对应 Python (index + 1) % len + 1
    local next_idx = ((self.index or 1) % #chars) + 1
    local key = ctx.keys["switch" .. tostring(next_idx)] or tostring(next_idx)
    ctx.press(key, 100)
  end,
}

-- ==================== 尤诺 Iuno.py ====================
local function iuno_is_c6(self, ctx)
  return read_char_config_flag(self, ctx, "Iuno C6")
end

local function iuno_do_everything(self, ctx, time_out)
  local limit = time_out or 1.5
  if self.has_intro then
    limit = limit + 4
  end
  local start_t = ctx.now()
  local abs_start = start_t
  local last_action = "click"
  ctx.click_echo(self)
  local c6_performed = false
  local jumped = false

  while not ctx.is_done()
    and ctx.elapsed_freeze(start_t) < limit
    and (ctx.now() - abs_start) < 25.0
  do
    local cycle_start = ctx.now()
    local heavy_success = false
    local heavy_tries = 0
    while not ctx.is_done()
      and heavy_tries < 10
      and ctx.elapsed_freeze(self.last_heavy or -1) > 20
      and ctx.find_one("iuno_heavy", { box = "box_extra_action", threshold = 0.6 }) ~= nil
    do
      heavy_tries = heavy_tries + 1
      ctx.sleep(50)
      ctx.heavy_attack(self, 0.6)
      ctx.sleep(50)
      heavy_success = true
    end
    if heavy_success then
      self.last_heavy = ctx.now()
      if not c6_performed and iuno_is_c6(self, ctx) then
        c6_performed = true
        start_t = ctx.now()
        limit = 5
      else
        return true
      end
    end

    local skip_rest = false
    if not jumped and ctx.find_one("iuno_jump", { box = "box_extra_action", threshold = 0.6 }) ~= nil then
      local jump_tries = 0
      while not ctx.is_done()
        and jump_tries < 10
        and ctx.find_one("iuno_jump", { box = "box_extra_action", threshold = 0.6 }) ~= nil
      do
        jump_tries = jump_tries + 1
        ctx.jump()
      end
      limit = limit + 3
      jumped = true
      if self.has_intro then
        skip_rest = true
      else
        -- 无变奏直接切人取消后摇
        return false
      end
    end

    if not skip_rest then
      if ctx.elapsed_freeze(self.last_liberation or -1) > 20
        and ctx.click_liberation(self, { wait_if_cd_ready = 0 })
      then
        start_t = ctx.now()
        limit = 3
      end
      if last_action == "click" then
        last_action = "resonance"
        ctx.send_resonance_key(self)
      else
        last_action = "click"
        ctx.click()
      end
      local remain = 0.1 - (ctx.now() - cycle_start)
      if remain > 0 then
        ctx.sleep(math.floor(remain * 1000))
      end
    end
  end
  return false
end

M.iuno = {
  reset_state = function(self)
    self.last_heavy = -1
  end,

  do_perform = function(self, ctx)
    ctx.wait_down(self)
    iuno_do_everything(self, ctx, 1.5)
    ctx.switch_next_char(self)
  end,

  on_combat_end = function(self, ctx, chars)
    ctx.switch_other_char(self, chars)
  end,
}

-- ==================== 嘉贝莉娜 Galbrena.py ====================
M.galbrena = {
  do_perform = function(self, ctx)
    if self.has_intro then
      -- 1:1 对齐 Galbrena.py:11-17：单次连续 1.44s 按住蓄力，满 1.0s 后若 need_fast_perform 则实时松手切人
      local h_start = ctx.now()
      local aborted = false
      ctx.heavy_attack(self, 1.44, {
        check_fn = function()
          if (ctx.now() - h_start) >= 1.0 and ctx.need_fast_perform(self) then
            aborted = true
            return false
          end
          return true
        end,
      })
      if aborted then
        ctx.switch_next_char(self)
        return
      end
      ctx.continues_right_click(self, 0.6)
    elseif ctx.flying(self) then
      ctx.wait_down(self)
    end

    ctx.click_echo(self, { time_out = 0 })
    if ctx.is_forte_full(self) and not ctx.need_fast_perform(self) then
      ctx.click_resonance(self)
      if ctx.click_liberation(self) then
        ctx.continues_normal_attack(self, 1.0)
      end
    end

    if check_target_res_in_long_box(ctx) and not ctx.need_fast_perform(self) then
      ctx.click_liberation(self)
      local start_t = ctx.now()
      while not ctx.is_done() and check_target_res_in_long_box(ctx) and (ctx.now() - start_t) < 10.0 do
        if ctx.flying(self) then
          shorekeeper_auto_dodge(ctx, function() return ctx.flying(self) end)
        end
        ctx.click(0.1)
      end
      ctx.switch_next_char(self)
      return
    end

    ctx.continues_normal_attack(self, 1.0)
    ctx.click_resonance(self)
    ctx.switch_next_char(self)
  end,
}

-- ==================== 仇远 Qiuyuan.py ====================
M.qiuyuan = {
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.17)
    end
    if ctx.flying(self) then
      ctx.wait_down(self)
    end

    local start_t = ctx.now()
    local abs_start = start_t
    local limit = self.has_sub_dps_intro and 4.0 or 1.2
    local lib_reset = false

    while not ctx.is_done() and (ctx.now() - start_t) < limit and (ctx.now() - abs_start) < 12.0 do
      ctx.click_echo(self, { time_out = 0 })
      if not lib_reset and (ctx.now() - start_t) < 0.5 and ctx.click_liberation(self) then
        start_t = ctx.now()
        lib_reset = true
      end
      if heavy_click_forte_with(self, ctx, function() return ctx.is_mouse_forte_full(self) end, 2.0) then
        ctx.switch_next_char(self)
        return
      end
      if ctx.flying(self) and not ctx.is_mouse_forte_full(self) then
        shorekeeper_auto_dodge(ctx, function() return ctx.flying(self) end)
      end
      ctx.click()
      ctx.sleep(50)
    end
    ctx.click_resonance(self)
    ctx.switch_next_char(self)
  end,
}

-- ==================== 千咲 Chisa.py ====================
local CHISA_SUPPORT_DURATION = 1.2
local CHISA_SUPPORT_LONG_DURATION = 10.0
local CHISA_INTRO_ATTACK_DURATION = 2.0

local function chisa_is_dps(self, ctx)
  return read_char_config_flag(self, ctx, "Chisa DPS")
end

local function chisa_perform_forte(self, ctx)
  if ctx.flying(self) then
    ctx.wait_down(self)
  end
  ctx.hold_resonance(self, 1.2)
  if ctx.is_forte_full(self) then
    return false
  end
  ctx.heavy_attack(self, 3.5)
  return true
end

local function chisa_do_support_perform(self, ctx)
  local needs_long_actions = self.has_intro and not ctx.has_buff(self)
  if self.has_intro then
    ctx.continues_normal_attack(self, CHISA_INTRO_ATTACK_DURATION)
  end
  local duration = needs_long_actions and CHISA_SUPPORT_LONG_DURATION or CHISA_SUPPORT_DURATION
  if ctx.flying(self) and not ctx.liberation_available(self) and not ctx.resonance_available(self) then
    ctx.wait_down(self)
  end
  ctx.click_echo(self, { time_out = 0 })

  local start_t = ctx.now()
  while not ctx.is_done()
    and ctx.elapsed_freeze(start_t) < duration
    and (ctx.now() - start_t) < (duration + 12.0)
  do
    ctx.cycle_start(self)
    if ctx.is_con_full(self) then
      ctx.switch_next_char(self)
      return
    end
    if ctx.liberation_available(self) then
      ctx.click_liberation(self, { wait_if_cd_ready = 0 })
    elseif ctx.is_forte_full(self) then
      if chisa_perform_forte(self, ctx) then
        break
      end
    elseif ctx.click_resonance(self, { time_out = 0 }) then
      -- 已施放共鸣技能
    else
      ctx.click()
    end
    ctx.cycle_sleep(self)
  end
  ctx.switch_next_char(self)
end

local function chisa_do_dps_perform(self, ctx)
  local timeout = 2.5
  self.check_f_on_switch = true
  if self.has_intro then
    ctx.continues_normal_attack(self, 0.8)
    timeout = 2.3
  end
  if ctx.flying(self) and not ctx.liberation_available(self) and not ctx.resonance_available(self) then
    ctx.wait_down(self)
  end
  ctx.click_echo(self)

  local start_t = ctx.now()
  local abs_start = start_t
  local under_liber = false
  local res_reset = false

  while not ctx.is_done() and (ctx.now() - start_t) < timeout and (ctx.now() - abs_start) < 15.0 do
    if not under_liber and (ctx.now() - start_t) < 0.5 and ctx.click_liberation(self) then
      start_t = ctx.now()
      under_liber = true
      timeout = 10.0
      ctx.sleep(200)
    end
    if not res_reset and (ctx.now() - start_t) < 0.5 and not ctx.is_forte_full(self) and ctx.click_resonance(self) then
      start_t = ctx.now()
      res_reset = true
      if timeout ~= 10.0 then
        timeout = 1.7
      end
    end
    if (under_liber or chisa_is_dps(self, ctx)) and ctx.is_forte_full(self) and chisa_perform_forte(self, ctx) then
      self.check_f_on_switch = false
      ctx.switch_next_char(self)
      return
    end
    ctx.click()
    ctx.sleep(50)
  end
  ctx.switch_next_char(self)
end

M.chisa = {
  do_perform = function(self, ctx)
    if chisa_is_dps(self, ctx) then
      chisa_do_dps_perform(self, ctx)
    else
      chisa_do_support_perform(self, ctx)
    end
  end,
}

-- ==================== 德妮娅 Denia.py ====================
M.denia = {
  reset_state = function(self)
    self.lib_2 = -1
    self.lib_1_casted = false
  end,

  get_switch_priority = function(self, ctx, current_char, has_intro, _target_low_con)
    if has_intro then
      if char_matches(current_char, "aemeath", "char_aemeath", "qingxiao", "char_qingxiao")
        and not ctx.has_buff(self)
      then
        return P.NORMAL
      end
      return P.NO + 1
    elseif ctx.has_buff(self) then
      return P.LOW
    end
    return P.NORMAL
  end,

  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 2.0)
    elseif self.lib_1_casted then
      ctx.continues_normal_attack(self, 1.3)
    end

    local duration = self.lib_1_casted and 4.4 or 1.2
    local start_t = ctx.now()
    while not ctx.is_done()
      and ctx.elapsed_freeze(start_t) < duration
      and (ctx.now() - start_t) < (duration + 12.0)
    do
      ctx.cycle_start(self)
      if ctx.elapsed_freeze(self.lib_2 or -1) < 10 and ctx.is_con_full(self) then
        ctx.switch_next_char(self)
        return
      end
      if ctx.click_resonance(self) then
        -- 已施放共鸣技能
      elseif ctx.liberation_available(self) then
        local is_lib2 = ctx.find_one("denia_end_lib") ~= nil
        if ctx.click_liberation(self, { wait_if_cd_ready = 0 }) then
          if is_lib2 then
            self.lib_2 = ctx.now()
            self.lib_1_casted = false
            ctx.click_echo(self, { time_out = 0 })
            ctx.switch_next_char(self)
            return
          else
            self.lib_1_casted = true
            ctx.continues_normal_attack(self, 1.9)
            ctx.switch_next_char(self)
            return
          end
        end
      else
        ctx.click()
      end
      ctx.cycle_sleep(self)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 卜灵 Douling.py ====================
local function buling_normal_attack_cycle(self, ctx, duration_sec)
  local start_t = ctx.now()
  while not ctx.is_done() and (ctx.now() - start_t) < duration_sec do
    ctx.cycle_start(self)
    if ctx.flying(self) then
      ctx.wait_down(self)
      break
    end
    ctx.click()
    ctx.cycle_sleep(self)
  end
end

--- 1:1 对齐 Douling.py:73-88：channelMinTophat 9×9（已在 features.json 配置）多匹配卦象并按 x 去重排序。
local function buling_gua(ctx)
  local found = {}
  local specs = {
    { label = "douling_gen", kind = "G" },
    { label = "douling_zhen", kind = "Z" },
  }
  for _, spec in ipairs(specs) do
    local hits = ctx.find_features(spec.label, {
      box = BULING_GUA_BOX,
      threshold = 0.65,
      max_results = 8,
    })
    for _, b in ipairs(hits) do
      found[#found + 1] = { b = b, kind = spec.kind }
    end
  end
  table.sort(found, function(a, b)
    return (a.b.score or 0) > (b.b.score or 0)
  end)
  local kept = {}
  for _, item in ipairs(found) do
    local dup = false
    local bw = item.b.w or 0.02
    for _, k in ipairs(kept) do
      if math.abs((item.b.x or 0) - (k.b.x or 0)) <= bw * 0.6 then
        dup = true
        break
      end
    end
    if not dup then
      kept[#kept + 1] = item
    end
  end
  table.sort(kept, function(a, b)
    return (a.b.x or 0) < (b.b.x or 0)
  end)
  local out = {}
  for _, k in ipairs(kept) do
    out[#out + 1] = k.kind
  end
  return table.concat(out)
end

local function buling_heavy_attack_hold(self, ctx, duration_sec)
  local retries = 3
  for _ = 1, retries do
    if ctx.is_done() then
      return
    end
    if ctx.flying(self) then
      ctx.wait_down(self)
      if ctx.is_done() then
        return
      end
    end
    local gua = buling_gua(ctx)
    if #gua == 1 then
      -- 单卦长按会触发鬼门占卦（自伤），直接退出
      return
    end
    local interrupted = false
    local spent = 0
    ctx.heavy_attack(self, duration_sec, {
      check_fn = function()
        if ctx.flying(self) then
          interrupted = true
          return false
        end
        if #gua > 0 then
          if #buling_gua(ctx) < 2 then
            spent = spent + 1
          else
            spent = 0
          end
          if spent >= 2 then
            return false
          end
        end
        return true
      end,
    })
    ctx.sleep(10)
    if not interrupted then
      return
    end
    ctx.wait_down(self)
  end
end

local function buling_finish_and_reset(self, ctx)
  ctx.click_echo(self, { time_out = 0 })
  ctx.click_liberation(self)
  self._segment = 1
  ctx.switch_next_char(self)
end

local function buling_do_segment1(self, ctx)
  buling_normal_attack_cycle(self, ctx, 1.2)
  if ctx.flying(self) then
    ctx.wait_down(self)
  end
  local clicked = ctx.click_resonance(self, { send_click = true, time_out = 0.5 })
  if not clicked then
    buling_finish_and_reset(self, ctx)
    return
  end
  ctx.sleep(200)
  if ctx.flying(self) then
    ctx.wait_down(self)
  end
  buling_normal_attack_cycle(self, ctx, 1.0)
  self._segment = 2
  ctx.switch_next_char(self)
end

local function buling_do_segment2(self, ctx)
  ctx.jump(0.01)
  ctx.sleep(50)
  if ctx.flying(self) then
    ctx.click()
    ctx.sleep(50)
  else
    ctx.wait_down(self)
  end
  buling_heavy_attack_hold(self, ctx, 2.5)
  ctx.click_echo(self, { time_out = 0 })
  ctx.click_liberation(self)
  self._segment = 1
  ctx.switch_next_char(self)
end

M.buling = {
  reset_state = function(self)
    self._segment = 1
  end,

  get_switch_priority = function(self, ctx, _current_char, _has_intro, _target_low_con)
    if (self.last_perform or 0) > 0 and ctx.elapsed_freeze(self.last_perform) < 8 then
      return P.NO
    end
    return P.NORMAL
  end,

  do_perform = function(self, ctx)
    if (self._segment or 1) == 1 then
      buling_do_segment1(self, ctx)
    else
      buling_do_segment2(self, ctx)
    end
  end,
}

-- ==================== 琳奈 Linnai.py ====================
local LYNAE_INTRO_RES_WAIT = 1.0
local LYNAE_AEMEATH_INTRO_RES_WAIT = 1.6

local function lynae_is_color_full(ctx)
  return ctx.color_percent(LYNAE_COLOR_FULL_BOX, char_db.FORTE_WHITE_COLOR) > 0.06
end

local function lynae_wait_after_resonance_kick(self, ctx)
  ctx.sleep(300)
  ctx.wait_down(self)
end

local function lynae_wait_for_accelerate_ready(self, ctx)
  if lynae_check_res(ctx) then
    return true
  end
  local time_out = LYNAE_INTRO_RES_WAIT
  if self.has_intro and ctx.check_outro(self) == "char_aemeath" then
    time_out = LYNAE_AEMEATH_INTRO_RES_WAIT
  end
  return ctx.wait_until(function()
    return lynae_check_res(ctx)
  end, time_out, {
    post_action = function() ctx.click(0.1) end,
  })
end

local function lynae_perform_under_intro(self, ctx)
  if not lynae_wait_for_accelerate_ready(self, ctx) then
    return false
  end
  ctx.wait_until(function()
    return lynae_is_color_full(ctx) or ctx.is_con_full(self)
  end, 1.0, {
    post_action = function() ctx.click() end,
  })
  if ctx.wait_until(function()
    return not ctx.is_forte_full(self)
  end, 3.0, {
    post_action = function() ctx.jump() end,
  }) then
    if ctx.wait_until(function()
      return ctx.click_resonance(self) and true or false
    end, 2.0, {
      post_action = function() ctx.click() end,
    }) then
      lynae_wait_after_resonance_kick(self, ctx)
      local second_kick = false
      ctx.wait_until(function()
        if ctx.is_con_full(self) then
          return true
        end
        second_kick = ctx.click_resonance(self) and true or false
        return second_kick
      end, 3.0, {
        post_action = function() ctx.click() end,
      })
      if second_kick then
        lynae_wait_after_resonance_kick(self, ctx)
      end
    end
  end
  if not ctx.is_con_full(self) and ctx.click_liberation(self) then
    ctx.wait_until(function()
      return ctx.is_con_full(self)
    end, 1.2, {
      post_action = function() ctx.click(0.1) end,
    })
  end
  return true
end

local function lynae_charge_heavy(self, ctx)
  -- 无论是否协奏入场都蓄力（Mornye 不满协奏切来也需蓄力进入加速态）
  ctx.continues_normal_attack(self, 1.0)
  ctx.click_echo(self, { time_out = 0 })
  if not ctx.is_con_full(self) then
    ctx.click_liberation(self)
  end
  if not ctx.is_mouse_forte_full(self) then
    ctx.click_resonance(self)
  end
  ctx.wait_until(function()
    return ctx.is_mouse_forte_full(self)
  end, 2.0, {
    post_action = function() ctx.click() end,
  })

  -- 1:1 对齐 Linnai.py:33-39：单次持续按住最多 5.0s 直至 mouse_forte 耗尽
  ctx.heavy_attack(self, 5.0, {
    check_fn = function()
      return ctx.is_mouse_forte_full(self)
    end,
  })
  local released = not ctx.is_mouse_forte_full(self)

  if released then
    ctx.sleep(400)
    lynae_perform_under_intro(self, ctx)
  end
end

M.lynae = {
  reset_state = function(self)
    self.last_heavy = -1
  end,

  get_switch_priority = function(_self, _ctx, current_char, _has_intro, _target_low_con)
    -- 莫宁离场强制切琳奈
    if char_matches(current_char, "mornye", "char_moning", "char_moning_new") then
      return P.MUST
    end
    return P.NORMAL
  end,

  do_perform = function(self, ctx)
    if self.has_intro and lynae_check_res(ctx) then
      ctx.continues_normal_attack(self, 1.33)
    else
      lynae_charge_heavy(self, ctx)
    end
    if ctx.liberation_available(self) then
      ctx.click_liberation(self)
    end
    ctx.switch_next_char(self)
  end,

  on_combat_end = function(self, ctx, chars)
    ctx.switch_other_char(self, chars)
  end,
}

-- ==================== 莫宁 Mornye.py ====================
local function mornye_detect_elbow_strike(self, ctx)
  -- 声骸图标在空中亮过再变暗才判定被击飞，避免起飞过渡或空中禁用声骸误判
  if ctx.available("echo", self, true) then
    self.echo_lit_on_air = true
    return false
  end
  return self.echo_lit_on_air == true
end

local function mornye_combo_limit(self, ctx)
  return ctx.elapsed_freeze(self.last_heavy or -1) < 23
end

local function mornye_on_air_actions(self, ctx)
  self.echo_lit_on_air = false
  local start_t = ctx.now()
  while not ctx.is_done() and (ctx.now() - start_t) < 10.0 and ctx.has_long_action2() do
    if mornye_detect_elbow_strike(self, ctx) then
      ctx.wait_until(function()
        return not mornye_detect_elbow_strike(self, ctx)
      end, 1.5, {
        post_action = function() ctx.continues_right_click(self, 0.05) end,
      })
    end
    ctx.click_liberation(self)

    local elbow_hit = false
    if ctx.has_long_action2() and ctx.is_mouse_forte_full(self) then
      local ok = heavy_click_forte_with(self, ctx, function()
        return ctx.is_mouse_forte_full(self) and not mornye_detect_elbow_strike(self, ctx)
      end, 2.0)
      if ok then
        if mornye_detect_elbow_strike(self, ctx) then
          elbow_hit = true
        else
          -- 协奏未满先普攻补满（最多 2s），仍不满再放声骸
          if not ctx.wait_until(function() return ctx.is_con_full(self) end, 1.5) then
            local fill_start = ctx.now()
            while not ctx.is_done()
              and not ctx.is_con_full(self)
              and (ctx.now() - fill_start) < 2.0
              and ctx.has_long_action2()
            do
              ctx.continues_normal_attack(self, 0.5)
              if mornye_detect_elbow_strike(self, ctx) then
                break
              end
            end
            if not ctx.is_con_full(self) then
              ctx.click_echo(self, { duration = 0.2 })
            end
          end
          self.last_heavy = ctx.now()
          self.check_f_on_switch = false
          break
        end
      end
    end

    if not elbow_hit then
      ctx.click_resonance(self)
      ctx.click()
      ctx.sleep(10)
    end
  end
end

local function mornye_not_on_air_actions(self, ctx)
  local start_t = ctx.now()
  local try_dodge = true
  while not ctx.is_done() and (ctx.now() - start_t) < 10.0 and not ctx.has_long_action2() do
    ctx.click()
    ctx.click_resonance(self)
    ctx.sleep(100)
    if ctx.is_mouse_forte_full(self) then
      if try_dodge then
        ctx.click_right()
        try_dodge = false
      end
      ctx.heavy_attack(self, 0.6)
      ctx.sleep(300)
    end
  end
end

M.mornye = {
  reset_state = function(self)
    self.last_heavy = -1
    self.echo_lit_on_air = false
  end,

  get_switch_priority = function(_self, ctx, current_char, has_intro, _target_low_con)
    if has_intro and char_matches(current_char, "aemeath", "char_aemeath", "qingxiao", "char_qingxiao") then
      return P.MUST
    end
    if has_intro and current_char
      and ctx.has_char("lynae")
      and not char_matches(current_char, "lynae", "char_linnai", "char_linnai2")
    then
      return P.MUST
    end
    return P.NORMAL
  end,

  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.33)
    end
    self.check_f_on_switch = true
    if not ctx.has_long_action2() then
      if mornye_combo_limit(self, ctx) then
        if ctx.click_echo(self) then
          ctx.switch_next_char(self)
          return
        elseif ctx.click_resonance(self) then
          -- 地面奶一下，防止主 C 死亡
          ctx.switch_next_char(self)
          return
        else
          ctx.continues_normal_attack(self, 0.1)
          ctx.switch_next_char(self)
          return
        end
      end
      mornye_not_on_air_actions(self, ctx)
    end

    if ctx.has_long_action2() then
      mornye_on_air_actions(self, ctx)
    end
    ctx.switch_next_char(self)
  end,

  on_combat_end = function(self, ctx, chars)
    ctx.switch_other_char(self, chars)
  end,
}

return M
