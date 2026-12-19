-- 鸣潮全 58 名角色 1:1 OK-WW 状态机统一调度入口。
-- 模块拆分：
--   char_logic_core1  : hsin / suoming / lily / camellya / carlotta / changli / zhezhi / jinhsi (8)
--   char_logic_core2  : verina / shorekeeper / encore / cantarella / sanhua / yinlin / baizhi / mortefi (8)
--   char_logic_batch1 : aalto / yangyang / yangyang_sp / suisui / taoqi / rover / jianxin / yuanwu / chixia / danjin / calcharo (11)
--   char_logic_batch2 : jiyan / lingyang / xiangliyao / youhu / roccia / phoebe / brant / zani / ciaccona / cartethyia / lupa (11)
--   char_logic_batch3 : phrolova / augusta / iuno / galbrena / qiuyuan / chisa / denia / buling / lynae / mornye (10)
--   char_logic_batch4 : aemeath / sigrika / luuk / hiyuki / lucilla / lucy / lumi / rebecca / qingxiao / jingran (10)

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

for _, mod_name in ipairs({
  "char_logic_core1",
  "char_logic_core2",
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

function M.skip_combat_check(char_obj, ctx)
  local logic = M.get(char_obj and char_obj.id)
  if type(logic.skip_combat_check) == "function" then
    return logic.skip_combat_check(char_obj, ctx) == true
  end
  return false
end

function M.should_check_f_on_switch(char_obj)
  if char_obj == nil then
    return true
  end
  if char_obj.check_f_on_switch ~= nil then
    return char_obj.check_f_on_switch == true
  end
  local logic = M.get(char_obj.id)
  if logic.check_f_on_switch ~= nil then
    return logic.check_f_on_switch == true
  end
  return not char_obj.is_healer
end

function M.wait_switch(char_obj, ctx)
  local logic = M.get(char_obj and char_obj.id)
  if type(logic.wait_switch) == "function" then
    return logic.wait_switch(char_obj, ctx)
  end
  return nil
end

function M.switch_out(char_obj, ctx)
  local logic = M.get(char_obj and char_obj.id)
  if type(logic.switch_out) == "function" then
    return logic.switch_out(char_obj, ctx)
  end
  return nil
end

function M.f_break(char_obj, ctx, check_f_on_switch, force)
  local logic = M.get(char_obj and char_obj.id)
  if type(logic.f_break) == "function" then
    return logic.f_break(char_obj, ctx, check_f_on_switch, force)
  end
  return nil
end

return M
