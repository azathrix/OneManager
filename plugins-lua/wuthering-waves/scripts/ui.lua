-- 鸣潮画面识别、场景判定与活跃度解析辅助模块（对齐 OK-WW BaseWWTask / SkipBaseTask）。

local Labels = require("labels")
local pre = require("preprocess")

local M = {}

local WIDE_MODE_UI_SCALE = 0.75

-- 危险/消费/无关弹窗关键词，命中时阻止领奖点击以防误触。
local DANGER_KEYWORDS = {
  "购买",
  "消耗星声",
  "是否消耗",
  "将消耗",
  "需消耗",
  "需要消耗",
  "消耗道具",
  "支付",
  "充值",
  "补充结晶",
  "前往商城",
  "解锁高级",
  "领取附件",
  "兑换码",
}

local AUTH_REQUIRED_KEYWORDS = {
  "验证码",
  "滑块",
  "扫码登录",
  "请输入密码",
  "输入手机号",
  "手机验证码",
  "立即更新",
  "重新启动",
  "重启游戏",
  "需要更新",
  "实名认证",
}

local RESTART_DIALOG_KEYWORDS = {
  "游戏即将重启",
  "遊戲即將重啟",
  "更新完成",
  "重新进入游戏",
}

-- 参考 OK-WW BaseWWTask.py:28-29：禁止使用裸数字 "1020"/"4012" 避免误报。
local CLOUD_DISCONNECT_KEYWORDS = {
  "云服务错误",
  "服务器断开",
  "伺服器斷開",
  "断开连接",
  "斷開連接",
}

local LOGIN_SCREEN_KEYWORDS = {
  "点击进入游戏",
  "点击任意位置进入",
  "进入游戏",
  "开始游戏",
  "点击连接",
  "切换账号",
  "用户中心",
  "登出",
}

local MONTHLY_CARD_KEYWORDS = {
  "月相观测卡",
  "今日可领取",
  "每日可领取",
}

local REWARD_POPUP_KEYWORDS = {
  "获得物品",
  "获得奖励",
  "获得道具",
  "领取成功",
  "点击空白处关闭",
  "点击任意位置继续",
  "点击任意位置关闭",
  "点击空白处返回",
  "点击任意位置返回",
}

local EXIT_DIALOG_KEYWORDS = {
  "退出游戏",
  "确定退出",
  "是否退出游戏",
  "退出登录",
}

local DAILY_DETAIL_KEYWORDS = {
  "每日",
  "今日活跃度",
  "领取",
  "全部领取",
  "一键领取",
  "领取全部",
  "领取奖励",
  "已领取",
  "全部已领取",
  "已全部领取",
  "已完成",
  "前往",
  "活跃度奖励",
  "活跃任务",
}

local GUIDE_MENU_KEYWORDS = {
  "索拉指南",
  "索拉指引",
  "素材获取",
  "培养目标",
  "模拟领域",
  "凝素领域",
  "讨伐强敌",
  "战歌重奏",
  "无音清剿",
  "残象聚落",
  "梦魇祓除",
  "夢魘祓除",
  "所需材料",
  "声骸培养",
  "周期挑战",
  "漂泊日志",
  "残象探寻",
  "全息战略",
  "养成指南",
  "日常活动",
}

local WORLD_HUD_KEYWORDS = {
  "大世界",
  "潮汐任务",
}

local SUB_MENU_KEYWORDS = {
  "切换地图",
  "切換地圖",
  "全部邮件",
  "邮件列表",
  "暂无邮件",
  "暂无可领取附件",
  "先约电台",
  "电台任务",
  "电台奖励",
  "数据融合",
  "编队",
  "背包",
  "共鸣者",
  "成就",
  "声骸图鉴",
  "聲骸圖鑑",
  "合鸣图鉴",
}

local ALL_CLAIM_LABELS = {
  "全部领取",
  "一键领取",
  "领取全部",
}

local SINGLE_CLAIM_LABELS = {
  "领取",
  "领取奖励",
}

local CLAIMED_LABELS = {
  "已领取",
  "全部已领取",
  "已全部领取",
}

--- 去除空白字符，便于稳健匹配中文 OCR 文本。
function M.compact(text)
  if type(text) ~= "string" then
    return ""
  end
  local cleaned = text:gsub("%s+", "")
  return cleaned
end

local function matches_any(text, patterns, exact)
  local c = M.compact(text)
  if c == "" then
    return false
  end
  for _, pat in ipairs(patterns) do
    local p = M.compact(pat)
    if p ~= "" then
      if exact then
        if c == p then
          return true
        end
      else
        if c:find(p, 1, true) ~= nil then
          return true
        end
      end
    end
  end
  return false
end

--- 对帧执行 OCR；传入 box_name 时使用 features.json 中定义的归一化区域。
function M.ocr_lines(frame, box_name)
  local opts = nil
  if type(box_name) == "string" and box_name ~= "" then
    opts = { box = om.asset.box(box_name) }
  end
  local lines = om.vision.ocr(frame, opts)
  if type(lines) ~= "table" then
    return {}
  end
  return lines
end

--- 查找首个命中任意关键词的 OCR 行。
function M.find_text(lines, patterns, exact)
  if type(lines) ~= "table" then
    return nil
  end
  for _, line in ipairs(lines) do
    if type(line) == "table" and matches_any(line.text, patterns, exact == true) then
      return line
    end
  end
  return nil
end

--- 查找全部命中任意关键词的 OCR 行。
function M.find_all_text(lines, patterns, exact)
  local matched = {}
  if type(lines) ~= "table" then
    return matched
  end
  for _, line in ipairs(lines) do
    if type(line) == "table" and matches_any(line.text, patterns, exact == true) then
      matched[#matched + 1] = line
    end
  end
  return matched
end

--- 判断 OCR 行中是否命中任意关键词。
function M.has_any_text(lines, patterns, exact)
  return M.find_text(lines, patterns, exact) ~= nil
end

--- 防误触保护：检测消费/商城/补充体力等危险提示词，命中时返回文本。
-- 注意：副本正常领奖弹窗「领取奖励需消耗 40/60 点结晶波片」属于预期波片结算，不能当作星声/商城危险词误杀。
function M.detect_danger_prompt(lines)
  if type(lines) ~= "table" then
    return nil
  end
  for _, line in ipairs(lines) do
    if type(line) == "table" and matches_any(line.text, DANGER_KEYWORDS, false) then
      local c = M.compact(line.text)
      local is_normal_waveplate_claim = (c:find("结晶波片", 1, true) ~= nil or c:find("結晶波片", 1, true) ~= nil)
        and c:find("补充", 1, true) == nil
        and c:find("補充", 1, true) == nil
        and c:find("星声", 1, true) == nil
        and c:find("星聲", 1, true) == nil
        and c:find("购买", 1, true) == nil
        and c:find("充值", 1, true) == nil
        and c:find("溶剂", 1, true) == nil
        and c:find("单质", 1, true) == nil
      if not is_normal_waveplate_claim then
        return line.text
      end
    end
  end
  return nil
end

--- 判断是否存在底部里程碑分数刻度（20/40/60/80/100）。
local function has_milestone_ticks(lines)
  local hits = 0
  local ticks = { ["20"] = true, ["40"] = true, ["60"] = true, ["80"] = true, ["100"] = true }
  for _, line in ipairs(lines) do
    if type(line) == "table" and type(line.y) == "number" and line.y >= 0.78 then
      local c = M.compact(line.text)
      if ticks[c] then
        hits = hits + 1
      end
    end
  end
  return hits >= 2
end

--- 判断是否存在大世界 HUD 文本特征（严格限定区域：底部中央血条/等级、左侧任务距离、右上角延迟），
-- 避免把角色页/编队页/菜单页上的 "Lv 90"、"特征码"、"55/240" 误判为大世界。
local function has_world_hud(lines)
  if M.has_any_text(lines, WORLD_HUD_KEYWORDS, false) then
    return true
  end
  for _, line in ipairs(lines) do
    if type(line) == "table" then
      local c = M.compact(line.text)
      local lx = tonumber(line.x) or 0
      local ly = tonumber(line.y) or 0
      -- 左侧任务追踪距离（如 "4550米" / "120m"）
      if lx <= 0.35 and (c:match("^%d+m$") or c:match("%d+米")) then
        return true
      end
      -- 底部中央血条/等级栏（y >= 0.88, 0.35 <= x <= 0.68）
      if ly >= 0.88 and lx >= 0.35 and lx <= 0.68 and (c:match("^%d+/%d+$") or c:match("[Ll][Vv]%.?%d+")) then
        return true
      end
      -- 右上角网络延迟（如 "58ms"）
      if lx >= 0.85 and ly <= 0.15 and c:match("%d+ms$") then
        return true
      end
    end
  end
  return false
end

--- 根据 OCR 行判定当前画面场景。
function M.classify_scene(lines)
  if type(lines) ~= "table" or #lines == 0 then
    return "unknown"
  end

  if M.has_any_text(lines, RESTART_DIALOG_KEYWORDS, false) then
    return "restart_dialog"
  end

  if M.has_any_text(lines, CLOUD_DISCONNECT_KEYWORDS, false)
    and M.has_any_text(lines, { "退出游戏", "退出遊戲", "确定", "確定" }, true)
  then
    return "cloud_disconnect"
  end

  if M.has_any_text(lines, AUTH_REQUIRED_KEYWORDS, false) then
    return "auth_required"
  end

  if M.has_any_text(lines, MONTHLY_CARD_KEYWORDS, false) then
    return "monthly_card"
  end

  if M.has_any_text(lines, REWARD_POPUP_KEYWORDS, false) then
    return "reward_popup"
  end

  if M.has_any_text(lines, { "选择复苏物品", "選擇復蘇物品", "复苏物品" }, false) then
    return "revive_dialog"
  end

  if M.has_any_text(lines, { "确认离开", "確認離開", "退出副本" }, false)
    and M.has_any_text(lines, { "确认", "确定", "確認" }, false)
  then
    return "realm_exit_dialog"
  end

  if M.has_any_text(lines, EXIT_DIALOG_KEYWORDS, false) then
    return "exit_dialog"
  end

  if M.has_any_text(lines, { "同意" }, false) and M.has_any_text(lines, { "隐私" }, false) then
    return "privacy_dialog"
  end

  local has_activity = M.has_any_text(lines, { "活跃度", "日常活跃度", "活跃任务", "今日活跃度" }, false)
  if has_activity and (M.has_any_text(lines, DAILY_DETAIL_KEYWORDS, false) or has_milestone_ticks(lines)) then
    return "daily_activity"
  end

  if M.has_any_text(lines, GUIDE_MENU_KEYWORDS, false) then
    return "guide_menu"
  end

  if M.has_any_text(lines, { "快速编队", "队伍配置", "单人挑战", "多人匹配" }, false) then
    return "team_select"
  end

  -- 编队界面右下角「开启挑战 / 开始挑战」（y >= 0.80, x >= 0.70），避免角色卡上的 Lv 90 误判为大世界。
  for _, line in ipairs(lines) do
    if type(line) == "table" and (tonumber(line.y) or 0) >= 0.80 and (tonumber(line.x) or 0) >= 0.70 then
      if matches_any(line.text, { "开启挑战", "开始挑战" }, false) then
        return "team_select"
      end
    end
  end

  if M.has_any_text(lines, LOGIN_SCREEN_KEYWORDS, false) then
    return "login_screen"
  end

  if M.has_any_text(lines, SUB_MENU_KEYWORDS, false) then
    return "menu"
  end

  if has_world_hud(lines) then
    return "world"
  end

  return "unknown"
end

--- 从活跃度页 OCR 行提取当前活跃度分值与各可点击领奖按钮。
function M.parse_activity(lines)
  local result = {
    score = nil,
    all_claim_buttons = {},
    task_claim_buttons = {},
    milestone_claim_buttons = {},
    claimable_count = 0,
    claimed_count = 0,
    pending_count = 0,
  }

  if type(lines) ~= "table" then
    return result
  end

  -- 1. 优先从包含「活跃度」或 "数字/100" 的行中解析当前活跃度。
  local activity_label = nil
  for _, line in ipairs(lines) do
    if type(line) == "table" then
      local c = M.compact(line.text)
      if c:find("活跃度", 1, true) then
        activity_label = line
        local num = c:match("活跃度[^%d]*(%d+)")
        if num then
          result.score = tonumber(num)
          break
        end
      end
    end
  end

  if result.score == nil then
    for _, line in ipairs(lines) do
      if type(line) == "table" then
        local c = M.compact(line.text)
        local cur, cap = c:match("(%d+)/(%d+)")
        if cur and tonumber(cap) == 100 then
          result.score = tonumber(cur)
          break
        end
      end
    end
  end

  -- 2. 若「活跃度」与数值分在相邻两行，优先检查左下角总活跃度数字区域（x: 0.15..0.29, y: 0.81..0.89），
  -- 兼容 Windows OCR 将 100 误插标点为 "一 1 ． 00" 的情况。
  if result.score == nil then
    for _, line in ipairs(lines) do
      if type(line) == "table" then
        local lx = tonumber(line.x) or 0
        local ly = tonumber(line.y) or 0
        if lx >= 0.15 and lx <= 0.29 and ly >= 0.81 and ly <= 0.89 then
          local digits = M.compact(line.text):gsub("%D+", "")
          local num = tonumber(digits)
          if num ~= nil and num <= 200 then
            result.score = num
            break
          end
        end
      end
    end
  end

  if result.score == nil and activity_label ~= nil then
    for _, line in ipairs(lines) do
      if type(line) == "table" and line ~= activity_label then
        local c = M.compact(line.text)
        local n = c:match("^(%d+)$")
        if n then
          local dy = math.abs((line.y or 0) - (activity_label.y or 0))
          local dx = math.abs((line.x or 0) - (activity_label.x or 0))
          if dy <= 0.12 and dx <= 0.25 and (line.y or 0) < 0.85 then
            result.score = tonumber(n)
            break
          end
        end
      end
    end
  end

  -- 3. 收集「全部领取」「领取」「已领取」「前往」状态。
  for _, line in ipairs(lines) do
    if type(line) == "table" then
      local c = M.compact(line.text)
      local y = tonumber(line.y) or 0
      if matches_any(c, ALL_CLAIM_LABELS, true) then
        result.all_claim_buttons[#result.all_claim_buttons + 1] = line
      elseif matches_any(c, SINGLE_CLAIM_LABELS, true) then
        if y >= 0.78 then
          result.milestone_claim_buttons[#result.milestone_claim_buttons + 1] = line
        else
          result.task_claim_buttons[#result.task_claim_buttons + 1] = line
        end
      elseif matches_any(c, CLAIMED_LABELS, true) then
        result.claimed_count = result.claimed_count + 1
      elseif c == "前往" then
        result.pending_count = result.pending_count + 1
      end
    end
  end

  result.claimable_count = #result.all_claim_buttons + #result.task_claim_buttons + #result.milestone_claim_buttons
  return result
end

local CHAR_BADGE_NAMES = { "char_1_text", "char_2_text", "char_3_text" }
local TEAM_HP_BAR_Y = {
  char_1_text = 0.2676,
  char_2_text = 0.3898,
  char_3_text = 0.5120,
}

local HUD_BOX_ANCHORS = {
  box_char_1 = { "top", "right" },
  box_char_2 = { "top", "right" },
  box_char_3 = { "top", "right" },
  char_1_text = { "top", "right" },
  char_2_text = { "top", "right" },
  char_3_text = { "top", "right" },
  char_1_badge = { "top", "right" },
  char_2_badge = { "top", "right" },
  char_3_badge = { "top", "right" },
  in_realm_exit = { "top", "left" },
  illusive_realm_exit = { "top", "left" },
  world_earth_icon = { "top", "left" },
  in_challenge_p = { "top", "left" },
  gray_book_quest = { "top", "left" },
  gray_book_boss = { "top", "left" },
  gray_book_boss_highlight = { "top", "left" },
  skip_dialog = { "top", "left" },
  skip_dialog_new = { "top", "left" },
  fast_travel_custom = { "bottom", "right" },
  gray_teleport = { "bottom", "right" },
  confirm_btn_hcenter_vcenter = { "center", "center" },
  confirm_btn_highlight_hcenter_vcenter = { "center", "center" },
  cancel_button_hcenter_vcenter = { "center", "center" },
  cancel_button_highlight_hcenter_vcenter = { "center", "center" },
  gray_confirm_exit_button = { "center", "center" },
  claim_cancel_button_hcenter_vcenter = { "center", "center" },
  claim_stamina_sign = { "center", "center" },
  echo_select_all = { "bottom", "left" },
  box_concerto = { "bottom", "center" },
  box_forte_full = { "bottom", "center" },
  box_resonance = { "bottom", "right" },
  box_echo = { "bottom", "right" },
  box_liberation = { "bottom", "right" },
  box_cd_ocr = { "bottom", "right" },
  box_cd_resonance = { "bottom", "right" },
  box_cd_echo = { "bottom", "right" },
  box_cd_liberation = { "bottom", "right" },
  box_target_enemy_long = { "bottom", "right" },
  target_enemy_long_inner = { "bottom", "right" },
  no_target = { "bottom", "right" },
  no_target_4k = { "bottom", "right" },
  no_target_1600x900 = { "bottom", "right" },
  no_target_cloud = { "bottom", "right" },
}

local function infer_anchor(x, y)
  local ay = "center"
  if y >= 0.72 then
    ay = "bottom"
  elseif y <= 0.55 then
    ay = "top"
  end
  local ax = "center"
  if x >= 0.65 then
    ax = "right"
  elseif x <= 0.30 then
    ax = "left"
  end
  return ay, ax
end

--- 将 16:9 基准归一化坐标点换算到当前帧比例（支持 16:10 / 21:9 等非 16:9 分辨率，16:9 下原样返回）。
function M.adapt_point(x, y, frame, anchor_y, anchor_x)
  local w = tonumber(frame and frame.width) or 0
  local h = tonumber(frame and frame.height) or 0
  if w <= 0 or h <= 0 then
    return x, y
  end
  local aspect = w / h
  local ref_aspect = 16.0 / 9.0
  if math.abs(aspect - ref_aspect) < 0.01 then
    return x, y
  end
  local ay, ax = anchor_y, anchor_x
  if ay == nil or ax == nil then
    local iy, ix = infer_anchor(x, y)
    ay = ay or iy
    ax = ax or ix
  end
  local nx, ny = x, y
  if aspect < ref_aspect then
    local ratio_h = (w * 9.0 / 16.0) / h
    if ay == "top" then
      ny = y * ratio_h
    elseif ay == "bottom" then
      ny = 1.0 - (1.0 - y) * ratio_h
    else
      ny = 0.5 + (y - 0.5) * ratio_h
    end
  else
    local ratio_w = (h * 16.0 / 9.0) / w
    if ax == "left" then
      nx = x * ratio_w
    elseif ax == "right" then
      nx = 1.0 - (1.0 - x) * ratio_w
    else
      nx = 0.5 + (x - 0.5) * ratio_w
    end
  end
  nx = math.max(0.0, math.min(1.0, nx))
  ny = math.max(0.0, math.min(1.0, ny))
  return nx, ny
end

--- 将 16:9 基准归一化矩形换算到当前帧比例（支持 16:10 / 21:9 等非 16:9 分辨率，16:9 下原样返回）。
function M.adapt_box(box, frame, anchor_y, anchor_x)
  if type(box) ~= "table" then
    return box
  end
  local w = tonumber(frame and frame.width) or 0
  local h = tonumber(frame and frame.height) or 0
  if w <= 0 or h <= 0 then
    return box
  end
  local aspect = w / h
  local ref_aspect = 16.0 / 9.0
  if math.abs(aspect - ref_aspect) < 0.01 then
    return box
  end
  local bx = tonumber(box.x) or 0
  local by = tonumber(box.y) or 0
  local bw = tonumber(box.w) or 0
  local bh = tonumber(box.h) or 0
  local ay, ax = anchor_y, anchor_x
  if ay == nil or ax == nil then
    local iy, ix = infer_anchor(bx + bw * 0.5, by + bh * 0.5)
    ay = ay or iy
    ax = ax or ix
  end
  local nx, ny, nw, nh = bx, by, bw, bh
  if aspect < ref_aspect then
    local ratio_h = (w * 9.0 / 16.0) / h
    nh = bh * ratio_h
    if ay == "top" then
      ny = by * ratio_h
    elseif ay == "bottom" then
      ny = 1.0 - (1.0 - by) * ratio_h
    else
      ny = 0.5 + (by - 0.5) * ratio_h
    end
  else
    local ratio_w = (h * 16.0 / 9.0) / w
    nw = bw * ratio_w
    if ax == "left" then
      nx = bx * ratio_w
    elseif ax == "right" then
      nx = 1.0 - (1.0 - bx) * ratio_w
    else
      nx = 0.5 + (bx - 0.5) * ratio_w
    end
  end
  nx = math.max(0.0, math.min(1.0, nx))
  ny = math.max(0.0, math.min(1.0, ny))
  nw = math.max(0.001, math.min(1.0 - nx, nw))
  nh = math.max(0.001, math.min(1.0 - ny, nh))
  return { x = nx, y = ny, w = nw, h = nh }
end

--- 读取命名 HUD 区域并按当前帧比例自动换算锚点。
function M.hud_box(box_name, frame)
  local ok_box, box = pcall(om.asset.box, box_name)
  if not ok_box or box == nil then
    return nil
  end
  local anchor = HUD_BOX_ANCHORS[box_name]
  if anchor ~= nil then
    return M.adapt_box(box, frame, anchor[1], anchor[2])
  end
  return M.adapt_box(box, frame)
end

--- 读取模板特征自带 ROI 并按当前帧比例自动换算锚点。
function M.feature_box(feature_name, frame)
  local ok_f, feat = pcall(om.asset.feature, feature_name)
  if not ok_f or type(feat) ~= "table" or type(feat.box) ~= "table" then
    return nil
  end
  -- 3D 场地悬浮图标（如领奖花、深塔起点）可出现在全屏任意位置，不做上下裁剪。
  if feature_name == "treasure_icon"
    or feature_name == "abyss_start_marker"
    or feature_name == "abyss_tower_start_marker"
  then
    return feat.box
  end
  local anchor = HUD_BOX_ANCHORS[feature_name]
  if anchor ~= nil then
    return M.adapt_box(feat.box, frame, anchor[1], anchor[2])
  end
  return M.adapt_box(feat.box, frame)
end

local function count_char_badges(frame)
  local hits = 0
  local scores = {}
  for _, name in ipairs(CHAR_BADGE_NAMES) do
    local ok_feat = pcall(om.asset.feature, name)
    if ok_feat then
      local q = { max_results = 1 }
      local abox = M.feature_box(name, frame)
      if abox ~= nil then q.box = abox end
      local ok, matched = pcall(om.vision.find_template, frame, name, q)
      if ok and type(matched) == "table" and #matched > 0 then
        hits = hits + 1
        scores[name] = tonumber(matched[1].score) or 0
      end
    end
  end
  return hits, scores
end

--- 检测右侧后台队友血条是否归零（倒下）。仅在对应槽位队标命中时采样血条左端 3 点，
-- 避免在空白测试帧或非大世界画面误报。
function M.detect_dead_team_slots(frame, badge_scores)
  local dead = {}
  if frame == nil or type(badge_scores) ~= "table" then
    return dead
  end
  for slot = 1, 3 do
    local badge = CHAR_BADGE_NAMES[slot]
    if badge_scores[badge] ~= nil then
      local y_base = TEAM_HP_BAR_Y[badge]
      local any_bright = false
      for _, x_base in ipairs({ 0.918, 0.922, 0.926 }) do
        local x, y = M.adapt_point(x_base, y_base, frame, "top", "right")
        local ok, r, g, b = pcall(om.vision.pixel_rgb, frame, x, y)
        if ok and r ~= nil and g ~= nil and b ~= nil then
          local peak = math.max(r, g, b)
          if peak >= 130 then
            any_bright = true
            break
          end
        end
      end
      if not any_bright then
        dead[#dead + 1] = slot
      end
    end
  end
  return dead
end

local function find_feature_first(frame, names, opts)
  if frame == nil or type(names) ~= "table" then
    return nil
  end
  opts = type(opts) == "table" and opts or {}
  for _, name in ipairs(names) do
    if pcall(om.asset.feature, name) then
      local q = { max_results = opts.max_results or 1 }
      if opts.threshold ~= nil then q.threshold = opts.threshold end
      if opts.h_variance ~= nil then q.h_variance = opts.h_variance end
      if opts.v_variance ~= nil then q.v_variance = opts.v_variance end
      if opts.use_gray_scale ~= nil then q.use_gray_scale = opts.use_gray_scale end
      if opts.preprocess ~= nil then q.preprocess = opts.preprocess end
      if opts.scale ~= nil then q.scale = opts.scale end
      if opts.target_height ~= nil then q.target_height = opts.target_height end
      local abox = opts.box or M.feature_box(name, frame)
      if abox ~= nil then q.box = abox end
      local ok, matched = pcall(om.vision.find_template, frame, name, q)
      if ok and type(matched) == "table" and #matched > 0 then
        local hit = matched[1]
        hit.name = name
        return hit
      end
    end
  end
  return nil
end

--- 参考 OK-WW BaseWWTask.in_world 的地球图标判定（threshold=0.55）。
function M.has_world_earth(frame)
  return find_feature_first(frame, { Labels.world_earth_icon }, { threshold = 0.55, preprocess = pre.CONVERT_BW }) ~= nil
end

--- 参考 OK-WW BaseWWTask.in_realm 的退出门图标判定（threshold=0.70）。
function M.has_realm_exit(frame)
  return find_feature_first(frame, { Labels.illusive_realm_exit }, { threshold = 0.70, preprocess = pre.CONVERT_BW }) ~= nil
end

--- 参考 OK-WW BaseWWTask.find_monthly_card（threshold=0.75, h_var=0.05, v_var=0.05）。
function M.has_monthly_card(frame)
  return find_feature_first(frame, { Labels.monthly_card }, { threshold = 0.75, h_variance = 0.05, v_variance = 0.05 }) ~= nil
end

--- 参考 OK-WW BaseWWTask.in_team（1~2 个非当前角色角标可见）。
local function is_in_team_count(badge_hits)
  return badge_hits >= 1 and badge_hits <= 2
end

--- 参考 OK-WW BaseWWTask.in_realm / in_world 互斥判定（纯模板，0 OCR）。
local function eval_world_realm_mutex(frame, badge_hits)
  local has_earth = M.has_world_earth(frame)
  local has_exit = M.has_realm_exit(frame)
  local in_team = is_in_team_count(badge_hits)
  local in_realm = has_exit and in_team and (not has_earth)
  local in_world = has_earth and in_team and (not has_exit)
  return in_world, in_realm, has_earth, has_exit
end

--- 纯模板轻量状态探测（0 OCR，对应 OK-WW BaseWWTask.is_main 热路径）。
function M.inspect_state(existing_frame)
  local owns = existing_frame == nil
  local frame = owns and om.window.capture() or existing_frame
  local badge_hits, badge_scores = count_char_badges(frame)
  local in_world, in_realm, has_earth, has_exit = eval_world_realm_mutex(frame, badge_hits)
  local monthly_card = false
  if not in_world and not in_realm then
    monthly_card = M.has_monthly_card(frame)
  end
  if owns and frame ~= nil then
    frame:close()
  end
  return {
    in_team_badges = badge_hits,
    badge_scores = badge_scores,
    has_world_earth = has_earth,
    has_realm_exit = has_exit,
    in_world = in_world,
    in_realm = in_realm,
    has_monthly_card = monthly_card,
    scene = (in_world or in_realm) and "world" or "unknown",
  }
end

--- 参考 OK-WW BaseWWTask.click_confirm / cancel / exit 弹窗模板判定。
function M.find_confirm_btn(frame)
  return find_feature_first(frame, { "confirm_btn_hcenter_vcenter", "confirm_btn_highlight_hcenter_vcenter" })
end

function M.find_cancel_btn(frame)
  return find_feature_first(frame, { "cancel_button_hcenter_vcenter", "cancel_button_highlight_hcenter_vcenter" })
end

function M.find_exit_confirm_btn(frame)
  return find_feature_first(frame, { "gray_confirm_exit_button", "confirm_btn_hcenter_vcenter", "confirm_btn_highlight_hcenter_vcenter" })
end

function M.find_travel_btn(frame)
  return find_feature_first(frame, { "fast_travel_custom", "gray_teleport" })
end

function M.find_book_tab(frame, kind)
  if kind == "activity" then
    return find_feature_first(frame, { "gray_book_quest" })
  elseif kind == "material" then
    return find_feature_first(frame, { "gray_book_boss", "gray_book_boss_highlight" })
  end
  return nil
end

function M.find_boss_proceed_buttons(frame)
  if frame == nil or not pcall(om.asset.feature, "boss_proceed") then
    return {}
  end
  local q = { max_results = 8, threshold = 0.78 }
  local abox = M.feature_box("boss_proceed", frame)
  if abox ~= nil then q.box = abox end
  local ok, matched = pcall(om.vision.find_template, frame, "boss_proceed", q)
  if not ok or type(matched) ~= "table" then
    return {}
  end
  table.sort(matched, function(a, b)
    return (tonumber(a.y) or 0) < (tonumber(b.y) or 0)
  end)
  return matched
end

function M.has_claim_stamina_sign(frame)
  return find_feature_first(frame, { "claim_stamina_sign" }) ~= nil
end

--- 参考 OK-WW BaseWWTask.f_search_box。
function M.f_search_box(frame)
  local base = M.feature_box(Labels.pick_up_f_hcenter_vcenter, frame)
  if base == nil then
    return { x = 0.55, y = 0.25, w = 0.15, h = 0.45 }
  end
  local x = math.max(0.0, base.x - base.w * 0.3)
  local y = math.max(0.0, base.y - base.h * 5.0)
  local w = math.min(1.0 - x, base.w * 1.65)
  local h = math.min(1.0 - y, base.h * 7.5)
  return { x = x, y = y, w = w, h = h }
end

--- 检测画面右侧是否出现 [F] 交互键模板（参考 OK-WW pick_up_f_hcenter_vcenter）。
function M.find_pick_up_f(frame)
  if frame == nil then
    return nil
  end
  return find_feature_first(frame, { Labels.pick_up_f_hcenter_vcenter }, {
    box = M.f_search_box(frame),
    threshold = 0.8,
  })
end

--- 参考 OK-WW BaseWWTask.is_pick_f：用 dialog_3_dots 排除对话气泡 F。
function M.is_pick_f(frame)
  local f = M.find_pick_up_f(frame)
  if f == nil then
    return false
  end
  local dx = math.max(0.0, f.x + f.w * 3.0)
  local dy = math.max(0.0, f.y - f.h)
  local dw = math.min(1.0 - dx, f.w * 2.8)
  local dh = math.min(1.0 - dy, f.h * 3.0)
  if dw <= 0.001 or dh <= 0.001 then
    return false
  end
  return find_feature_first(frame, { Labels.dialog_3_dots }, {
    box = { x = dx, y = dy, w = dw, h = dh },
    threshold = 0.6,
  }) ~= nil
end

--- 参考 OK-WW BaseWWTask.find_f_with_text：
-- 白度 f_white_color (235-255) >= 0.5（允许在 1s 内轮询刷新帧等待高亮），滚轮方向 +1。
function M.find_f_with_text(frame, target_keywords, opts)
  if frame == nil then
    return nil
  end
  opts = type(opts) == "table" and opts or {}
  local hit = M.find_pick_up_f(frame)
  if hit == nil then
    return nil
  end
  if type(target_keywords) ~= "table" or #target_keywords == 0 then
    return hit
  end

  local percent = 0.0
  local cur_frame = frame
  local owns_cur = false
  local start_ms = om.task.monotonic_ms()
  local poll_limit_ms = opts.no_poll and 0 or 1000
  while true do
    local ok_pct, ratio = pcall(om.vision.color_percent, cur_frame, hit, pre.F_WHITE_COLOR)
    percent = (ok_pct and type(ratio) == "number") and ratio or 0.0
    if percent > 0.5 or (om.task.monotonic_ms() - start_ms) >= poll_limit_ms then
      break
    end
    if owns_cur and cur_frame ~= nil then
      cur_frame:close()
    end
    cur_frame = om.window.capture()
    owns_cur = true
    om.task.sleep(30)
  end

  if percent < 0.5 then
    if owns_cur and cur_frame ~= nil then
      cur_frame:close()
    end
    return nil
  end

  local rx = math.min(0.98, hit.x + hit.w * 5.2)
  local ry = math.max(0.0, hit.y - hit.h * 0.8)
  local rw = math.min(1.0 - rx, hit.w * 7.0)
  local rh = math.min(1.0 - ry, hit.h * 5.5)
  local ok_ocr, lines = pcall(om.vision.ocr, cur_frame, { box = { x = rx, y = ry, w = rw, h = rh } })
  if owns_cur and cur_frame ~= nil then
    cur_frame:close()
  end
  if not ok_ocr or type(lines) ~= "table" then
    return nil
  end
  local matched = M.find_text(lines, target_keywords, false)
  if matched ~= nil then
    if opts.scroll_if_below ~= false and (matched.y or 0) > (ry + hit.h * 1.0) then
      pcall(om.input.scroll, 0.5, 0.5, 1)
    end
    return matched, hit
  end
  return nil
end

--- 检测副本挑战进行中左上角白色 [P] 放弃键模板（比 OCR 稳定，不受背景花瓣干扰）。
function M.has_challenge_p(frame)
  if frame == nil then
    return false
  end
  local ok_feat = pcall(om.asset.feature, "in_challenge_p")
  if not ok_feat then
    return false
  end
  local q = { max_results = 1 }
  local abox = M.feature_box("in_challenge_p", frame)
  if abox ~= nil then q.box = abox end
  local ok, matched = pcall(om.vision.find_template, frame, "in_challenge_p", q)
  return ok and type(matched) == "table" and #matched > 0
end

--- 参考 OK-WW has_long_action：检测锁敌长动作条内芯模板（命中即说明正在锁敌战斗中）。
function M.has_target_enemy_long(frame)
  if frame == nil then
    return false
  end
  local ok_feat = pcall(om.asset.feature, "target_enemy_long_inner")
  if not ok_feat then
    return false
  end
  local q = { max_results = 1 }
  local abox = M.feature_box("target_enemy_long_inner", frame)
  if abox ~= nil then q.box = abox end
  local ok, matched = pcall(om.vision.find_template, frame, "target_enemy_long_inner", q)
  return ok and type(matched) == "table" and #matched > 0
end

local HAS_TARGET_FEATURES = { Labels.has_target, Labels.has_target_169, Labels.has_target_cloud }
local NO_TARGET_FEATURES = { Labels.no_target, Labels.no_target_169, Labels.no_target_cloud }
local LOCKED_TARGET_GOLD_HSV = { h = { 12, 42 }, s = { 85, 255 }, v = { 85, 255 } }

local function best_target_match(frame, feature_names, threshold)
  local best_hit = nil
  local best_score = 0
  for _, name in ipairs(feature_names) do
    if pcall(om.asset.feature, name) then
      local q = { max_results = 1, threshold = threshold }
      local abox = M.feature_box(name, frame)
      if abox ~= nil then q.box = abox end
      local ok, matched = pcall(om.vision.find_template, frame, name, q)
      if ok and type(matched) == "table" and #matched > 0 then
        local hit = matched[1]
        local score = tonumber(hit.score) or 0
        if score > best_score then
          best_score = score
          best_hit = hit
        end
      end
    end
  end
  return best_hit, best_score
end

--- 检测命中的锁敌骷髅区域是否具备金色准星环像素（实测已锁敌模板占比 12.7%–15.3%，未锁敌白骷髅 0.0%）。
local function has_gold_lock_ring(frame, hit)
  if frame == nil or type(hit) ~= "table" then
    return false
  end
  local rect = {
    x = tonumber(hit.x) or 0,
    y = tonumber(hit.y) or 0,
    w = tonumber(hit.w) or 0,
    h = tonumber(hit.h) or 0,
  }
  if rect.w <= 0 or rect.h <= 0 then
    return false
  end
  local ok, ratio = pcall(om.vision.color_percent, frame, rect, LOCKED_TARGET_GOLD_HSV)
  return ok and type(ratio) == "number" and ratio >= 0.04
end

--- 检测右侧已锁敌金圈骷髅图标（各变体使用各自检索框，并与未锁敌变体比高分 + 金环 HSV 校验）。
function M.has_locked_target(frame)
  if frame == nil then
    return false
  end
  local has_hit, has_score = best_target_match(frame, HAS_TARGET_FEATURES, 0.78)
  if has_hit == nil then
    return false
  end
  -- 白骷髅轮廓与金圈锁敌骷髅几乎一致，单跑 RGB NCC 会把未锁敌白骷髅误打到 0.90–0.96；
  -- 必须同时满足已锁敌得分高于未锁敌变体且命中框存在金色准星环像素。
  local _, no_score = best_target_match(frame, NO_TARGET_FEATURES, 0.70)
  if no_score >= has_score then
    return false
  end
  return has_gold_lock_ring(frame, has_hit)
end

--- 检测全队阵亡复苏确认按钮模板（零 OCR 毫秒级判定）。
function M.has_revive_popup(frame)
  if frame == nil then
    return false
  end
  if not pcall(om.asset.feature, "revive_confirm_hcenter_vcenter") then
    return false
  end
  local q = { max_results = 1, threshold = 0.78 }
  local abox = M.feature_box("revive_confirm_hcenter_vcenter", frame)
  if abox ~= nil then q.box = abox end
  local ok, matched = pcall(om.vision.find_template, frame, "revive_confirm_hcenter_vcenter", q)
  return ok and type(matched) == "table" and #matched > 0
end

--- 参考 OK-WW SkipBaseTask.find_skip：
-- skip_dialog 使用灰度 + h_variance=0.02 + threshold=0.85；skip_dialog_new 使用 convert_dialog_icon + 0.75。
function M.find_skip_dialog(frame)
  local hit = find_feature_first(frame, { Labels.skip_dialog }, {
    threshold = 0.85,
    h_variance = 0.02,
    use_gray_scale = true,
  })
  if hit ~= nil then
    return hit
  end
  return find_feature_first(frame, { Labels.skip_dialog_new }, {
    threshold = 0.75,
    preprocess = pre.CONVERT_DIALOG_ICON,
  })
end

--- 参考 OK-WW SkipBaseTask.skip_confirm（threshold=0.8）。
function M.find_skip_confirm(frame)
  return find_feature_first(frame, { Labels.skip_quest_confirm, Labels.skip_quest_confirm_new }, { threshold = 0.8 })
end

--- 参考 OK-WW BaseWWTask.click_skip_dialog_confirm（含 skip_dialog_check 与 0.75 宽屏缩放）。
function M.click_skip_dialog_confirm(frame)
  local owns = frame == nil
  local f = owns and om.window.capture() or frame
  local confirm = find_feature_first(f, {
    Labels.confirm_btn_hcenter_vcenter,
    Labels.confirm_btn_highlight_hcenter_vcenter,
  }, { h_variance = 0.1, v_variance = 0.1 })
  if confirm == nil then
    if owns and f ~= nil then f:close() end
    return false
  end
  local check = find_feature_first(f, { Labels.skip_dialog_check }, {
    h_variance = 0.1,
    v_variance = 0.1,
  })
  if check == nil then
    check = find_feature_first(f, { Labels.skip_dialog_check }, {
      box = { x = 0.35, y = 0.45, w = 0.20, h = 0.20 },
      scale = WIDE_MODE_UI_SCALE,
    })
  end
  if owns and f ~= nil then f:close() end
  if check == nil then
    return false
  end
  om.task.log("info", "检测到跳过对话不再提示确认框，勾选并点击确认")
  om.task.sleep(500)
  om.input.click_box(check)
  om.task.sleep(500)
  om.input.click_box(confirm)
  om.task.sleep(200)
  return true
end

--- 检测右侧未锁敌白骷髅图标（兼容 1080p / 1600x900 / 云游戏变体，并排除带金色准星环的已锁敌图标）。
function M.has_no_target(frame)
  if frame == nil then
    return false
  end
  local no_hit = best_target_match(frame, NO_TARGET_FEATURES, 0.78)
  if no_hit == nil then
    return false
  end
  return not has_gold_lock_ring(frame, no_hit)
end

--- 基于右侧 1/2/3 白色数字标（char_1_text/char_2_text/char_3_text）判定是否在队伍 HUD 中及当前场上角色槽位。
-- 修复 OK-WW Bug #4：仅 1 个标可见（2 人队或单标异常）时不再盲目假定最小缺失索引就是场上角色，返回 current_slot=nil 由调用方核验。
-- 返回: in_team(boolean), current_slot(1..3 或 nil), team_count(0..3), badges(table)
function M.is_in_team(frame)
  if frame == nil then
    return false, nil, 0, {}
  end
  local present = { false, false, false }
  local hits = 0
  for slot = 1, 3 do
    local name = CHAR_BADGE_NAMES[slot]
    local ok_feat = pcall(om.asset.feature, name)
    if ok_feat then
      local q = { max_results = 1, threshold = 0.8 }
      local abox = M.feature_box(name, frame)
      if abox ~= nil then q.box = abox end
      local ok, matched = pcall(om.vision.find_template, frame, name, q)
      if ok and type(matched) == "table" and #matched > 0 then
        present[slot] = true
        hits = hits + 1
      end
    end
  end
  if hits == 2 then
    for slot = 1, 3 do
      if not present[slot] then
        return true, slot, 3, present
      end
    end
  elseif hits == 1 then
    -- 2 人队只有一个后台角标，不能凭最小缺失索引猜场上角色（避免把 3 号位误认为当前角色）。
    return true, nil, 2, present
  end
  return false, nil, 0, present
end

--- 参考 OK-WW BaseChar.is_forte_full：检测共鸣回路指示条白色占比。
function M.is_forte_full(frame)
  if frame == nil then
    return false
  end
  local box = M.hud_box("box_forte_full", frame)
  if box == nil then
    return false
  end
  local white_range = { r = { 244, 255 }, g = { 246, 255 }, b = { 250, 255 } }
  local ok, ratio = pcall(om.vision.color_percent, frame, box, white_range)
  return ok and type(ratio) == "number" and ratio > 0.08
end

--- 导出给 combat.lua 检查大招演出动画期间右侧队标是否消失。
M.count_char_badges = count_char_badges

--- 抓单帧并返回 { scene, lines, activity, in_team_badges, badge_scores, in_world, in_realm, has_world_earth, has_realm_exit, has_pick_up_f, pick_up_f_box }。
function M.capture_and_inspect(box_name)
  local frame <close> = om.window.capture()
  local badge_hits, badge_scores = count_char_badges(frame)
  local dead_slots = M.detect_dead_team_slots(frame, badge_scores)
  local in_world, in_realm, has_earth, has_exit = eval_world_realm_mutex(frame, badge_hits)
  local pick_up_f_box = (badge_hits >= 1 or in_realm) and M.find_pick_up_f(frame) or nil

  -- 参考 OK-WW：纯模板互斥已确认处于大世界或副本内时，不再用全屏 OCR 覆盖 scene，避免任务标题/弹窗词误判。
  local template_confirmed_world = (box_name == nil) and (in_world or in_realm)
  local lines = {}
  local scene = "unknown"
  if template_confirmed_world then
    scene = "world"
  else
    lines = M.ocr_lines(frame, box_name)
    scene = M.classify_scene(lines)
    if scene == "unknown" and is_in_team_count(badge_hits) then
      scene = "world"
    end
  end
  local activity = nil
  if scene == "daily_activity" then
    activity = M.parse_activity(lines)
    -- 补充模板匹配黄色「领取」按钮，避免 Windows OCR 漏读黄底黑字按钮。
    local ok_feat = pcall(om.asset.feature, "btn_claim_daily")
    if ok_feat then
      local ok_match, hits = pcall(om.vision.find_template, frame, "btn_claim_daily", { max_results = 6 })
      if ok_match and type(hits) == "table" then
        for _, hit in ipairs(hits) do
          local dup = false
          for _, existing in ipairs(activity.task_claim_buttons) do
            if math.abs((existing.y or 0) - (hit.y or 0)) < 0.03 then
              dup = true
              break
            end
          end
          if not dup then
            activity.task_claim_buttons[#activity.task_claim_buttons + 1] = {
              text = "领取",
              x = hit.x,
              y = hit.y,
              w = hit.w,
              h = hit.h,
              score = hit.score,
            }
          end
        end
        activity.claimable_count = #activity.all_claim_buttons + #activity.task_claim_buttons + #activity.milestone_claim_buttons
      end
    end
  end
  return {
    scene = scene,
    lines = lines,
    activity = activity,
    in_team_badges = badge_hits,
    badge_scores = badge_scores,
    dead_slots = dead_slots,
    in_world = in_world,
    in_realm = in_realm,
    has_world_earth = has_earth,
    has_realm_exit = has_exit,
    has_pick_up_f = pick_up_f_box ~= nil,
    pick_up_f_box = pick_up_f_box,
  }
end

--- 两帧稳定确认当前场景，防止转场瞬态误判。
-- opts: { timeout_ms?, interval_ms?, stable_frames?, allow_unknown?, expected_scenes? }
function M.read_stable_scene(opts)
  opts = type(opts) == "table" and opts or {}
  local timeout_ms = tonumber(opts.timeout_ms) or 5000
  local interval_ms = tonumber(opts.interval_ms) or 200
  local stable_frames = tonumber(opts.stable_frames) or 2
  local allow_unknown = opts.allow_unknown == true
  local expected = opts.expected_scenes

  local last_scene = nil
  local last_snapshot = nil
  local streak = 0

  local function scene_allowed(scene)
    if type(expected) == "table" then
      for _, s in ipairs(expected) do
        if s == scene then
          return true
        end
      end
      return false
    end
    if not allow_unknown and scene == "unknown" then
      return false
    end
    return true
  end

  local ok, snap = om.task.wait_until(function()
    local cur = M.capture_and_inspect()
    last_snapshot = cur
    if not scene_allowed(cur.scene) then
      last_scene = nil
      streak = 0
      return false
    end
    if cur.scene == last_scene then
      streak = streak + 1
    else
      last_scene = cur.scene
      streak = 1
    end
    if streak >= stable_frames then
      return cur
    end
    return false
  end, {
    timeout_ms = timeout_ms,
    interval_ms = interval_ms,
    stable_frames = 1,
  })

  if ok and type(snap) == "table" then
    return true, snap
  end
  return false, last_snapshot or { scene = "unknown", lines = {}, activity = nil }
end

--- 关闭获得物品弹窗并确认弹窗消失。
function M.dismiss_reward_popup(back_key, opts)
  opts = type(opts) == "table" and opts or {}
  local key = (type(back_key) == "string" and back_key ~= "") and back_key or "ESC"
  local timeout_ms = tonumber(opts.timeout_ms) or 5000
  local interval_ms = tonumber(opts.interval_ms) or 200

  for attempt = 1, 3 do
    om.task.check_cancelled()
    if attempt == 1 then
      -- 优先点击底部安全空白区域，避免误触其他按钮。
      om.input.click(0.5, 0.90)
    else
      om.input.key_press(key)
    end

    local dismissed = om.task.wait_until(function()
      local snap = M.capture_and_inspect()
      return snap.scene ~= "reward_popup"
    end, {
      timeout_ms = math.floor(timeout_ms / 3) + interval_ms,
      interval_ms = interval_ms,
      stable_frames = 1,
    })
    if dismissed then
      return true
    end
  end
  return false
end

return M
