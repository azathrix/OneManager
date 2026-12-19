-- 鸣潮全角色元数据与战斗颜色常量（1:1 参考 OK-WW CharFactory.py / BaseCombatTask.py / BaseChar.py）。

local M = {}

M.ELEMENTS = {
  SPECTRO = 1,
  ELECTRIC = 2,
  FIRE = 3,
  ICE = 4,
  WIND = 5,
  HAVOC = 6,
}

M.CHAR_TYPE = {
  MAIN_DPS = "MainDps",
  SUB_DPS = "SubDps",
  HEALER = "Healer",
}

M.SWITCH_PRIORITY = {
  NO = 0,
  LOW = 100,
  NORMAL = 200,
  HIGH = 300,
  MUST = 400,
}

M.DEFAULT_BUFF_TIME = {
  MainDps = 14,
  SubDps = 14,
  Healer = 28,
}

M.MAX_SUPPORT_CHAIN_WITHOUT_INTRO = 1
M.HEALER_FULL_CON_SWITCH_LOCKOUT = 16.0

-- 协奏能量环 6 种属性 RGB 区间（用于自动识别 ring_index，1:1 对应 OK-WW con_colors）。
M.CON_COLORS = {
  { r = { 205, 235 }, g = { 190, 222 }, b = { 90, 130 } },  -- 1: SPECTRO (衍射/金黄)
  { r = { 150, 190 }, g = { 95, 140 },  b = { 210, 249 } }, -- 2: ELECTRIC (导电/紫)
  { r = { 200, 230 }, g = { 100, 130 }, b = { 75, 105 } },  -- 3: FIRE (热熔/红橙)
  { r = { 60, 95 },   g = { 150, 180 }, b = { 210, 245 } }, -- 4: ICE (冷凝/冰蓝)
  { r = { 70, 110 },  g = { 215, 250 }, b = { 155, 190 } }, -- 5: WIND (气动/青绿)
  { r = { 190, 220 }, g = { 65, 105 },  b = { 145, 175 } }, -- 6: HAVOC (湮灭/玫紫)
}

-- 对应 OpenCV HSV 色相（0..179），由 CON_COLORS 区间中点计算得出。
M.CON_HUES = { 26, 134, 6, 102, 77, 161 }

-- 协奏圆环角度覆盖率参数（1:1 对应 OK-WW BaseCombatTask.py 常量）。
M.CON_RING_OPTS = {
  inner_ratio = 0.35119,
  outer_ratio = 0.42261,
  bins = 72,
  hue_tolerance = 8,
  min_saturation = 100,
  min_value = 170,
  min_pixels_per_bin = 3,
  bridge_single_gap = true,
}

-- OK-WW text_white_color（允许 WGC 色彩转换与抗锯齿轻微波动）
M.TEXT_WHITE_COLOR = { r = { 235, 255 }, g = { 235, 255 }, b = { 235, 255 } }
M.FORTE_WHITE_COLOR = { r = { 244, 255 }, g = { 246, 255 }, b = { 250, 255 } }
-- CD 数字预处理掩码：正常纯白 vs 冷却压暗半透明白（参考 OK-WW _cd_ocr_text）。
M.CD_WHITE_MASK = { r = { 220, 255 }, g = { 220, 255 }, b = { 220, 255 } }
M.CD_DIM_MASK = { r = { 115, 195 }, g = { 115, 195 }, b = { 115, 195 } }

local E = M.ELEMENTS
local T = M.CHAR_TYPE

-- 完整 58 角色元数据表（覆盖 68 张头像模板，1:1 对应 OK-WW CharFactory.py）。
local ENTRIES = {
  { id = "aalto", name = "秋水", char_type = T.SUB_DPS, ring_index = E.WIND, templates = { "char_aalto" } },
  { id = "yangyang", name = "秧秧", char_type = T.SUB_DPS, ring_index = E.WIND, templates = { "char_yangyang" } },
  { id = "yangyang_sp", name = "秧秧·玄翎", char_type = T.MAIN_DPS, ring_index = E.HAVOC, templates = { "yangyang_sp" } },
  { id = "yinlin", name = "吟霖", char_type = T.SUB_DPS, ring_index = E.ELECTRIC, templates = { "char_yinlin" } },
  { id = "verina", name = "维里奈", char_type = T.HEALER, ring_index = E.SPECTRO, templates = { "char_verina" } },
  { id = "shorekeeper", name = "守岸人", char_type = T.HEALER, ring_index = E.SPECTRO, templates = { "char_shorekeeper" } },
  { id = "suisui", name = "穗穗", char_type = T.HEALER, ring_index = -1, templates = { "char_suisui" } },
  { id = "taoqi", name = "桃祈", char_type = T.HEALER, ring_index = E.HAVOC, templates = { "char_taoqi" } },
  { id = "rover", name = "漂泊者", char_type = T.MAIN_DPS, ring_index = -1, templates = { "char_rover", "char_rover_male" } },
  { id = "encore", name = "安可", char_type = T.MAIN_DPS, ring_index = E.FIRE, templates = { "char_encore" } },
  { id = "jianxin", name = "鉴心", char_type = T.HEALER, ring_index = E.WIND, templates = { "char_jianxin" } },
  { id = "sanhua", name = "散华", char_type = T.SUB_DPS, ring_index = E.ICE, templates = { "char_sanhua", "char_sanhua2" } },
  { id = "jinhsi", name = "今汐", char_type = T.MAIN_DPS, ring_index = E.SPECTRO, templates = { "char_jinhsi", "char_jinhsi2" } },
  { id = "yuanwu", name = "渊武", char_type = T.SUB_DPS, ring_index = E.ELECTRIC, templates = { "char_yuanwu" } },
  { id = "changli", name = "长离", char_type = T.MAIN_DPS, ring_index = E.FIRE, templates = { "chang_changli", "char_changli2" } },
  { id = "chixia", name = "炽霞", char_type = T.MAIN_DPS, ring_index = E.FIRE, templates = { "char_chixia" } },
  { id = "danjin", name = "丹瑾", char_type = T.SUB_DPS, ring_index = E.HAVOC, templates = { "char_danjin" } },
  { id = "baizhi", name = "白芷", char_type = T.HEALER, ring_index = E.ICE, templates = { "char_baizhi" } },
  { id = "calcharo", name = "卡卡罗", char_type = T.MAIN_DPS, ring_index = E.ELECTRIC, templates = { "char_calcharo" } },
  { id = "jiyan", name = "忌炎", char_type = T.MAIN_DPS, ring_index = E.WIND, templates = { "char_jiyan" } },
  { id = "lingyang", name = "凌阳", char_type = T.MAIN_DPS, ring_index = E.ICE, templates = { "char_lingyang" } },
  { id = "mortefi", name = "莫特斐", char_type = T.SUB_DPS, ring_index = E.FIRE, templates = { "char_mortefi" } },
  { id = "zhezhi", name = "折枝", char_type = T.SUB_DPS, ring_index = E.ICE, templates = { "char_zhezhi" } },
  { id = "xiangliyao", name = "相里要", char_type = T.MAIN_DPS, ring_index = E.ELECTRIC, templates = { "char_xiangliyao" } },
  { id = "camellya", name = "椿", char_type = T.MAIN_DPS, ring_index = E.HAVOC, templates = { "char_camellya" } },
  { id = "youhu", name = "釉瑚", char_type = T.HEALER, ring_index = E.ICE, templates = { "char_youhu" } },
  { id = "carlotta", name = "珂莱塔", char_type = T.MAIN_DPS, ring_index = E.ICE, templates = { "char_carlotta", "char_carlotta2" } },
  { id = "roccia", name = "洛可可", char_type = T.SUB_DPS, ring_index = E.HAVOC, templates = { "char_roccia" } },
  { id = "phoebe", name = "菲比", char_type = T.SUB_DPS, ring_index = E.SPECTRO, templates = { "char_phoebe" } },
  { id = "brant", name = "布兰特", char_type = T.HEALER, ring_index = E.FIRE, templates = { "char_brant" } },
  { id = "cantarella", name = "坎特蕾拉", char_type = T.HEALER, ring_index = E.HAVOC, templates = { "char_cantarella" } },
  { id = "zani", name = "赞妮", char_type = T.MAIN_DPS, ring_index = E.SPECTRO, templates = { "char_zani", "char_zani2" } },
  { id = "ciaccona", name = "夏空", char_type = T.SUB_DPS, ring_index = E.WIND, templates = { "char_ciaccona" } },
  { id = "cartethyia", name = "卡提希娅", char_type = T.MAIN_DPS, ring_index = E.WIND, templates = { "char_cartethyia" } },
  { id = "lupa", name = "露帕", char_type = T.SUB_DPS, ring_index = E.FIRE, templates = { "char_lupa" } },
  { id = "phrolova", name = "弗洛洛", char_type = T.MAIN_DPS, ring_index = E.HAVOC, templates = { "char_phrolova" } },
  { id = "augusta", name = "奥古斯塔", char_type = T.MAIN_DPS, ring_index = E.ELECTRIC, templates = { "augusta" } },
  { id = "iuno", name = "尤诺", char_type = T.SUB_DPS, ring_index = E.WIND, templates = { "char_iuno" } },
  { id = "galbrena", name = "嘉贝莉娜", char_type = T.MAIN_DPS, ring_index = E.FIRE, templates = { "char_galbrena" } },
  { id = "qiuyuan", name = "仇远", char_type = T.SUB_DPS, ring_index = E.WIND, templates = { "char_chouyuan" } },
  { id = "chisa", name = "千咲", char_type = T.HEALER, ring_index = E.HAVOC, buff_time = 20, templates = { "char_chisa", "char_chisa2" } },
  { id = "denia", name = "德妮娅", char_type = T.SUB_DPS, ring_index = E.FIRE, buff_time = 14, templates = { "char_denia" } },
  { id = "buling", name = "卜灵", char_type = T.HEALER, ring_index = E.ELECTRIC, templates = { "char_douling" } },
  { id = "lynae", name = "琳奈", char_type = T.SUB_DPS, ring_index = E.SPECTRO, templates = { "char_linnai", "char_linnai2" } },
  { id = "mornye", name = "莫宁", char_type = T.HEALER, ring_index = E.FIRE, templates = { "char_moning", "char_moning_new" } },
  { id = "aemeath", name = "艾米丝", char_type = T.MAIN_DPS, ring_index = E.FIRE, templates = { "char_aemeath" } },
  { id = "sigrika", name = "西格莉卡", char_type = T.MAIN_DPS, ring_index = E.WIND, templates = { "char_xigelika" } },
  { id = "luuk", name = "卢赫西", char_type = T.MAIN_DPS, ring_index = E.SPECTRO, templates = { "char_luhesi" } },
  { id = "hiyuki", name = "绯雪", char_type = T.MAIN_DPS, ring_index = E.ICE, templates = { "char_hiyuki", "char_hiyuki2" } },
  { id = "lucilla", name = "露西拉", char_type = T.SUB_DPS, ring_index = E.ICE, target_box_short_combat_check = true, templates = { "char_lucilla" } },
  { id = "lucy", name = "露西", char_type = T.MAIN_DPS, ring_index = E.SPECTRO, templates = { "char_lucy" } },
  { id = "lumi", name = "灯灯", char_type = T.SUB_DPS, ring_index = E.ELECTRIC, templates = { "char_lumi" } },
  { id = "rebecca", name = "瑞贝卡", char_type = T.SUB_DPS, ring_index = E.ELECTRIC, templates = { "char_rebecca" } },
  { id = "qingxiao", name = "青宵", char_type = T.MAIN_DPS, ring_index = E.WIND, templates = { "char_qingxiao" } },
  { id = "jingran", name = "景然", char_type = T.MAIN_DPS, ring_index = E.FIRE, templates = { "char_jingran" } },
  { id = "hsin", name = "心", char_type = T.MAIN_DPS, ring_index = E.ELECTRIC, templates = { "char_hsin" } },
  { id = "suoming", name = "锁明", char_type = T.SUB_DPS, ring_index = E.ELECTRIC, buff_time = 8, templates = { "char_suoming" } },
  { id = "lily", name = "莉莉", char_type = T.HEALER, ring_index = E.SPECTRO, buff_time = 30, templates = { "char_lily" } },
}

local BY_ID = {}
local BY_TEMPLATE = {}
local ALL_TEMPLATES = {}

for _, raw in ipairs(ENTRIES) do
  local entry = {
    id = raw.id,
    name = raw.name,
    char_type = raw.char_type or T.MAIN_DPS,
    ring_index = raw.ring_index or -1,
    buff_time = raw.buff_time or M.DEFAULT_BUFF_TIME[raw.char_type or T.MAIN_DPS] or 14,
    target_box_short_combat_check = raw.target_box_short_combat_check == true,
    templates = raw.templates or {},
    canonical_template = (raw.templates and raw.templates[1]) or raw.id,
  }
  BY_ID[entry.id] = entry
  for _, tpl in ipairs(entry.templates) do
    BY_TEMPLATE[tpl] = entry
    ALL_TEMPLATES[#ALL_TEMPLATES + 1] = tpl
  end
end

M.ENTRIES = ENTRIES
M.BY_ID = BY_ID
M.BY_TEMPLATE = BY_TEMPLATE
M.ALL_TEMPLATES = ALL_TEMPLATES

function M.get_by_id(id)
  if type(id) ~= "string" then
    return nil
  end
  local norm = id:gsub("[%s_%-]+", ""):lower()
  if BY_ID[id] ~= nil then
    return BY_ID[id]
  end
  if BY_TEMPLATE[id:lower()] ~= nil then
    return BY_TEMPLATE[id:lower()]
  end
  for k, entry in pairs(BY_ID) do
    if k:gsub("[%s_%-]+", ""):lower() == norm or entry.name == id then
      return entry
    end
  end
  return nil
end

function M.get_by_template(tpl_name)
  if type(tpl_name) ~= "string" then
    return nil
  end
  return BY_TEMPLATE[tpl_name:lower()]
end

return M
