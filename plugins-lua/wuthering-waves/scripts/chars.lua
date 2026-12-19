-- 鸣潮角色专属战斗策略库（按角色定位与动作节奏编排，全部按键经 ctx.keys 映射，不硬编码键位）。

local M = {}

--- 规范化角色查询键：去空白/下划线/连字符并转小写，便于兼容英文类名、ID 与中文名。
local function normalize_key(name_or_id)
  if type(name_or_id) ~= "string" then
    return ""
  end
  local cleaned = name_or_id:gsub("[%s_%-]+", ""):lower()
  return cleaned
end

--- 执行一步动作并在动作前检查脱战/取消状态。
local function run_step(ctx, step)
  if ctx.is_done() then
    return false
  end

  local op = step.op
  if op == "skill" then
    ctx.cast_skill()
  elseif op == "hold_skill" then
    ctx.hold_skill(step.ms or 650)
  elseif op == "liberation" then
    ctx.cast_liberation()
  elseif op == "echo" then
    ctx.cast_echo()
  elseif op == "attack" then
    ctx.click_attack(step.times or 1, step.interval_ms or 180)
  elseif op == "heavy" then
    ctx.hold_attack(step.ms or 700)
  elseif op == "dodge" then
    ctx.dodge()
  elseif op == "jump" then
    if type(ctx.jump) == "function" then
      ctx.jump()
    else
      ctx.press(ctx.keys.jump, 120)
    end
  elseif op == "press" then
    ctx.press(ctx.keys[step.key] or step.key, step.wait_ms or 120)
  elseif op == "sleep" then
    ctx.sleep(step.ms or 150)
  end

  if ctx.is_done() then
    return false
  end
  if step.after_ms and step.after_ms > 0 then
    ctx.sleep(step.after_ms)
  end
  return not ctx.is_done()
end

--- 顺序执行步骤序列，任一步检测到脱战/取消立即中止返回 false。
local function run_sequence(ctx, steps)
  for i = 1, #steps do
    if not run_step(ctx, steps[i]) then
      return false
    end
  end
  return true
end

-- 角色策略定义列表（按定位分组：healer / sub_dps / main_dps / generic）。
local ROSTER = {
  -- ==================== 治疗 / 增伤 ====================
  {
    id = "verina",
    name = "维里奈",
    role = "healer",
    aliases = { "verina", "维里奈" },
    -- E -> Q -> R -> 跳跃空中普攻/重击攒协奏离场
    steps = {
      { op = "attack", times = 2, interval_ms = 160, after_ms = 80 },
      { op = "skill", after_ms = 260 },
      { op = "echo", after_ms = 260 },
      { op = "liberation", after_ms = 900 },
      { op = "heavy", ms = 650, after_ms = 120 },
      { op = "jump", after_ms = 80 },
      { op = "attack", times = 3, interval_ms = 170, after_ms = 120 },
    },
  },
  {
    id = "shorekeeper",
    name = "守岸人",
    role = "healer",
    aliases = { "shorekeeper", "守岸人" },
    -- E -> 普攻攒回路 -> R -> Q -> 重击离场
    steps = {
      { op = "skill", after_ms = 320 },
      { op = "attack", times = 4, interval_ms = 190, after_ms = 120 },
      { op = "liberation", after_ms = 1000 },
      { op = "echo", after_ms = 280 },
      { op = "heavy", ms = 750, after_ms = 180 },
    },
  },
  {
    id = "baizhi",
    name = "白芷",
    role = "healer",
    aliases = { "baizhi", "白芷" },
    -- 普攻 4 段攒念 -> E -> R -> Q -> 重击离场
    steps = {
      { op = "attack", times = 4, interval_ms = 200, after_ms = 100 },
      { op = "skill", after_ms = 360 },
      { op = "liberation", after_ms = 950 },
      { op = "echo", after_ms = 260 },
      { op = "heavy", ms = 650, after_ms = 150 },
    },
  },
  {
    id = "brant",
    name = "布兰特",
    role = "healer",
    aliases = { "brant", "布兰特" },
    -- E 起跳 -> 空中普攻连段 -> R -> 长按重击锚击 -> Q
    steps = {
      { op = "skill", after_ms = 280 },
      { op = "attack", times = 4, interval_ms = 170, after_ms = 120 },
      { op = "liberation", after_ms = 950 },
      { op = "attack", times = 3, interval_ms = 170, after_ms = 100 },
      { op = "heavy", ms = 800, after_ms = 200 },
      { op = "echo", after_ms = 240 },
    },
  },
  {
    id = "cantarella",
    name = "坎特蕾拉",
    role = "healer",
    aliases = { "cantarella", "坎特蕾拉" },
    -- E -> R -> 重击入蜃境 -> 普攻连段 -> 强化 E -> Q
    steps = {
      { op = "skill", after_ms = 300 },
      { op = "liberation", after_ms = 950 },
      { op = "heavy", ms = 750, after_ms = 180 },
      { op = "attack", times = 4, interval_ms = 170, after_ms = 120 },
      { op = "skill", after_ms = 350 },
      { op = "echo", after_ms = 240 },
    },
  },

  -- ==================== 副 C / 速切增伤 ====================
  {
    id = "sanhua",
    name = "散华",
    role = "sub_dps",
    aliases = { "sanhua", "散华" },
    -- E -> R -> 长按重击引爆冰棱 -> Q 离场
    steps = {
      { op = "skill", after_ms = 240 },
      { op = "liberation", after_ms = 850 },
      { op = "heavy", ms = 850, after_ms = 260 },
      { op = "echo", after_ms = 220 },
    },
  },
  {
    id = "yinlin",
    name = "吟霖",
    role = "sub_dps",
    aliases = { "yinlin", "吟霖" },
    -- R -> E 两段 -> 普攻 -> 重击千面魅影 -> Q
    steps = {
      { op = "liberation", after_ms = 950 },
      { op = "skill", after_ms = 260 },
      { op = "attack", times = 2, interval_ms = 180, after_ms = 100 },
      { op = "skill", after_ms = 280 },
      { op = "heavy", ms = 800, after_ms = 240 },
      { op = "echo", after_ms = 220 },
    },
  },
  {
    id = "zhezhi",
    name = "折枝",
    role = "sub_dps",
    aliases = { "zhezhi", "折枝" },
    -- E -> R -> 普攻攒灵 -> 连续强化 E 折跃 -> Q
    steps = {
      { op = "attack", times = 3, interval_ms = 170, after_ms = 100 },
      { op = "liberation", after_ms = 950 },
      { op = "skill", after_ms = 280 },
      { op = "attack", times = 2, interval_ms = 160, after_ms = 80 },
      { op = "skill", after_ms = 260 },
      { op = "skill", after_ms = 260 },
      { op = "skill", after_ms = 280 },
      { op = "echo", after_ms = 220 },
    },
  },
  {
    id = "mortefi",
    name = "莫特斐",
    role = "sub_dps",
    aliases = { "mortefi", "莫特斐" },
    -- E -> 普攻攒怒 -> R -> 强化 E -> Q 离场
    steps = {
      { op = "skill", after_ms = 260 },
      { op = "attack", times = 4, interval_ms = 160, after_ms = 100 },
      { op = "liberation", after_ms = 900 },
      { op = "skill", after_ms = 280 },
      { op = "echo", after_ms = 220 },
    },
  },
  {
    id = "roccia",
    name = "洛可可",
    role = "sub_dps",
    aliases = { "roccia", "洛可可" },
    -- E 聚怪升空 -> 连续下落重击 3 段 -> R -> Q
    steps = {
      { op = "skill", after_ms = 320 },
      { op = "attack", times = 3, interval_ms = 360, after_ms = 160 },
      { op = "liberation", after_ms = 950 },
      { op = "echo", after_ms = 240 },
    },
  },
  {
    id = "phoebe",
    name = "菲比",
    role = "sub_dps",
    aliases = { "phoebe", "菲比" },
    -- 长按 E 切换/施放 -> R -> 普攻接重击循环 -> Q
    steps = {
      { op = "hold_skill", ms = 700, after_ms = 240 },
      { op = "liberation", after_ms = 950 },
      { op = "attack", times = 3, interval_ms = 180, after_ms = 80 },
      { op = "heavy", ms = 700, after_ms = 180 },
      { op = "attack", times = 3, interval_ms = 180, after_ms = 80 },
      { op = "heavy", ms = 700, after_ms = 180 },
      { op = "echo", after_ms = 220 },
    },
  },

  -- ==================== 主 C ====================
  {
    id = "encore",
    name = "安可",
    role = "main_dps",
    aliases = { "encore", "安可" },
    -- R -> E -> 普攻循环 -> E 二段 -> 长按重击
    steps = {
      { op = "liberation", after_ms = 900 },
      { op = "skill", after_ms = 240 },
      { op = "attack", times = 4, interval_ms = 180, after_ms = 100 },
      { op = "skill", after_ms = 260 },
      { op = "attack", times = 4, interval_ms = 180, after_ms = 100 },
      { op = "heavy", ms = 900, after_ms = 200 },
      { op = "echo", after_ms = 220 },
    },
  },
  {
    id = "jinhsi",
    name = "今汐",
    role = "main_dps",
    aliases = { "jinhsi", "今汐" },
    -- E 升空 -> 强化普攻 4 段 -> 喷射 E -> R -> Q
    steps = {
      { op = "skill", after_ms = 320 },
      { op = "skill", after_ms = 300 },
      { op = "attack", times = 4, interval_ms = 220, after_ms = 160 },
      { op = "skill", after_ms = 650 },
      { op = "liberation", after_ms = 1000 },
      { op = "echo", after_ms = 240 },
    },
  },
  {
    id = "jiyan",
    name = "忌炎",
    role = "main_dps",
    aliases = { "jiyan", "忌炎" },
    -- Q -> R -> 长按重击破阵循环 + 穿插 E
    steps = {
      { op = "echo", after_ms = 260 },
      { op = "liberation", after_ms = 950 },
      { op = "heavy", ms = 1400, after_ms = 140 },
      { op = "skill", after_ms = 260 },
      { op = "heavy", ms = 1400, after_ms = 140 },
      { op = "skill", after_ms = 260 },
      { op = "heavy", ms = 1000, after_ms = 160 },
    },
  },
  {
    id = "camellya",
    name = "椿",
    role = "main_dps",
    aliases = { "camellya", "椿" },
    -- E 切换形态 -> 长按普攻旋转 -> R -> 强化 E -> Q
    steps = {
      { op = "skill", after_ms = 260 },
      { op = "heavy", ms = 1800, after_ms = 160 },
      { op = "liberation", after_ms = 950 },
      { op = "skill", after_ms = 420 },
      { op = "heavy", ms = 1500, after_ms = 160 },
      { op = "echo", after_ms = 240 },
    },
  },
  {
    id = "carlotta",
    name = "珂莱塔",
    role = "main_dps",
    aliases = { "carlotta", "珂莱塔" },
    -- E 两段 -> 重击 -> R 四连射 -> Q
    steps = {
      { op = "skill", after_ms = 260 },
      { op = "skill", after_ms = 320 },
      { op = "heavy", ms = 750, after_ms = 200 },
      { op = "liberation", after_ms = 950 },
      { op = "attack", times = 4, interval_ms = 380, after_ms = 140 },
      { op = "liberation", after_ms = 950 },
      { op = "echo", after_ms = 240 },
    },
  },
  {
    id = "changli",
    name = "长离",
    role = "main_dps",
    aliases = { "changli", "长离" },
    -- E -> 强化普攻 -> R -> 重击焚身以火 -> Q
    steps = {
      { op = "skill", after_ms = 280 },
      { op = "attack", times = 2, interval_ms = 200, after_ms = 140 },
      { op = "skill", after_ms = 280 },
      { op = "attack", times = 2, interval_ms = 200, after_ms = 140 },
      { op = "liberation", after_ms = 950 },
      { op = "heavy", ms = 850, after_ms = 240 },
      { op = "echo", after_ms = 220 },
    },
  },
  {
    id = "xiangliyao",
    name = "相里要",
    role = "main_dps",
    aliases = { "xiangliyao", "xiangli_yao", "相里要" },
    -- R -> E -> 普攻 3 段 -> 强化 E -> 普攻 -> 强化 E -> Q
    steps = {
      { op = "liberation", after_ms = 950 },
      { op = "skill", after_ms = 280 },
      { op = "attack", times = 3, interval_ms = 180, after_ms = 100 },
      { op = "skill", after_ms = 360 },
      { op = "attack", times = 3, interval_ms = 180, after_ms = 100 },
      { op = "skill", after_ms = 360 },
      { op = "echo", after_ms = 240 },
    },
  },
  {
    id = "zani",
    name = "赞妮",
    role = "main_dps",
    aliases = { "zani", "赞妮" },
    -- E 积攒焰光 -> R 解放 -> 强化普攻/重击连段 -> 二段 R 终结 -> Q
    steps = {
      { op = "skill", after_ms = 320 },
      { op = "attack", times = 3, interval_ms = 180, after_ms = 100 },
      { op = "liberation", after_ms = 1000 },
      { op = "attack", times = 4, interval_ms = 200, after_ms = 120 },
      { op = "heavy", ms = 750, after_ms = 160 },
      { op = "attack", times = 3, interval_ms = 200, after_ms = 120 },
      { op = "liberation", after_ms = 950 },
      { op = "echo", after_ms = 240 },
    },
  },
  {
    id = "cartethyia",
    name = "卡提希娅",
    role = "main_dps",
    aliases = { "cartethyia", "卡提希娅" },
    -- E -> 普攻积攒剑影 -> R 切形态 -> 强化连段与重击 -> 二段 R -> Q
    steps = {
      { op = "skill", after_ms = 280 },
      { op = "attack", times = 3, interval_ms = 180, after_ms = 100 },
      { op = "heavy", ms = 700, after_ms = 160 },
      { op = "liberation", after_ms = 1000 },
      { op = "skill", after_ms = 300 },
      { op = "attack", times = 4, interval_ms = 180, after_ms = 120 },
      { op = "liberation", after_ms = 950 },
      { op = "echo", after_ms = 240 },
    },
  },
  {
    id = "rover",
    name = "漂泊者",
    role = "main_dps",
    aliases = { "rover", "漂泊者", "主角" },
    -- E -> R -> 普攻连段 -> 重击强化 -> E -> Q
    steps = {
      { op = "skill", after_ms = 280 },
      { op = "liberation", after_ms = 950 },
      { op = "attack", times = 4, interval_ms = 170, after_ms = 100 },
      { op = "heavy", ms = 750, after_ms = 180 },
      { op = "skill", after_ms = 300 },
      { op = "echo", after_ms = 240 },
    },
  },

  -- ==================== 通用兜底 ====================
  {
    id = "generic",
    name = "通用角色",
    role = "generic",
    aliases = { "generic", "default", "通用", "通用角色" },
    -- Q -> R -> E -> 普攻 4 段 -> 重击
    steps = {
      { op = "echo", after_ms = 240 },
      { op = "liberation", after_ms = 900 },
      { op = "skill", after_ms = 280 },
      { op = "attack", times = 4, interval_ms = 180, after_ms = 100 },
      { op = "heavy", ms = 700, after_ms = 160 },
    },
  },
}

-- 补齐 char_db 中其余角色至 ROSTER，确保全 58 名角色 + generic 与名册完全同步。
local char_db = require("char_db")
local DEFAULT_STEPS_BY_ROLE = {
  healer = {
    { op = "skill", after_ms = 260 },
    { op = "echo", after_ms = 240 },
    { op = "liberation", after_ms = 900 },
    { op = "attack", times = 3, interval_ms = 170, after_ms = 120 },
  },
  sub_dps = {
    { op = "skill", after_ms = 260 },
    { op = "liberation", after_ms = 900 },
    { op = "attack", times = 3, interval_ms = 170, after_ms = 100 },
    { op = "heavy", ms = 650, after_ms = 140 },
    { op = "echo", after_ms = 240 },
  },
  main_dps = {
    { op = "echo", after_ms = 240 },
    { op = "liberation", after_ms = 900 },
    { op = "skill", after_ms = 280 },
    { op = "attack", times = 4, interval_ms = 180, after_ms = 100 },
    { op = "heavy", ms = 700, after_ms = 160 },
  },
}

-- 构建快速查找索引（支持 ID 与中文名）。
local BY_KEY = {}
local GENERIC_PROFILE = nil
for _, entry in ipairs(ROSTER) do
  BY_KEY[normalize_key(entry.id)] = entry
  BY_KEY[normalize_key(entry.name)] = entry
  if type(entry.aliases) == "table" then
    for _, alias in ipairs(entry.aliases) do
      BY_KEY[normalize_key(alias)] = entry
    end
  end
  if entry.id == "generic" then
    GENERIC_PROFILE = entry
  end
end

for _, db_entry in ipairs(char_db.ENTRIES) do
  if BY_KEY[normalize_key(db_entry.id)] == nil then
    local role = (db_entry.char_type == char_db.CHAR_TYPE.HEALER and "healer")
      or (db_entry.char_type == char_db.CHAR_TYPE.SUB_DPS and "sub_dps")
      or "main_dps"
    local synthesized = {
      id = db_entry.id,
      name = db_entry.name,
      role = role,
      aliases = { db_entry.id, db_entry.name, db_entry.canonical_template },
      steps = DEFAULT_STEPS_BY_ROLE[role] or DEFAULT_STEPS_BY_ROLE.main_dps,
    }
    ROSTER[#ROSTER + 1] = synthesized
    BY_KEY[normalize_key(synthesized.id)] = synthesized
    BY_KEY[normalize_key(synthesized.name)] = synthesized
    if db_entry.canonical_template then
      BY_KEY[normalize_key(db_entry.canonical_template)] = synthesized
    end
  end
end

--- 返回支持的角色列表：{ { id, name, role }, ... }。
function M.list()
  local out = {}
  for i = 1, #ROSTER do
    local e = ROSTER[i]
    out[i] = {
      id = e.id,
      name = e.name,
      role = e.role,
    }
  end
  return out
end

--- 按英文 ID 或中文名查询角色策略定义，未命中返回 nil。
function M.get(name_or_id)
  local key = normalize_key(name_or_id)
  if key == "" then
    return nil
  end
  return BY_KEY[key]
end

--- 执行指定角色的一轮场上策略；未识别角色自动回退 generic。
-- 返回 true 表示本轮正常完成，false 表示中途因脱战/取消提前结束。
function M.execute_turn(char_id, ctx)
  if type(ctx) ~= "table" then
    error("chars.execute_turn 缺少有效的战斗上下文 ctx")
  end
  if ctx.is_done() then
    return false
  end

  local profile = M.get(char_id) or GENERIC_PROFILE
  if om and om.task and om.task.log then
    om.task.log("debug", string.format("执行角色策略：%s（%s）", profile.name, profile.id))
  end

  return run_sequence(ctx, profile.steps)
end

local char_logic = require("char_logic")

--- 获取角色对应的 OK-WW 状态机实现（无专属实现时返回 BaseChar 默认实现）。
function M.get_logic(name_or_id)
  local profile = M.get(name_or_id)
  return char_logic.get(profile and profile.id or name_or_id)
end

--- 执行 OK-WW 状态机的一轮完整动作（含切人）。
function M.perform(char_obj, ctx)
  return char_logic.perform(char_obj, ctx)
end

return M
