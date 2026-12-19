-- 鸣潮核心角色 1:1 OK-WW 状态机实现（参考 .local/ww512/*.py）。
-- 所有角色方法签名：
--   do_perform(self, ctx)
--   get_switch_priority(self, ctx, current_char, has_intro, target_low_con) -> SwitchPriority
--   reset_state(self)
--   on_combat_end(self, ctx, chars)

local char_db = require("char_db")
local P = char_db.SWITCH_PRIORITY

local M = {}

local function base_reset(self)
  self.has_intro = false
  self.has_sub_dps_intro = false
  self.current_con = 0
  self.last_full_con_switch_time = -1
  self.liberation_ready_cached = false
  self.echo_ready_cached = false
  self.resonance_ready_cached = false
end

--- OK-WW BaseChar.do_perform：保守通用状态机（等变奏 -> Q -> R -> E 否则重击消耗回路 -> 切人）。
local function base_do_perform(self, ctx)
  ctx.wait_intro(self, 1.2, true)
  ctx.click_echo(self, { time_out = 0 })
  ctx.click_liberation(self)
  local clicked_e = ctx.click_resonance(self, { send_click = true })
  if not clicked_e then
    ctx.heavy_click_forte(self)
  end
  ctx.switch_next_char(self)
end

local function base_switch_priority(_self, _ctx, _current_char, _has_intro, _target_low_con)
  return P.NORMAL
end

local function base_on_combat_end(_self, _ctx, _chars)
  -- 默认不额外操作
end

M.BASE = {
  reset_state = base_reset,
  do_perform = base_do_perform,
  get_switch_priority = base_switch_priority,
  on_combat_end = base_on_combat_end,
}

local LOGIC = {}

-- ==================== 维里奈 Verina.py ====================
LOGIC.verina = {
  reset_state = function(self)
    base_reset(self)
    self.last_heavy = -1
  end,
  get_switch_priority = function(self, ctx, current_char, has_intro, target_low_con)
    if has_intro and current_char and current_char.id == "hiyuki" then
      return P.MUST
    end
    return base_switch_priority(self, ctx, current_char, has_intro, target_low_con)
  end,
  do_perform = function(self, ctx)
    local start_t = ctx.now()
    local function should_stop()
      return ctx.is_done() or ctx.is_con_full(self) or ctx.elapsed_freeze(start_t) >= 6.5
    end
    ctx.continues_normal_attack(self, 0.6)
    local skills = {
      function() if ctx.liberation_available(self) then ctx.click_liberation(self) end end,
      function() if ctx.resonance_available(self) then ctx.click_resonance(self, { send_click = true, time_out = 0 }) end end,
      function() if ctx.echo_available(self) then ctx.click_echo(self, { time_out = 0 }) end end,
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
      ctx.sleep(800)
      local can_heavy = (self.last_heavy == nil or self.last_heavy < 0)
        or ctx.elapsed_freeze(self.last_heavy) >= 8.0
      if ctx.is_forte_full(self) and can_heavy then
        ctx.heavy_attack(self, 0.7)
        self.last_heavy = ctx.now()
      end
      ctx.jump()
      ctx.sleep(10)
      ctx.continues_normal_attack(self, 0.5)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 守岸人 ShoreKeeper.py ====================
LOGIC.shorekeeper = {
  reset_state = function(self)
    base_reset(self)
    self.outrotime = -1
    self.dodge_count = 0
  end,
  get_switch_priority = function(self, ctx, current_char, has_intro, target_low_con)
    if has_intro and current_char and current_char.id == "augusta" then
      return P.MUST
    end
    return base_switch_priority(self, ctx, current_char, has_intro, target_low_con)
  end,
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.sleep(100)
      local in_team = ctx.is_in_team()
      if not in_team then
        ctx.wait_in_team(4.0)
      else
        ctx.continues_normal_attack(self, 1.2)
      end
    end
    ctx.click_echo(self, { time_out = 0 })
    ctx.click_liberation(self)
    local clicked_e = ctx.click_resonance(self, { send_click = true })
    if not clicked_e then
      ctx.heavy_click_forte(self)
    end
    if ctx.is_con_full(self) then
      self.outrotime = ctx.now()
      self.dodge_count = 5
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 散华 Sanhua.py ====================
LOGIC.sanhua = {
  do_perform = function(self, ctx)
    local liber_clicked = false
    local hold_time = 0.85
    ctx.sleep(20)
    local start_t = ctx.now()
    ctx.wait_down(self, false)
    if ctx.click_liberation(self, { send_click = false }) then
      liber_clicked = true
      hold_time = hold_time + 0.1
      ctx.sleep(150)
    elseif ctx.resonance_available(self) then
      ctx.click_resonance(self, { send_click = false })
      start_t = ctx.now()
    end
    local rem = hold_time - ctx.elapsed_freeze(start_t)
    if rem > 0 then
      ctx.heavy_attack(self, math.max(0.15, rem))
    else
      ctx.heavy_attack(self, 0.35)
    end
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

-- ==================== 今汐 Jinhsi.py ====================
LOGIC.jinhsi = {
  reset_state = function(self)
    base_reset(self)
    self.incarnation = false
    self.incarnation_cd = false
    self.has_free_intro = false
  end,
  get_switch_priority = function(self, _ctx, _current_char, has_intro, _target_low_con)
    if has_intro or self.incarnation or self.incarnation_cd then
      return P.MUST
    end
    return P.NO
  end,
  do_perform = function(self, ctx)
    if self.incarnation then
      self.incarnation = false
      local start_t = ctx.now()
      local anim_started = false
      local last_op = "resonance"
      while ctx.now() - start_t < 6.0 do
        if ctx.is_done() then
          break
        end
        if ctx.is_in_team() then
          if last_op == "resonance" then
            ctx.click_attack(1, 100)
            last_op = "click"
          else
            ctx.send_resonance_key(self)
            last_op = "resonance"
          end
          if anim_started then
            break
          end
        else
          anim_started = true
        end
        ctx.sleep(80)
      end
      if not ctx.click_echo(self) then
        ctx.click_attack(1, 60)
      end
      ctx.switch_next_char(self, { free_intro = self.has_free_intro, target_low_con = true })
      self.has_free_intro = false
      return
    elseif self.has_intro or self.incarnation_cd then
      local start_t = ctx.now()
      while ctx.now() - start_t < 4.5 do
        if ctx.is_done() then
          break
        end
        local elapsed = ctx.now() - start_t
        if ctx.has_cd(self, "resonance") then
          if elapsed > 0.3 and elapsed < 1.5 then
            self.incarnation_cd = true
            if not ctx.click_echo(self) then
              ctx.click_attack(1, 60)
            end
            ctx.switch_next_char(self, { free_intro = self.has_free_intro, target_low_con = true })
            self.has_free_intro = false
            return
          elseif elapsed >= 1.5 then
            break
          end
        else
          ctx.send_resonance_key(self)
        end
        ctx.sleep(100)
      end
      if ctx.click_liberation(self, { send_click = true }) then
        ctx.continues_normal_attack(self, 0.3)
      else
        ctx.continues_normal_attack(self, 1.4)
      end
      self.incarnation = true
      self.incarnation_cd = false
      ctx.switch_next_char(self, { free_intro = self.has_free_intro, target_low_con = true })
      self.has_free_intro = false
      return
    end
    ctx.click_echo(self)
    ctx.switch_next_char(self, { free_intro = self.has_free_intro, target_low_con = true })
    self.has_free_intro = false
  end,
}

-- ==================== 椿 Camellya.py ====================
LOGIC.camellya = {
  get_switch_priority = function(self, ctx, current_char, has_intro, target_low_con)
    if has_intro then
      return P.MUST
    end
    return base_switch_priority(self, ctx, current_char, has_intro, target_low_con)
  end,
  on_combat_end = function(self, ctx, chars)
    ctx.switch_other_char(self, chars)
  end,
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.2)
      ctx.sleep(100)
      ctx.heavy_attack(self, 2.2, { until_con_full = true })
    end
    if ctx.liberation_available(self) then
      ctx.click_liberation(self, { con_less_than = 0.82 })
    end
    local start_con = ctx.get_current_con(self)
    local loop_time = start_con < 0.82 and 1.1 or 3.8
    if start_con < 0.82 and ctx.resonance_available(self) then
      ctx.click_resonance(self, { send_click = true })
    end
    local t0 = ctx.now()
    while ctx.now() - t0 < loop_time do
      if ctx.is_done() then
        break
      end
      if ctx.is_con_full(self) then
        -- 一日花 / 爆发重击循环
        ctx.click_resonance(self, { send_click = false })
        ctx.heavy_attack(self, 2.0)
        if ctx.liberation_available(self) then
          ctx.click_liberation(self)
        end
        break
      end
      ctx.click_attack(1, 100)
      ctx.sleep(90)
    end
    ctx.click_echo(self, { time_out = 0 })
    ctx.switch_next_char(self)
  end,
}

-- ==================== 珂莱塔 Carlotta.py ====================
LOGIC.carlotta = {
  do_perform = function(self, ctx)
    local bullet = 0
    if self.has_intro then
      bullet = 1
      ctx.continues_normal_attack(self, 1.3)
    end
    if ctx.heavy_click_forte(self) then
      ctx.switch_next_char(self)
      return
    end
    if ctx.liberation_available(self) and not ctx.need_fast_perform(self) then
      local r_start = ctx.now()
      while ctx.liberation_available(self) and (ctx.now() - r_start) < 6.0 do
        if ctx.is_done() then
          break
        end
        ctx.click_liberation(self)
      end
      ctx.click_echo(self)
      ctx.switch_next_char(self)
      return
    end
    if ctx.resonance_available(self) then
      if bullet == 0 then
        ctx.heavy_attack(self, 0.6)
      end
      if ctx.click_resonance(self, { send_click = true }) then
        ctx.switch_next_char(self)
        return
      end
    end
    if ctx.click_echo(self, { time_out = 0 }) then
      ctx.switch_next_char(self)
      return
    end
    ctx.continues_normal_attack(self, 0.31)
    ctx.switch_next_char(self)
  end,
}

-- ==================== 安可 Encore.py ====================
LOGIC.encore = {
  reset_state = function(self)
    base_reset(self)
    self.last_heavy = 0
    self.liberation_time = 0
    self.last_resonance = 0
  end,
  get_switch_priority = function(self, ctx, current_char, has_intro, target_low_con)
    if self.last_heavy > 0 and ctx.elapsed_freeze(self.last_heavy, true) < 4.6 then
      return P.NO
    end
    local in_lib = self.liberation_time > 0 and ctx.elapsed_freeze(self.liberation_time) < 9.5
    local can_e2 = self.last_resonance > 0 and ctx.elapsed_freeze(self.last_resonance, true) < 2.0
    if in_lib or can_e2 then
      return P.MUST
    end
    return base_switch_priority(self, ctx, current_char, has_intro, target_low_con)
  end,
  do_perform = function(self, ctx)
    local function run_n4()
      local clicked = ctx.click_resonance(self, { send_click = true })
      local dur = clicked and 2.7 or 2.4
      if self.liberation_time > 0 and ctx.elapsed_freeze(self.liberation_time) < 6.0 then
        ctx.continues_normal_attack(self, dur)
      elseif ctx.is_forte_full(self) then
        ctx.heavy_attack(self, 0.7)
        self.last_heavy = ctx.now()
      else
        ctx.click_resonance(self, { send_click = true })
      end
    end
    if self.has_intro then
      local elapsed = self.liberation_time > 0 and ctx.elapsed_freeze(self.liberation_time) or 99
      if elapsed > 6.0 and elapsed < 10.0 and ctx.is_forte_full(self) then
        ctx.heavy_attack(self, 1.2)
        ctx.sleep(100)
        self.last_heavy = ctx.now()
        ctx.switch_next_char(self)
        return
      end
      ctx.wait_down(self, true)
    end
    if self.liberation_time > 0 and ctx.elapsed_freeze(self.liberation_time) < 9.5 then
      run_n4()
      ctx.switch_next_char(self)
      return
    end
    if ctx.click_resonance(self, { send_click = true }) then
      if not (self.last_resonance > 0 and ctx.elapsed_freeze(self.last_resonance, true) < 4.0) then
        self.last_resonance = ctx.now()
        ctx.switch_next_char(self)
        return
      end
    end
    if not ctx.need_fast_perform(self) and not ctx.is_open_world and ctx.click_liberation(self, { wait_if_cd_ready = 0.4 }) then
      self.liberation_time = ctx.now()
      run_n4()
      ctx.switch_next_char(self)
      return
    end
    if ctx.echo_available(self) then
      ctx.click_echo(self, { time_out = 0 })
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 吟霖 Yinlin.py ====================
LOGIC.yinlin = {
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.sleep(400)
    end
    local liberated = ctx.click_liberation(self)
    if ctx.is_forte_full(self) then
      if not self.has_intro and not liberated then
        ctx.click_attack(1, 80)
      end
      ctx.heavy_attack(self, 0.7)
      ctx.sleep(400)
    elseif ctx.click_resonance(self, { send_click = false }) then
      ctx.sleep(100)
    elseif ctx.echo_available(self) then
      ctx.click_echo(self, { time_out = 0 })
    else
      ctx.heavy_attack(self, 0.65)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 坎特蕾拉 Cantarella.py ====================
LOGIC.cantarella = {
  reset_state = function(self)
    base_reset(self)
    self.last_heavy = -1
  end,
  get_switch_priority = function(self, ctx, current_char, has_intro, target_low_con)
    if has_intro and current_char and (current_char.id == "roccia" or current_char.id == "sanhua") then
      return P.MUST
    end
    return base_switch_priority(self, ctx, current_char, has_intro, target_low_con)
  end,
  on_combat_end = function(self, ctx, chars)
    ctx.switch_other_char(self, chars)
  end,
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.2)
    end
    ctx.click_liberation(self)
    if ctx.is_forte_full(self) then
      ctx.click_resonance(self, { send_click = true })
      if ctx.heavy_click_forte(self) then
        self.last_heavy = ctx.now()
      end
    elseif not ctx.click_echo(self, { time_out = 0 }) then
      ctx.click_resonance(self, { send_click = true })
      ctx.continues_normal_attack(self, 0.4)
    end
    ctx.click_echo(self, { time_out = 0 })
    ctx.switch_next_char(self)
  end,
}

-- ==================== 白芷 Baizhi.py ====================
LOGIC.baizhi = {
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.2, { click_resonance_if_ready_and_return = true })
    end
    ctx.click_liberation(self, { con_less_than = 1.0 })
    ctx.click_resonance(self, { send_click = true })
    ctx.click_echo(self, { time_out = 0 })
    ctx.switch_next_char(self)
  end,
}

-- ==================== 莫特斐 Mortefi.py ====================
LOGIC.mortefi = {
  do_perform = function(self, ctx)
    ctx.wait_down(self, true)
    local liberated = ctx.click_liberation(self)
    ctx.click_resonance(self, { send_click = true })
    ctx.click_echo(self, { time_out = 0 })
    if not liberated then
      ctx.click_liberation(self, { wait_if_cd_ready = 1.0 })
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 长离 Changli.py ====================
LOGIC.changli = {
  reset_state = function(self)
    base_reset(self)
    self.enhanced_normal = false
  end,
  get_switch_priority = function(self, ctx, current_char, has_intro, target_low_con)
    if has_intro and current_char and current_char.id == "brant" then
      return P.MUST
    end
    return base_switch_priority(self, ctx, current_char, has_intro, target_low_con)
  end,
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 0.3)
      self.enhanced_normal = true
    end
    if self.enhanced_normal then
      ctx.continues_normal_attack(self, 0.2)
      ctx.sleep(200)
      self.enhanced_normal = false
    end
    if ctx.is_forte_full(self) then
      ctx.heavy_click_forte(self)
      ctx.switch_next_char(self)
      return
    end
    if ctx.liberation_available(self) then
      if ctx.click_liberation(self) then
        ctx.heavy_attack(self, 0.7)
        ctx.switch_next_char(self)
        return
      end
    end
    if ctx.click_resonance(self, { send_click = false }) then
      self.enhanced_normal = true
      ctx.switch_next_char(self)
      return
    end
    if ctx.click_echo(self, { time_out = 0 }) then
      ctx.switch_next_char(self)
      return
    end
    ctx.continues_normal_attack(self, 0.2)
    ctx.switch_next_char(self)
  end,
}

-- ==================== 折枝 Zhezhi.py ====================
LOGIC.zhezhi = {
  reset_state = function(self)
    base_reset(self)
    self.resonance_blue = false
  end,
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.5)
    end
    ctx.click_liberation(self)
    if self.resonance_blue and ctx.resonance_available(self) then
      self.resonance_blue = false
      local start_t = ctx.now()
      while ctx.resonance_available(self) and (ctx.now() - start_t) < 2.8 do
        if ctx.is_done() or ctx.is_con_full(self) then
          break
        end
        ctx.send_resonance_key(self)
        ctx.heavy_attack(self, 0.22)
        ctx.jump()
        ctx.sleep(120)
      end
      ctx.switch_next_char(self)
      return
    elseif ctx.resonance_available(self) and ctx.is_forte_full(self) then
      ctx.click_resonance(self, { send_click = true })
      ctx.continues_normal_attack(self, 0.8)
      self.resonance_blue = true
      ctx.switch_next_char(self)
      return
    end
    if not ctx.click_echo(self, { time_out = 0 }) then
      ctx.continues_normal_attack(self, 0.2)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 心 Hsin.py ====================
LOGIC.hsin = {
  reset_state = function(self)
    base_reset(self)
    self.lib2_cast_this_turn = false
    self.finisher_start = nil
  end,
  do_perform = function(self, ctx)
    self.lib2_cast_this_turn = false
    self.finisher_start = nil
    local start_t = ctx.now()
    local duration = self.has_intro and 12.0 or 6.0
    while true do
      if ctx.is_done() then break end
      local phase_start = self.finisher_start or start_t
      local phase_dur = self.finisher_start and 18.0 or duration
      if ctx.elapsed_freeze(phase_start) >= phase_dur then
        break
      end
      if ctx.is_forte_full(self) then
        ctx.heavy_click_forte(self)
        if ctx.liberation_available(self) and ctx.click_liberation(self, { wait_if_cd_ready = 0 }) then
          self.lib2_cast_this_turn = true
          break
        end
      elseif ctx.resonance_available(self) and ctx.click_resonance(self, { send_click = true, time_out = 0 }) then
        -- 已放 E 继续循环
      elseif ctx.liberation_available(self) and ctx.click_liberation(self, { wait_if_cd_ready = 0 }) then
        if self.finisher_start == nil then
          self.finisher_start = ctx.now()
        else
          self.lib2_cast_this_turn = true
          break
        end
      elseif not ctx.click_echo(self, { time_out = 0 }) then
        ctx.click_attack(1, 100)
      end
      ctx.sleep(90)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 锁明 Suoming.py ====================
LOGIC.suoming = {
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 1.6)
    end
    local liberated = ctx.click_liberation(self, { wait_if_cd_ready = 1.0 })
    -- 副 C 定位默认把合奏/变奏让给主 C（free_intro=true）
    if liberated then
      ctx.click_echo(self, { time_out = 0 })
      ctx.switch_next_char(self, { free_intro = true })
      return
    end
    if self.has_intro then
      ctx.click_echo(self, { time_out = 0 })
      ctx.hold_skill(1800)
      ctx.click_echo(self, { time_out = 0 })
    else
      ctx.continues_normal_attack(self, 1.1)
    end
    ctx.switch_next_char(self)
  end,
}

-- ==================== 莉莉 Lily.py ====================
LOGIC.lily = {
  reset_state = function(self)
    base_reset(self)
    self.slumberland_start = 0
    self.slumberland_block = 50.0
  end,
  get_switch_priority = function(self, ctx, current_char, has_intro, target_low_con)
    local active = (self.slumberland_start or 0) > 0
      and ctx.elapsed_freeze(self.slumberland_start) < (self.slumberland_block or 50.0)
    if active and (not has_intro or ctx.elapsed_freeze(self.slumberland_start) < 25.0) then
      return P.NO
    end
    return base_switch_priority(self, ctx, current_char, has_intro, target_low_con)
  end,
  on_combat_end = function(self, ctx, chars)
    local active = (self.slumberland_start or 0) > 0
      and ctx.elapsed_freeze(self.slumberland_start) < (self.slumberland_block or 50.0)
    if active then
      ctx.switch_other_char(self, chars)
    end
  end,
  do_perform = function(self, ctx)
    if self.has_intro then
      ctx.continues_normal_attack(self, 0.8)
    end
    self.slumberland_start = 0
    ctx.click_echo(self, { time_out = 0 })
    -- 积攒回路（至多 10s）
    local bt = ctx.now()
    while ctx.elapsed_freeze(bt) < 10.0 do
      if ctx.is_done() or ctx.is_forte_full(self) then break end
      if not ctx.click_resonance(self, { send_click = false, time_out = 0.8 }) then
        ctx.click_attack(1, 100)
      end
      ctx.sleep(80)
    end
    if ctx.is_forte_full(self) then
      ctx.heavy_click_forte(self)
    end
    -- 若大招就绪先补至 0.8 协奏，否则补满 1.0 再切人
    local can_lib = ctx.liberation_available(self)
    local target_con = can_lib and 0.8 or 1.0
    local ct = ctx.now()
    while ctx.elapsed_freeze(ct) < 3.0 do
      if ctx.is_done() or ctx.get_current_con(self) >= target_con then break end
      if not ctx.click_resonance(self, { send_click = false, time_out = 0.8 }) then
        ctx.click_attack(1, 100)
      end
      ctx.sleep(80)
    end
    local liberated = ctx.click_liberation(self, { wait_if_cd_ready = 0, click_f = false })
    if liberated then
      self.slumberland_start = ctx.now()
      self.slumberland_block = 50.0
    elseif can_lib then
      local ct2 = ctx.now()
      while ctx.elapsed_freeze(ct2) < 2.5 do
        if ctx.is_done() or ctx.is_con_full(self) then break end
        ctx.click_attack(1, 100)
        ctx.sleep(80)
      end
    end
    ctx.switch_next_char(self)
  end,
}

-- 挂载全量剩余 42 名角色的 1:1 OK-WW 专属状态机（与上面 16 名核心角色合计 58 名）。
for _, mod_name in ipairs({
  "char_logic_batch1",
  "char_logic_batch2",
  "char_logic_batch3",
  "char_logic_batch4",
}) do
  local batch = require(mod_name)
  if type(batch) == "table" then
    for id, logic in pairs(batch) do
      LOGIC[id] = logic
    end
  end
end

function M.get(id)
  return LOGIC[id] or M.BASE
end

function M.reset_char(char_obj)
  base_reset(char_obj)
  local logic = M.get(char_obj and char_obj.id)
  if type(logic.reset_state) == "function" then
    logic.reset_state(char_obj)
  end
end

function M.switch_priority(char_obj, ctx, current_char, has_intro, target_low_con)
  local logic = M.get(char_obj and char_obj.id)
  if type(logic.get_switch_priority) == "function" then
    return logic.get_switch_priority(char_obj, ctx, current_char, has_intro, target_low_con)
  end
  return P.NORMAL
end

function M.perform(char_obj, ctx)
  local logic = M.get(char_obj and char_obj.id)
  local fn = logic.do_perform or base_do_perform
  fn(char_obj, ctx)
end

function M.on_combat_end(char_obj, ctx, chars)
  local logic = M.get(char_obj and char_obj.id)
  if type(logic.on_combat_end) == "function" then
    logic.on_combat_end(char_obj, ctx, chars)
  end
end

return M
