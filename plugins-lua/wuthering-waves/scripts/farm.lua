-- 鸣潮副本与养成刷取模块：通用副本框架、模拟领域、凝素领域、无音区与培养目标模式。

local base = require("base")
local ui = require("ui")

local M = {}

-- 索拉指南左侧栏图标坐标（1920x1080 归一化参考）
local GUIDE_TAB_MATERIAL_X = 0.041
local GUIDE_TAB_MATERIAL_Y = 0.295

-- 素材获取页左侧类别兜底纵坐标（参考 BaseWWTask.open_boss_book）
local CATEGORY_FALLBACK_X = 0.24
local CATEGORY_FALLBACK_Y = {
  cultivation = 0.21,
  moni = 0.30,
  ningsu = 0.40,
  qiangdi = 0.49,
  zhange = 0.61,
  wuyin = 0.73,
  canxiang = 0.83,
}

-- 副本结算与领奖界面关键词
local SETTLE_KEYWORDS = {
  "重新挑战",
  "再次挑战",
  "领取奖励",
  "退出副本",
  "挑战成功",
  "消耗结晶波片",
  "单倍领取",
  "双倍领取",
  "挑战失败",
}

local RECHALLENGE_KEYWORDS = {
  "重新挑战",
  "再次挑战",
  "重新挑戰",
  "再次挑戰",
}

local EXIT_DOMAIN_KEYWORDS = {
  "退出副本",
  "离开副本",
  "退出",
}

local ENTER_CHALLENGE_KEYWORDS = {
  "单人挑战",
  "开启挑战",
  "开始挑战",
  "进入副本",
}

local TRAVEL_KEYWORDS = {
  "快速旅行",
  "传送",
  "傳送",
}

local PROCEED_KEYWORDS = {
  "直接挑战",
  "前往",
  "追踪",
}

local SIMULATION_TARGET_MAP = {
  ["贝币"] = "贝币",
  ["shell"] = "贝币",
  ["credit"] = "贝币",
  ["共鸣者经验"] = "共鸣者经验",
  ["角色经验"] = "共鸣者经验",
  ["resonator"] = "共鸣者经验",
  ["武器经验"] = "武器经验",
  ["weapon"] = "武器经验",
}

-- 延迟加载战斗模块，保持与 combat.lua 松耦合。
local function load_combat()
  local ok, mod = pcall(require, "combat")
  if ok and type(mod) == "table" and type(mod.run_fight) == "function" then
    return mod
  end
  return nil
end

-- 防误触检查：遇到星声消耗、充值、补充结晶等高危提示立即中断。
local function check_danger(lines)
  local danger = ui.detect_danger_prompt(lines)
  if danger ~= nil then
    error("检测到高风险或消耗提示（" .. tostring(danger) .. "），为防误触已立即停止。")
  end
end

local function is_fast_mode(cfg)
  return (cfg and cfg.step_timeout_ms or 12000) < 5000
end

local function wait_short(cfg, normal_ms)
  local ms = is_fast_mode(cfg) and cfg.sample_interval_ms or normal_ms
  om.task.sleep(ms)
end

local function box_center_y(box)
  return (tonumber(box.y) or 0) + (tonumber(box.h) or 0) * 0.5
end

local function box_center_x(box)
  return (tonumber(box.x) or 0) + (tonumber(box.w) or 0) * 0.5
end

local function normalize_keywords(kw)
  if type(kw) == "table" then
    return kw
  end
  if type(kw) == "string" and kw ~= "" then
    return { kw }
  end
  return {}
end

--- 判断 OCR 行中是否存在副本结算信号。
function M.is_domain_settled(snap)
  if type(snap) ~= "table" or type(snap.lines) ~= "table" then
    return false
  end
  if snap.scene == "reward_popup" then
    return true
  end
  return ui.has_any_text(snap.lines, SETTLE_KEYWORDS, false)
end

--- 从顶部体力条 OCR 文本提取当前波片与上限（仅扫描顶部区域，避免正文数字干扰）。
function M.read_stamina(lines)
  if type(lines) ~= "table" then
    return nil, nil
  end
  -- 第一轮：优先精确匹配 "/240"
  for _, line in ipairs(lines) do
    if type(line) == "table" then
      local y = tonumber(line.y) or 1
      local x = tonumber(line.x) or 0
      if y <= 0.14 and x >= 0.40 then
        local c = ui.compact(line.text)
        local cur = c:match("(%d+)/240")
        if cur ~= nil then
          return tonumber(cur), 240
        end
      end
    end
  end
  -- 第二轮：兼容其他上限或 OCR 偏差，限定上限区间 [60, 480]
  for _, line in ipairs(lines) do
    if type(line) == "table" then
      local y = tonumber(line.y) or 1
      local x = tonumber(line.x) or 0
      if y <= 0.14 and x >= 0.40 then
        local c = ui.compact(line.text)
        local cur, cap = c:match("(%d+)/(%d+)")
        if cur ~= nil and cap ~= nil then
          local cur_n = tonumber(cur)
          local cap_n = tonumber(cap)
          if cur_n ~= nil and cap_n ~= nil and cap_n >= 60 and cap_n <= 480 then
            return cur_n, cap_n
          end
        end
      end
    end
  end
  return nil, nil
end

--- 从顶部体力条 OCR 文本提取备用波片（结晶单质，如 "X/480"、含「结晶单质/备用波片」字样，或体力条左侧独立数字）。
function M.read_backup_stamina(lines)
  if type(lines) ~= "table" then
    return nil
  end
  local stamina_x = nil
  for _, line in ipairs(lines) do
    if type(line) == "table" then
      local y = tonumber(line.y) or 1
      local x = tonumber(line.x) or 0
      if y <= 0.16 and x >= 0.35 then
        local c = ui.compact(line.text)
        local v480 = c:match("(%d+)/480")
        if v480 ~= nil then
          return tonumber(v480)
        end
        if c:find("结晶单质", 1, true) or c:find("备用波片", 1, true) then
          local num = c:match("(%d+)")
          if num ~= nil then return tonumber(num) end
        end
        if c:match("%d+/240") ~= nil then
          stamina_x = x
        end
      end
    end
  end
  -- 顶栏结晶单质通常显示在 X/240 左侧独立数字槽位（0 <= v <= 480）
  if stamina_x ~= nil then
    for _, line in ipairs(lines) do
      if type(line) == "table" then
        local y = tonumber(line.y) or 1
        local x = tonumber(line.x) or 0
        if y <= 0.12 and x >= math.max(0.45, stamina_x - 0.22) and x < stamina_x - 0.03 then
          local c = ui.compact(line.text)
          if c:match("^%d+$") ~= nil then
            local v = tonumber(c)
            if v ~= nil and v >= 0 and v <= 480 then
              return v
            end
          end
        end
      end
    end
  end
  return nil
end

--- 强敌/培养战后顺手吸收附近掉落声骸（1:1 参考 OK-WW CultivationTask.collect_optional_echo）。
local function collect_optional_echo(cfg)
  if is_fast_mode(cfg) then
    return false
  end
  local frame <close> = om.window.capture()
  local hit = ui.find_f_with_text(frame, { "吸收", "吸收声骸", "吸收聲骸" }, { scroll_if_below = true })
  if hit ~= nil then
    om.task.log("info", "战后检测到掉落声骸「" .. tostring(hit.text) .. "」，顺手按 " .. (cfg.interact_key or "F") .. " 吸收")
    om.input.key_press(cfg.interact_key or "F")
    om.task.sleep(700)
    return true
  end
  return false
end

--- 打开索拉指南「素材获取」页并切换到指定左侧类别。
-- cat_keyword: 字符串或关键词数组（如 "模拟领域" / "凝素领域" / "无音清剿"）
-- fallback_y: 未识别到文字时的兜底纵坐标（0~1）
function M.open_material_category(cat_keyword, fallback_y, cfg)
  cfg = cfg or base.read_settings()
  local keywords = normalize_keywords(cat_keyword)

  -- 进副本/切素材获取前先校验队伍健康度，有倒下角色时先传送至信标复活回血。
  base.ensure_team_healthy(cfg)

  om.task.progress("打开索拉指南素材获取页")
  local snap = base.open_f2_book("material", cfg)
  check_danger(snap.lines)

  -- 若当前仍停留在活跃度页或尚未看到素材获取类别，点击左侧素材获取图标页签。
  local material_hints = { "培养目标", "模拟领域", "凝素领域", "讨伐强敌", "战歌重奏", "无音清剿", "残象聚落" }
  if snap.scene == "daily_activity" or not ui.has_any_text(snap.lines, material_hints, false) then
    local mat_tab = ui.find_text(snap.lines, { "素材获取", "周期挑战", "残象" }, false)
    if mat_tab and ui.compact(mat_tab.text):find("素材获取", 1, true) then
      om.task.log("info", "点击索拉指南「素材获取」文字页签")
      om.input.click_box(mat_tab)
    else
      om.task.log("info", "点击索拉指南侧栏图标 2（素材获取）")
      local ok_box, tab_box = pcall(om.asset.box, "guide_tab_material")
      if ok_box and tab_box ~= nil then
        om.input.click_box(tab_box)
      else
        om.input.click(GUIDE_TAB_MATERIAL_X, GUIDE_TAB_MATERIAL_Y)
      end
    end
    wait_short(cfg, 800)
    snap = ui.capture_and_inspect()
    check_danger(snap.lines)
  end

  -- 在左侧类别区（x <= 0.36）通过 OCR 定位目标类别，未命中则回退坐标点击。
  local target_btn = nil
  if #keywords > 0 and type(snap.lines) == "table" then
    for _, line in ipairs(snap.lines) do
      if type(line) == "table" and box_center_x(line) <= 0.36 and ui.has_any_text({ line }, keywords, false) then
        target_btn = line
        break
      end
    end
  end

  if target_btn ~= nil then
    om.task.progress("切换到类别：" .. tostring(target_btn.text))
    om.task.log("info", "OCR 定位到素材类别「" .. tostring(target_btn.text) .. "」，点击切换")
    om.input.click_box(target_btn)
  elseif type(fallback_y) == "number" then
    om.task.progress("按预设坐标切换素材类别")
    om.task.log("info", string.format("未识别到类别文字，回退点击坐标 (%.3f, %.3f)", CATEGORY_FALLBACK_X, fallback_y))
    om.input.click(CATEGORY_FALLBACK_X, fallback_y)
  else
    error("无法定位素材获取类别：" .. table.concat(keywords, "/"))
  end

  wait_short(cfg, 900)
  local after = ui.capture_and_inspect()
  check_danger(after.lines)
  return after
end

--- 在当前列表中查找同行右侧的「直接挑战」/「前往」按钮。
local function find_row_proceed_button(lines, row_y)
  if type(lines) ~= "table" then
    return nil
  end
  local best = nil
  local best_dy = 1.0
  for _, line in ipairs(lines) do
    if type(line) == "table" and box_center_x(line) >= 0.70 and ui.has_any_text({ line }, PROCEED_KEYWORDS, false) then
      local dy = math.abs(box_center_y(line) - row_y)
      if dy <= 0.085 and dy < best_dy then
        best = line
        best_dy = dy
      end
    end
  end
  return best
end

--- 处理点击「前往/直接挑战」后的地图传送与进本/编队界面确认。
function M.handle_travel_and_enter(cfg, opts)
  cfg = cfg or base.read_settings()
  opts = type(opts) == "table" and opts or {}
  local default_timeout = is_fast_mode(cfg)
    and math.max(cfg.step_timeout_ms * 2, 2000)
    or math.max(cfg.step_timeout_ms * 6, 90000)
  local timeout_ms = tonumber(opts.timeout_ms) or default_timeout
  local allow_world_arrival = opts.allow_world_arrival ~= false
  local last_click_at = -1
  local clicked_travel = false
  local clicked_challenge = false

  local ok, result = om.task.wait_until(function()
    local cur = ui.capture_and_inspect()
    check_danger(cur.lines)
    om.task.watch("scene", cur.scene, "当前画面")

    if cur.scene == "monthly_card" then
      base.handle_monthly_card(cur, cfg)
      return false
    end

    local now = os.clock()
    local cooldown = is_fast_mode(cfg) and (cfg.sample_interval_ms / 1000) or 1.2

    -- 1. 编队/进本确认界面优先点击「开启挑战 / 单人挑战」（即使角色卡片上显示 Lv 90 也绝不误判为已进本）
    if cur.scene == "team_select" then
      local challenge_btn = ui.find_text(cur.lines, ENTER_CHALLENGE_KEYWORDS, false)
      if last_click_at < 0 or (now - last_click_at) >= cooldown then
        om.task.progress("确认进入挑战")
        if challenge_btn ~= nil then
          om.task.log("info", "编队界面检测到「" .. tostring(challenge_btn.text) .. "」，点击进入挑战")
          om.input.click_box(challenge_btn)
        else
          om.task.log("info", "编队界面点击右下角「开启挑战」按钮 (0.87, 0.92)")
          om.input.click(0.87, 0.92)
        end
        clicked_challenge = true
        last_click_at = os.clock()
      end
      return false
    end

    -- 2. 已进入大世界或副本场地（优先判定落地，避免把场地内的「开启挑战」F 键提示误当编队按钮点击）
    if allow_world_arrival and base.in_team_and_world(cur) then
      return {
        entered = true,
        clicked_travel = clicked_travel,
        clicked_challenge = clicked_challenge,
        snap = cur,
      }
    end

    -- 2. 检测地图传送按钮（1:1 对齐 OK-WW：优先 fast_travel_custom / gray_teleport 模板，未命中回退 OCR）
    local tf <close> = om.window.capture()
    local tpl_travel = ui.find_travel_btn(tf)
    local travel_btn = tpl_travel or ui.find_text(cur.lines, TRAVEL_KEYWORDS, false)
    if travel_btn ~= nil then
      if last_click_at < 0 or (now - last_click_at) >= cooldown then
        om.task.progress("点击快速旅行传送")
        om.task.log("info", "检测到传送按钮「" .. tostring(travel_btn.text or travel_btn.name) .. "」，点击传送")
        om.input.click_box(travel_btn)
        clicked_travel = true
        last_click_at = os.clock()
      end
      return false
    end

    -- 3. 检测进本 / 编队界面的挑战确认按钮
    local challenge_btn = ui.find_text(cur.lines, ENTER_CHALLENGE_KEYWORDS, false)
    if challenge_btn ~= nil then
      if last_click_at < 0 or (now - last_click_at) >= cooldown then
        om.task.progress("确认进入挑战")
        om.task.log("info", "检测到挑战按钮「" .. tostring(challenge_btn.text) .. "」，点击进入")
        om.input.click_box(challenge_btn)
        clicked_challenge = true
        last_click_at = os.clock()
      end
      return false
    end

    -- 4. 检测传送/进本二次确认弹窗（仅在非危险提示下点击「确认」/「确定」）
    if (clicked_travel or clicked_challenge)
      and ui.has_any_text(cur.lines, { "确认", "确定" }, true)
      and not ui.has_any_text(cur.lines, { "消耗", "购买", "退出" }, false)
    then
      local confirm_btn = ui.find_text(cur.lines, { "确认", "确定" }, true)
      if confirm_btn ~= nil and (last_click_at < 0 or (now - last_click_at) >= cooldown) then
        om.task.log("info", "检测到转场确认弹窗，点击「" .. tostring(confirm_btn.text) .. "」")
        om.input.click_box(confirm_btn)
        last_click_at = os.clock()
        return false
      end
    end

    return false
  end, {
    timeout_ms = timeout_ms,
    interval_ms = cfg.sample_interval_ms,
    stable_frames = 2,
  })

  if not ok or type(result) ~= "table" then
    error("等待传送或进入挑战场景超时，未能确认落地。")
  end
  return result
end

local BOOK_SCROLL_X = 0.973
local BOOK_SCROLL_TOP = 0.230
local BOOK_SCROLL_BOTTOM = 0.8806

local function scroll_material_list(detents)
  pcall(om.input.move, 0.45, 0.35)
  om.task.sleep(40)
  pcall(om.input.scroll, 0.45, 0.35, detents)
end

--- 1:1 参考 OK-WW BaseWWTask.click_on_book_target：点击索拉指南右侧滚动条轨道定位，后台/虚拟桌面下不依赖物理光标位置。
local function jump_book_scrollbar(ratio, cfg)
  local r = math.max(0.0, math.min(1.0, tonumber(ratio) or 0.0))
  local y = BOOK_SCROLL_TOP + (BOOK_SCROLL_BOTTOM - BOOK_SCROLL_TOP) * r
  pcall(om.input.move, BOOK_SCROLL_X, y)
  om.task.sleep(is_fast_mode(cfg) and 10 or 35)
  om.input.click(BOOK_SCROLL_X, y)
  wait_short(cfg, 850)
end

--- 先移动光标悬停再点击，确保虚幻引擎 UMG 按钮在后台窗口消息下正确触发 OnClicked。
local function hover_click_box(box, cfg)
  if type(box) ~= "table" then return end
  local cx = box_center_x(box)
  local cy = box_center_y(box)
  pcall(om.input.move, cx, cy)
  om.task.sleep(is_fast_mode(cfg) and 10 or 60)
  om.input.click_box(box)
end

--- 在右侧列表中按目标名称翻页查找并点击同行「直接挑战」或「前往」，随后完成传送/进本。
-- target_name: 留空或 nil 时选择当前列表首项
-- max_scrolls: 最大翻页次数（默认 8）
function M.find_and_enter_target(target_name, max_scrolls, cfg)
  cfg = cfg or base.read_settings()
  local scrolls = base.clamp_int(max_scrolls, 8, 0, 20)
  local want = type(target_name) == "string" and ui.compact(target_name) or ""
  if want ~= "" and not is_fast_mode(cfg) and scrolls < 8 then
    scrolls = 8
  end

  local function find_matching_row(lines)
    for _, line in ipairs(lines or {}) do
      if type(line) == "table" and box_center_x(line) >= 0.34 and box_center_y(line) >= 0.16 then
        local c = ui.compact(line.text)
        if c:find(want, 1, true) ~= nil then
          return line
        end
      end
    end
    return nil
  end

  for page = 0, scrolls do
    om.task.check_cancelled()
    local snap = ui.capture_and_inspect()
    check_danger(snap.lines)

    if want == "" then
      -- 未指定目标名时，优先点击右侧列表第一个「直接挑战」按钮，没有时再退回首个「前往」。
      local first_direct = nil
      local first_any = nil
      for _, line in ipairs(snap.lines or {}) do
        if type(line) == "table" and box_center_x(line) >= 0.70 and box_center_y(line) >= 0.18
          and box_center_y(line) <= 0.86
          and ui.has_any_text({ line }, PROCEED_KEYWORDS, false)
        then
          local c = ui.compact(line.text)
          if c:find("直接挑战", 1, true) ~= nil or c:find("直接挑戰", 1, true) ~= nil then
            if first_direct == nil or box_center_y(line) < box_center_y(first_direct) then
              first_direct = line
            end
          end
          if first_any == nil or box_center_y(line) < box_center_y(first_any) then
            first_any = line
          end
        end
      end
      local first_btn = first_direct or first_any
      if first_btn ~= nil then
        om.task.progress("选择首项目标进入")
        om.task.log("info", "点击首项操作按钮「" .. tostring(first_btn.text) .. "」")
        hover_click_box(first_btn, cfg)
      else
        om.task.log("info", "未识别到首项按钮文字，回退点击右侧首行操作位 (0.915, 0.310)")
        om.input.click(0.915, 0.310)
      end
      wait_short(cfg, 850)
      if not is_fast_mode(cfg) and first_btn ~= nil then
        local chk = ui.capture_and_inspect()
        if chk.scene == "guide_menu" and ui.has_any_text(chk.lines, { "素材获取", "无音清剿", "凝素领域", "模拟领域", "讨伐强敌", "战歌重奏" }, false) then
          om.task.log("info", "首次点击首项未离开索拉指南，补点一次")
          hover_click_box(first_btn, cfg)
          wait_short(cfg, 850)
        end
      end
      return M.handle_travel_and_enter(cfg)
    end

    -- 在右侧列表区域（x >= 0.34, y >= 0.16）查找目标名称。
    local matched_row = find_matching_row(snap.lines)

    if matched_row ~= nil then
      local row_y = box_center_y(matched_row)
      local proceed_btn = find_row_proceed_button(snap.lines, row_y)
      -- 若目标行贴近列表底部导致右侧按钮被裁切，微调滚动条将其完整露出来。
      if proceed_btn == nil and not is_fast_mode(cfg) and row_y > 0.80 and scrolls > 0 then
        jump_book_scrollbar(math.min(1.0, (page / scrolls) + 0.12), cfg)
        snap = ui.capture_and_inspect()
        check_danger(snap.lines)
        matched_row = find_matching_row(snap.lines) or matched_row
        row_y = box_center_y(matched_row)
        proceed_btn = find_row_proceed_button(snap.lines, row_y)
      end

      om.task.progress("进入目标：" .. tostring(matched_row.text))
      local function click_entry(btn, ry)
        if btn ~= nil then
          om.task.log("info", string.format("命中目标「%s」，点击同行「%s」", matched_row.text, btn.text))
          hover_click_box(btn, cfg)
        else
          local click_y = math.min(0.875, ry + 0.025)
          om.task.log("info", string.format("命中目标「%s」，回退点击同行右侧操作位 (0.915, %.3f)", matched_row.text, click_y))
          pcall(om.input.move, 0.915, click_y)
          om.task.sleep(is_fast_mode(cfg) and 10 or 50)
          om.input.click(0.915, click_y)
        end
      end

      click_entry(proceed_btn, row_y)
      wait_short(cfg, 850)
      if not is_fast_mode(cfg) then
        local chk = ui.capture_and_inspect()
        if chk.scene == "guide_menu" and ui.has_any_text(chk.lines, { "素材获取", "无音清剿", "凝素领域", "模拟领域", "讨伐强敌", "战歌重奏" }, false) then
          local retry_row = find_matching_row(chk.lines) or matched_row
          local retry_y = box_center_y(retry_row)
          local retry_btn = find_row_proceed_button(chk.lines, retry_y) or proceed_btn
          om.task.log("info", "首次点击未离开索拉指南，补点一次目标入口")
          click_entry(retry_btn, retry_y)
          wait_short(cfg, 850)
        end
      end
      return M.handle_travel_and_enter(cfg)
    end

    if page < scrolls then
      local next_page = page + 1
      om.task.progress(string.format("翻页查找目标（%d/%d）", next_page, scrolls))
      if is_fast_mode(cfg) then
        scroll_material_list(-5)
        wait_short(cfg, 650)
      else
        jump_book_scrollbar(next_page / scrolls, cfg)
      end
    end
  end

  error("在列表中翻页后仍未找到目标：" .. tostring(target_name))
end

--- 在场地中央偏右交互区（x >= 0.50, 0.32 <= y <= 0.75）查找 F 键交互提示，避开左上角任务追踪栏的「开启挑战」。
local function find_center_interact_prompt(lines, keywords)
  if type(lines) ~= "table" then
    return nil
  end
  for _, line in ipairs(lines) do
    if type(line) == "table" then
      local cx = box_center_x(line)
      local cy = box_center_y(line)
      if cx >= 0.48 and cy >= 0.30 and cy <= 0.76 and ui.has_any_text({ line }, keywords, false) then
        return line
      end
    end
  end
  return nil
end

--- 判断副本战斗是否已经正式开启（左侧出现「限时击败敌人 / 击败敌人 / 点击放弃」或顶部倒计时）。
local function is_challenge_active(lines)
  if type(lines) ~= "table" then
    return false
  end
  for _, line in ipairs(lines) do
    if type(line) == "table" then
      local cx = box_center_x(line)
      local cy = box_center_y(line)
      if cx <= 0.30 and cy >= 0.15 and cy <= 0.45
        and ui.has_any_text({ line }, { "击败敌人", "擊敗敵人", "点击放弃", "點擊放棄", "剩余波次", "击败所有" }, false)
      then
        return true
      end
      if cx >= 0.40 and cx <= 0.60 and cy <= 0.20 then
        local c = ui.compact(line.text)
        if c:match("%d%d:%d%d:%d%d") or c:match("%d%d:%d%d") then
          return true
        end
      end
    end
  end
  return false
end

--- 判断左上角任务追踪栏是否仍显示「开启挑战」（表示尚未真正开战）。
local function has_left_start_quest(lines)
  if type(lines) ~= "table" then
    return false
  end
  for _, line in ipairs(lines) do
    if type(line) == "table" then
      local cx = box_center_x(line)
      local cy = box_center_y(line)
      if cx <= 0.25 and cy >= 0.15 and cy <= 0.42 and ui.has_any_text({ line }, { "开启挑战", "開啟挑戰" }, false) then
        return true
      end
    end
  end
  return false
end

--- 检查并触发开战交互（F 键）；1:1 参考 OK-WW walk_until_f：
-- 边按住 W 边轮询 pick_up_f 模板，出现即停步并按 F（80ms），再等待确认挑战已真正开启。
local function try_trigger_challenge_start(cfg)
  local max_attempts = is_fast_mode(cfg) and 3 or 5
  local interact_key = cfg.interact_key or "F"
  local fast = is_fast_mode(cfg)

  for attempt = 1, max_attempts do
    om.task.check_cancelled()
    local snap = ui.capture_and_inspect()
    check_danger(snap.lines)
    if not fast and is_challenge_active(snap.lines) then
      om.task.log("info", "检测到副本战斗已在进行中（限时击败敌人/倒计时），直接进入战斗")
      return true
    end
    local ocr_hit = find_center_interact_prompt(snap.lines, { "开启挑战", "开始挑战", "启动" })

    if not snap.has_pick_up_f and ocr_hit == nil then
      if fast then
        om.input.hold_key("W", 180)
        wait_short(cfg, 180)
      else
        -- 参考 OK-WW send_key_and_wait_f：按住 W 直到 pick_up_f 出现立即抬键，避免冲过水晶。
        local walk_key = (attempt >= 3) and "S" or "W"
        local walk_ms = (attempt >= 3) and 800 or 4500
        om.task.log("info", string.format("向 %s 移动靠近开启挑战水晶（第 %d 次）", walk_key, attempt))
        om.input.hold_key(walk_key, walk_ms, function()
          local frame <close> = om.window.capture()
          return ui.find_pick_up_f(frame) == nil
        end)
        om.task.sleep(250)
      end
      snap = ui.capture_and_inspect()
      check_danger(snap.lines)
      if not fast and is_challenge_active(snap.lines) then
        om.task.log("info", "移动过程中检测到副本挑战已开启，直接进入战斗")
        return true
      end
      ocr_hit = find_center_interact_prompt(snap.lines, { "开启挑战", "开始挑战", "启动" })
    end

    if snap.has_pick_up_f or ocr_hit ~= nil then
      om.task.progress("触发开启挑战交互")
      if snap.has_pick_up_f and snap.pick_up_f_box ~= nil then
        om.task.log("info", string.format("模板命中 [F] 交互键（score=%.3f），按 %s（80ms）开战",
          tonumber(snap.pick_up_f_box.score) or 0, interact_key))
      else
        om.task.log("info", "OCR 检测到中心交互提示「开启挑战」，按 " .. interact_key .. " 开战")
      end
      om.input.key_press(interact_key, 80)

      if fast then
        wait_short(cfg, 800)
        return true
      end

      -- 等待最多 2.5 秒确认水晶碎裂开战（[F] 消失且出现击败敌人/倒计时或左上角「开启挑战」消失）。
      local started = om.task.wait_until(function()
        local cur = ui.capture_and_inspect()
        if is_challenge_active(cur.lines) then
          return true
        end
        return (not cur.has_pick_up_f) and (not has_left_start_quest(cur.lines))
      end, {
        timeout_ms = 2500,
        interval_ms = 300,
        stable_frames = 1,
      })
      if started then
        om.task.log("info", "已确认挑战开启，进入自动战斗")
        return true
      end
      om.task.log("warn", "按 " .. interact_key .. " 后 2.5 秒内未确认开战，准备重试")
    end
  end
  return false
end

--- 查找战后领奖晶体上方的悬浮宝箱图标（1:1 参考 OK-WW find_treasure_icon）。
local function find_treasure_icon(frame)
  if frame == nil then
    return nil
  end
  local ok_feat = pcall(om.asset.feature, "treasure_icon")
  if not ok_feat then
    return nil
  end
  local ok, matched = pcall(om.vision.find_template, frame, "treasure_icon", { max_results = 1 })
  if ok and type(matched) == "table" and #matched > 0 then
    return matched[1]
  end
  return nil
end

--- 1:1 参考 OK-WW walk_to_box / walk_to_treasure：先中键回正视角，按 Y 轴迟滞朝 treasure_icon 移动直到命中 [F]。
local function walk_to_treasure(cfg)
  local fast = is_fast_mode(cfg)
  if fast then
    return false
  end
  pcall(om.input.click, 0.5, 0.5, { button = "middle" })
  om.task.sleep(160)
  local deadline = os.clock() + 18.0
  local has_treasure_feat = pcall(om.asset.feature, "treasure_icon")
  local sweep_dirs = { "W", "S", "A", "D", "W", "W" }
  local sweep_idx = 0
  local last_y_dir = nil

  while os.clock() < deadline do
    om.task.check_cancelled()
    local frame <close> = om.window.capture()
    if ui.find_pick_up_f(frame) ~= nil then
      return true
    end

    local next_dir = nil
    local hold_ms = 420
    if has_treasure_feat then
      local icon = find_treasure_icon(frame)
      if icon ~= nil then
        local cx = box_center_x(icon)
        local cy = box_center_y(icon)
        if cx < 0.44 then
          next_dir = "A"
          hold_ms = 260
        elseif cx > 0.56 then
          next_dir = "D"
          hold_ms = 260
        elseif cy > 0.60 or (last_y_dir == "S" and cy > 0.45) then
          next_dir = "S"
          last_y_dir = "S"
          hold_ms = 340
        else
          next_dir = "W"
          last_y_dir = "W"
          hold_ms = 460
        end
      end
    end

    if next_dir == nil then
      sweep_idx = sweep_idx + 1
      if sweep_idx > #sweep_dirs then
        break
      end
      next_dir = sweep_dirs[sweep_idx]
      hold_ms = 900
    end

    om.task.log("info", string.format("寻路靠近领奖晶体：向 %s 移动 %dms", next_dir, hold_ms))
    om.input.hold_key(next_dir, hold_ms, function()
      local f <close> = om.window.capture()
      return ui.find_pick_up_f(f) == nil
    end)
    om.task.sleep(200)
  end

  local final_frame <close> = om.window.capture()
  return ui.find_pick_up_f(final_frame) ~= nil
end

--- 1:1 参考 OK-WW CultivationTask.read_claim_cost：读取领奖弹窗要求的波片消耗。
local function read_claim_cost(lines)
  for _, line in ipairs(lines or {}) do
    if type(line) == "table" then
      local c = ui.compact(line.text)
      local n = c:match("领取奖励需消耗(%d+)点结晶波片") or c:match("消耗(%d+)点结晶波片") or c:match("需消耗(%d+)结晶波片")
      if n ~= nil then
        return tonumber(n)
      end
    end
  end
  return nil
end

--- 1:1 参考 OK-WW CultivationTask.read_remaining_stamina：读取结算页「剩余XXX」波片。
local function read_remaining_stamina(lines)
  for _, line in ipairs(lines or {}) do
    if type(line) == "table" and (tonumber(line.y) or 0) >= 0.80 then
      local c = ui.compact(line.text)
      local n = c:match("^剩余(%d+)$") or c:match("剩余(%d+)")
      if n ~= nil then
        return tonumber(n)
      end
    end
  end
  return nil
end

--- 1:1 参考 OK-WW CultivationTask.result_buttons：检测结算页是否同时存在「退出副本」与「重新挑战」。
local function find_result_buttons(lines)
  local exit_btn = ui.find_text(lines, EXIT_DOMAIN_KEYWORDS, false)
  local rech_btn = ui.find_text(lines, RECHALLENGE_KEYWORDS, false)
  if exit_btn ~= nil and rech_btn ~= nil then
    return exit_btn, rech_btn
  end
  return nil, nil
end

--- 领取副本奖励并严格核对回执；无法核实回执时返回 unknown 停止不重放。
local function claim_domain_reward(opts, cfg)
  local double_claim = opts.double_claim == true
  local expected_cost = tonumber(opts.expected_cost) or nil
  local interact_key = cfg.interact_key or "F"
  local snap = ui.capture_and_inspect()
  check_danger(snap.lines)

  -- 若当前还在场地中未打开领奖框，参照 OK-WW CultivationTask.claim_reward / TacetTask：
  -- 最多尝试 2 次 walk_to_treasure + 按 F（若脚下有掉落声骸，第 1 次按 F 会先吸收声骸，第 2 次即打开波片领奖框）。
  local function is_claim_dialog_open(s)
    if type(s) ~= "table" then return false end
    if s.scene == "reward_popup" then return true end
    if read_claim_cost(s.lines) ~= nil then return true end
    local cf <close> = om.window.capture()
    if ui.has_claim_stamina_sign(cf) then return true end
    return ui.has_any_text(s.lines, { "单倍领取", "双倍领取", "單倍領取", "雙倍領取", "领取奖励", "消耗结晶波片", "点结晶波片" }, false)
  end

  if not is_claim_dialog_open(snap) then
    if not is_fast_mode(cfg) then
      for try_idx = 1, 2 do
        om.task.check_cancelled()
        if is_claim_dialog_open(snap) then
          break
        end
        om.task.progress("寻路靠近领奖晶体")
        local reached = snap.has_pick_up_f or walk_to_treasure(cfg)
        if reached then
          om.task.log("info", string.format("已到达领奖晶体旁，第 %d 次按 %s 打开领奖弹窗", try_idx, interact_key))
          om.input.key_press(interact_key, 80)
          om.task.wait_until(function()
            snap = ui.capture_and_inspect()
            check_danger(snap.lines)
            return is_claim_dialog_open(snap)
          end, {
            timeout_ms = 2500,
            interval_ms = 350,
            stable_frames = 1,
          })
          snap = ui.capture_and_inspect()
          check_danger(snap.lines)
        end
      end
    else
      for attempt = 1, 3 do
        om.task.check_cancelled()
        if snap.has_pick_up_f or ui.has_any_text(snap.lines, { "领取", "奖励", "吸收" }, false) then
          om.task.log("info", "检测到领奖交互提示，按 " .. interact_key .. " 打开领奖界面")
          om.input.key_press(interact_key, 80)
          wait_short(cfg, 900)
          snap = ui.capture_and_inspect()
          check_danger(snap.lines)
          break
        end
        if attempt < 3 then
          om.input.hold_key("W", cfg.sample_interval_ms)
          wait_short(cfg, 300)
          snap = ui.capture_and_inspect()
          check_danger(snap.lines)
        end
      end
    end
  end

  if snap.scene == "reward_popup" then
    om.task.log("info", "已处于奖励弹窗界面，直接确认关闭")
    local dismissed = ui.dismiss_reward_popup(cfg.back_key, {
      timeout_ms = cfg.step_timeout_ms,
      interval_ms = cfg.sample_interval_ms,
    })
    if not dismissed then
      return { status = "unknown", message = "奖励弹窗未能关闭，无法确认后续状态，已停止不重放" }
    end
    return { status = "ok", stamina_after = nil }
  end

  local before_stamina = M.read_stamina(snap.lines)
  local claim_cost = read_claim_cost(snap.lines)
  if claim_cost ~= nil and expected_cost ~= nil and claim_cost ~= expected_cost then
    om.input.key_press(cfg.back_key)
    return {
      status = "unknown",
      message = string.format("领奖弹窗显示消耗 %d 波片，与预期 %d 不符，为防误扣已取消并停止", claim_cost, expected_cost),
    }
  end

  local claim_btn = nil
  if claim_cost ~= nil then
    -- 单一消耗确认弹窗（参考 OK-WW CultivationTask.confirm_single_claim）：点击右侧「确认/确定」。
    local candidates = ui.find_all_text(snap.lines, { "确认", "确定", "確認", "领取奖励", "领取" }, false)
    for _, c in ipairs(candidates) do
      if claim_btn == nil or box_center_x(c) > box_center_x(claim_btn) then
        claim_btn = c
      end
    end
  else
    if double_claim then
      claim_btn = ui.find_text(snap.lines, { "双倍领取", "雙倍領取" }, false)
    end
    if claim_btn == nil then
      claim_btn = ui.find_text(snap.lines, { "单倍领取", "單倍領取", "领取奖励", "领取", "确认" }, false)
    end
  end

  if claim_btn == nil then
    return {
      status = "unknown",
      message = "战斗结束后未定位到领奖按钮，为避免波片状态不明已停止",
    }
  end

  -- 二次防误触：禁止在补充结晶/消耗星声弹窗中点击确认。
  check_danger(snap.lines)
  om.task.progress("点击领取副本奖励：" .. tostring(claim_btn.text))
  om.task.log("info", string.format("点击「%s」（领奖前波片=%s，弹窗消耗=%s，双倍=%s）",
    tostring(claim_btn.text), tostring(before_stamina or "未知"), tostring(claim_cost or "未知"), tostring(double_claim)))
  om.input.click_box(claim_btn)

  -- 核对回执：出现奖励弹窗、波片扣减，或领奖按钮消失且进入重新挑战/退出副本状态。
  local got_receipt, receipt = om.task.wait_until(function()
    local cur = ui.capture_and_inspect()
    check_danger(cur.lines)
    if cur.scene == "reward_popup" then
      return { kind = "popup", snap = cur, stamina_after = read_remaining_stamina(cur.lines) }
    end
    local after_stamina = M.read_stamina(cur.lines) or read_remaining_stamina(cur.lines)
    if before_stamina ~= nil and after_stamina ~= nil and after_stamina < before_stamina then
      return { kind = "stamina_deducted", snap = cur, stamina_after = after_stamina }
    end
    local exit_btn, rech_btn = find_result_buttons(cur.lines)
    local has_post = (exit_btn ~= nil and rech_btn ~= nil)
      or ui.has_any_text(cur.lines, RECHALLENGE_KEYWORDS, false)
      or ui.has_any_text(cur.lines, EXIT_DOMAIN_KEYWORDS, false)
    local still_has_claim = ui.has_any_text(cur.lines, { "单倍领取", "双倍领取", "领取奖励" }, false)
    if has_post and not still_has_claim then
      return { kind = "settled_panel", snap = cur, stamina_after = after_stamina }
    end
    return false
  end, {
    timeout_ms = cfg.step_timeout_ms,
    interval_ms = cfg.sample_interval_ms,
    stable_frames = 1,
  })

  if not got_receipt or type(receipt) ~= "table" then
    return {
      status = "unknown",
      message = "已点击副本领奖但未能核实奖励弹窗或波片扣减回执，为防重复消耗已停止",
    }
  end

  if receipt.kind == "popup" then
    om.task.log("info", "核实到奖励弹窗回执，关闭弹窗")
    local dismissed = ui.dismiss_reward_popup(cfg.back_key, {
      timeout_ms = cfg.step_timeout_ms,
      interval_ms = cfg.sample_interval_ms,
    })
    if not dismissed then
      return {
        status = "unknown",
        message = "收到领奖弹窗但未能关闭，无法确认副本结算状态，已停止",
      }
    end
  end

  return {
    status = "ok",
    stamina_after = receipt.stamina_after,
  }
end

--- 通用副本循环：波片预算校验 -> 开战 -> 战斗 -> 领奖回执核对 -> 重新挑战或退出副本。
-- opts: { maxRuns?, staminaLimit?, reserveStamina?, costPerRun?, doubleClaim?, returnToWorld?, domainLabel? }
function M.run_domain_loop(opts, cfg)
  opts = type(opts) == "table" and opts or {}
  cfg = cfg or base.read_settings()

  local combat = load_combat()
  if combat == nil then
    error("战斗模块 combat.lua 不可用或未导出 run_fight，无法执行副本战斗循环。")
  end

  local max_runs = base.clamp_int(opts.maxRuns, 1, 1, 50)
  local stamina_limit = base.clamp_int(opts.staminaLimit, 0, 0, 2400)
  local reserve_stamina = base.clamp_int(opts.reserveStamina, 0, 0, 240)
  local cost_per_run = base.clamp_int(opts.costPerRun, 40, 20, 120)
  local double_claim = opts.doubleClaim == true
  local return_to_world = opts.returnToWorld ~= false
  local single_cost = double_claim and (cost_per_run * 2) or cost_per_run
  local label = type(opts.domainLabel) == "string" and opts.domainLabel or "副本"

  local runs_done = 0
  local stamina_used = 0
  local recovery_retries = 0
  local max_recovery_retries = base.clamp_int(opts.maxRecoveryRetries, 2, 0, 5)
  local stop_reason = "完成预设轮次"

  om.task.watch("farm_runs", 0, "已完成轮次")
  om.task.watch("stamina_used", 0, "已用波片")

  local round = 1
  while round <= max_runs do
    om.task.check_cancelled()

    -- 1. 核对波片预算（上限与保留量）
    if stamina_limit > 0 and (stamina_used + single_cost) > stamina_limit then
      stop_reason = string.format("已达本次波片上限（%d/%d）", stamina_used, stamina_limit)
      om.task.log("info", stop_reason)
      break
    end

    local pre_snap = ui.capture_and_inspect()
    check_danger(pre_snap.lines)
    local cur_stamina = M.read_stamina(pre_snap.lines)
    if cur_stamina ~= nil then
      om.task.watch("stamina_current", cur_stamina, "当前波片")
      if cur_stamina < single_cost or (cur_stamina - single_cost) < reserve_stamina then
        stop_reason = string.format(
          "当前波片 %d 不足以支付单次消耗 %d 且保留 %d，停止刷取",
          cur_stamina,
          single_cost,
          reserve_stamina
        )
        om.task.log("info", stop_reason)
        break
      end
    end

    -- 2. 开战前准备（1:1 对齐 OK-WW DomainTask vs TacetTask / CultivationTask）：
    -- 仅模拟领域与凝素领域（requireStartInteract ~= false）存在 [F] 开启挑战水晶；
    -- 无音区（TacetTask.py:95-97）、讨伐强敌、战歌重奏、残象聚落进场即直接刷怪，无 [F] 开启交互，直接中键锁敌进入 combat_once(target=True)。
    local actually_in_realm = pre_snap.in_realm == true
    local require_start_f = opts.requireStartInteract ~= false
    local is_open_world_fight = (opts.isOpenWorld == true) and (not actually_in_realm)
    om.task.progress(string.format("%s 第 %d/%d 轮：准备开战", label, round, max_runs))
    if require_start_f then
      local triggered = try_trigger_challenge_start(cfg)
      if not triggered then
        local after_try = ui.capture_and_inspect()
        if not M.is_domain_settled(after_try) then
          error(string.format("%s 第 %d 轮未能定位或触发 [F] 开启挑战交互，已中止以避免原地空挥。", label, round))
        end
      end
    elseif is_fast_mode(cfg) then
      local snap0 = ui.capture_and_inspect()
      if snap0.has_pick_up_f or find_center_interact_prompt(snap0.lines, { "开启挑战", "开始挑战", "启动" }) ~= nil then
        om.input.key_press(cfg.interact_key or "F", 40)
        wait_short(cfg, 200)
      end
    else
      om.task.log("info", string.format("%s 进场无 [F] 开启水晶，直接中键锁敌开战", label))
      om.input.click(0.5, 0.5, { button = "middle" })
      wait_short(cfg, 180)
    end

    -- 3. 执行自动战斗直到副本结算（无音区对齐 TacetTask.clear_tacet_and_reach_reward 支持跨波次续战）
    om.task.progress(string.format("%s 第 %d/%d 轮：战斗中", label, round, max_runs))
    local fight_started_at = os.clock()
    local function build_fight_opts()
      return {
        max_duration_ms = 180000,
        team_preset = opts.teamPreset,
        is_open_world = is_open_world_fight,
        no_target_grace_sec = (not require_start_f) and 9.0 or 6.0,
        keep_fighting_when = function(frame, lines)
          if frame ~= nil and ui.has_challenge_p(frame) then
            return true
          end
          return is_challenge_active(lines)
        end,
        stop_when = function(frame, lines)
          if type(lines) == "table" then
            if M.is_domain_settled({ scene = ui.classify_scene(lines), lines = lines }) then
              return true, "domain_settled"
            end
          end
          -- 开战至少 6 秒后若左上角 [P] 挑战进行中图标已消失，且场地刷出领奖宝箱图标或 [F] 交互键，说明战斗已结束。
          if frame ~= nil and (os.clock() - fight_started_at) >= 6.0
            and not ui.has_challenge_p(frame)
            and not has_left_start_quest(lines)
            and not is_challenge_active(lines)
          then
            if find_treasure_icon(frame) ~= nil then
              return true, "treasure_spawned"
            end
            if ui.find_pick_up_f(frame) ~= nil then
              return true, "reward_interact_f"
            end
          end
          if type(lines) ~= "table" then
            return M.is_domain_settled(ui.capture_and_inspect())
          end
          return false
        end,
      }
    end

    local fight_res = combat.run_fight(build_fight_opts())
    -- 1:1 参考 OK-WW TacetTask.clear_tacet_and_reach_reward：无音区多波次切换时若尚未刷出领奖花且 4s 内重新锁到新波次敌人，同一场地继续战斗。
    if not require_start_f and not is_fast_mode(cfg)
      and type(fight_res) == "table" and fight_res.reason ~= "char_dead"
      and fight_res.reason ~= "treasure_spawned" and fight_res.reason ~= "reward_interact_f" and fight_res.reason ~= "domain_settled"
    then
      local wave_check_deadline = os.clock() + 4.0
      local resumed_wave = false
      while os.clock() < wave_check_deadline do
        om.task.check_cancelled()
        local wf <close> = om.window.capture()
        if find_treasure_icon(wf) ~= nil or ui.find_pick_up_f(wf) ~= nil then
          break
        end
        if type(combat.is_in_combat) == "function" and combat.is_in_combat(wf) then
          resumed_wave = true
          break
        end
        om.input.click(0.5, 0.5, { button = "middle" })
        om.task.sleep(450)
      end
      if resumed_wave then
        om.task.log("info", label .. " 领奖花尚未出现且检测到下一波敌人，继续战斗")
        fight_res = combat.run_fight(build_fight_opts())
      end
    end

    local post_fight = ui.capture_and_inspect()
    check_danger(post_fight.lines)
    om.task.log("info", string.format("%s 第 %d 轮战斗结束（finished=%s, reason=%s, 耗时=%.1fs）",
      label, round, tostring(type(fight_res) == "table" and fight_res.finished),
      tostring(type(fight_res) == "table" and fight_res.reason or "未知"),
      (type(fight_res) == "table" and (tonumber(fight_res.elapsed_ms) or 0) or 0) / 1000))
    if type(fight_res) == "table" and fight_res.reason == "char_dead" then
      om.task.log("warn", string.format("%s 第 %d 轮检测到角色倒下，优先点击取消关闭复苏弹窗并退本传送回血", label, round))
      local cancel_btn = ui.find_text(post_fight.lines, { "取消", "返回" }, false)
      if cancel_btn ~= nil then
        om.input.click_box(cancel_btn)
        wait_short(cfg, 600)
      end
      local after_cancel = ui.capture_and_inspect()
      if after_cancel.scene == "revive_dialog" then
        om.input.key_press(cfg.back_key)
        wait_short(cfg, 600)
      end
      base.teleport_to_heal(cfg)
      -- 1:1 参考 OK-WW DomainTask.farm_domain_with_recovery_loop / TacetTask：复活回血后若配置了重进函数且未超重试上限，自动从 F2 重进继续刷取。
      if type(opts.reenter_fn) == "function" and recovery_retries < max_recovery_retries then
        recovery_retries = recovery_retries + 1
        om.task.log("warn", string.format("%s 角色复活回血完成，第 %d/%d 次从索拉指南重新进本续刷", label, recovery_retries, max_recovery_retries))
        opts.reenter_fn()
        goto continue_round
      end
      error(string.format("%s 第 %d 轮角色倒下，已自动退本并传送至信标复活回血，本次刷取中止。", label, round))
    end
    if ui.has_any_text(post_fight.lines, { "挑战失败", "挑戰失敗" }, false) then
      error(string.format("%s 第 %d 轮挑战失败，已停止后续刷取。", label, round))
    end
    if type(fight_res) == "table" and fight_res.finished == false and not M.is_domain_settled(post_fight) then
      error(string.format("%s 第 %d 轮战斗超时或异常中断（原因：%s）。", label, round, tostring(fight_res.reason or "未知")))
    end

    -- 4. 领取奖励并核对回执（skipClaim 或调试模式 debugSkipClaim 跳过领奖，零波片消耗，用于验证进本/战斗/退出）
    local raw_settings = om.task.settings()
    local debug_skip_claim = type(raw_settings) == "table" and raw_settings.debugSkipClaim == true
    if opts.skipClaim == true or debug_skip_claim then
      om.task.log("info", debug_skip_claim and "[调试模式] debugSkipClaim 已启用：跳过领奖（0 波片消耗），准备退出副本" or "skipClaim 模式：跳过领奖（0 波片消耗），准备退出副本")
      runs_done = runs_done + 1
      om.task.watch("farm_runs", runs_done, "已完成轮次")
      stop_reason = debug_skip_claim and "调试免领奖验证完成（0 波片消耗）" or "skipClaim 验证完成（未消耗波片）"
      break
    end

    if opts.collectOptionalEcho == true then
      collect_optional_echo(cfg)
    end

    local use_double_this_round = double_claim
    if not use_double_this_round and opts.autoDoubleClaim == true then
      local rem_runs = max_runs - runs_done
      local rem_budget = stamina_limit > 0 and (stamina_limit - stamina_used) or 9999
      if rem_runs >= 2 and rem_budget >= (single_cost * 2) then
        use_double_this_round = true
      end
    end

    local claim_res = claim_domain_reward({
      double_claim = use_double_this_round,
      expected_cost = single_cost,
    }, cfg)
    if claim_res.status == "unknown" then
      return {
        status = "unknown",
        runs_done = runs_done,
        stamina_used = stamina_used,
        message = claim_res.message,
      }
    end

    runs_done = runs_done + 1
    stamina_used = stamina_used + single_cost
    om.task.watch("farm_runs", runs_done, "已完成轮次")
    om.task.watch("stamina_used", stamina_used, "已用波片")
    if claim_res.stamina_after ~= nil then
      om.task.watch("stamina_current", claim_res.stamina_after, "当前波片")
    end

    -- 5. 判断是否继续下一轮
    local can_continue = round < max_runs
    if can_continue and stamina_limit > 0 and (stamina_used + single_cost) > stamina_limit then
      can_continue = false
      stop_reason = string.format("已达本次波片上限（%d/%d）", stamina_used, stamina_limit)
    end
    if can_continue and claim_res.stamina_after ~= nil then
      if claim_res.stamina_after < single_cost or (claim_res.stamina_after - single_cost) < reserve_stamina then
        can_continue = false
        stop_reason = string.format("剩余波片 %d 不足下一轮消耗或保留要求", claim_res.stamina_after)
      end
    end

    if can_continue then
      -- 1:1 参考 OK-WW DomainTask.rechallenge_domain / TacetTask.rechallenge_tacet：
      -- 等待结算页淡入「重新挑战」按钮，处理「今日不再提醒 + 确认」弹窗，并等待下一轮场地加载落地后再进入下一轮。
      local rech_btn = nil
      local after_claim = ui.capture_and_inspect()
      check_danger(after_claim.lines)
      rech_btn = ui.find_text(after_claim.lines, RECHALLENGE_KEYWORDS, false)
      if rech_btn == nil and not is_fast_mode(cfg) then
        om.task.wait_until(function()
          after_claim = ui.capture_and_inspect()
          check_danger(after_claim.lines)
          rech_btn = ui.find_text(after_claim.lines, RECHALLENGE_KEYWORDS, false)
          return rech_btn ~= nil
        end, {
          timeout_ms = 6000,
          interval_ms = 400,
          stable_frames = 1,
        })
      end
      if rech_btn ~= nil then
        om.task.progress(string.format("%s 点击重新挑战", label))
        om.task.log("info", "点击「" .. tostring(rech_btn.text) .. "」继续下一轮")
        hover_click_box(rech_btn, cfg)
        wait_short(cfg, 1200)
        -- 处理「重新挑战」可能弹出的非危险二次确认弹窗（勾选今日不再提醒 + 确认）
        if not is_fast_mode(cfg) then
          local c_snap = ui.capture_and_inspect()
          if ui.detect_danger_prompt(c_snap.lines) == nil then
            local c_btn = ui.find_text(c_snap.lines, { "确认", "确定", "確認" }, true)
            if c_btn ~= nil then
              om.input.click(0.49, 0.55)
              om.task.sleep(300)
              hover_click_box(c_btn, cfg)
              wait_short(cfg, 1000)
            end
          end
          -- 等待场地黑屏重载完成并重新回到队伍 HUD，防止黑屏期间提前按 W 或误判状态。
          om.task.wait_until(function()
            local r_snap = ui.capture_and_inspect()
            return base.in_team_and_world(r_snap)
              and not ui.has_any_text(r_snap.lines, RECHALLENGE_KEYWORDS, false)
          end, {
            timeout_ms = 60000,
            interval_ms = 450,
            stable_frames = 2,
          })
          wait_short(cfg, 800)
        end
        round = round + 1
      else
        stop_reason = "未识别到重新挑战按钮，结束循环"
        om.task.log("warn", stop_reason)
        break
      end
    else
      break
    end
    ::continue_round::
  end

  -- 6. 退出副本并返回大世界（若在副本场地内则按 ESC 并确认退出副本）
  if return_to_world then
    local end_snap = ui.capture_and_inspect()
    local exit_btn = ui.find_text(end_snap.lines, EXIT_DOMAIN_KEYWORDS, false)
    if exit_btn ~= nil then
      om.task.progress("点击退出副本")
      om.task.log("info", "点击「" .. tostring(exit_btn.text) .. "」返回大世界")
      om.input.click_box(exit_btn)
      wait_short(cfg, 1200)
    elseif (opts.skipClaim == true or (type(om.task.settings()) == "table" and om.task.settings().debugSkipClaim == true))
      and (end_snap.in_realm == true or opts.isOpenWorld ~= true)
    then
      om.task.progress("按 ESC 退出副本")
      om.input.key_press(cfg.back_key)
      wait_short(cfg, 1000)
      local dlg = ui.capture_and_inspect()
      if dlg.scene == "realm_exit_dialog" or ui.has_any_text(dlg.lines, { "确认离开", "確認離開", "退出副本", "离开副本" }, false) then
        local confirm_btn = ui.find_text(dlg.lines, { "确认", "确定", "確認" }, true)
        if confirm_btn ~= nil and (tonumber(confirm_btn.y) or 0) >= 0.55 then
          om.task.log("info", "确认退出副本：「" .. tostring(confirm_btn.text) .. "」")
          om.input.click_box(confirm_btn)
          wait_short(cfg, 2500)
        else
          om.task.log("info", "点击退出副本右侧确认按钮 (0.65, 0.63)")
          om.input.click(0.65, 0.63)
          wait_short(cfg, 2500)
        end
      end
    end
    base.ensure_main({ esc = true, max_esc_attempts = 6 }, cfg)
  end

  return {
    status = "success",
    runs_done = runs_done,
    stamina_used = stamina_used,
    message = string.format("%s完成：共 %d 轮，消耗波片约 %d（%s）", label, runs_done, stamina_used, stop_reason),
  }
end

--- 统一的任务步骤包装器（处理 cancelled / failed / unknown / skipped / success）。
local function run_step_wrapper(step_id, title, fn)
  om.task.step_begin(step_id, title)
  local ok, outcome = pcall(fn)
  if not ok then
    if om.error_kind(outcome) == "cancelled" then
      om.task.step_end(step_id, "cancelled", "任务已取消")
      error(outcome)
    end
    local msg = tostring(outcome)
    om.task.step_end(step_id, "failed", msg)
    error(outcome)
  end

  if type(outcome) ~= "table" then
    om.task.step_end(step_id, "success", "执行完成")
    return { success = true, message = "执行完成" }
  end

  if outcome.status == "unknown" then
    om.task.mark_unknown(outcome.message)
    return {
      success = false,
      retryable = false,
      message = outcome.message,
    }
  end

  if outcome.status == "skipped" then
    om.task.step_end(step_id, "skipped", outcome.message)
    return {
      success = true,
      message = outcome.message,
    }
  end

  om.task.step_end(step_id, "success", outcome.message)
  return {
    success = true,
    message = outcome.message,
  }
end

--- 导出任务：模拟领域刷取（贝币 / 共鸣者经验 / 武器经验）。
function M.run_farm_simulation(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()

  return run_step_wrapper(step_id, "进入模拟领域刷取", function()
    local ready = om.window.ensure_ready()
    base.require_input_ready(ready)

    local raw_target = type(params.target) == "string" and params.target or "贝币"
    local mapped = SIMULATION_TARGET_MAP[raw_target] or SIMULATION_TARGET_MAP[string.lower(raw_target)] or raw_target

    local function enter_sim()
      M.open_material_category({ "模拟领域", "模擬領域", "模拟领", "产出经验材料" }, CATEGORY_FALLBACK_Y.moni, cfg)
      M.find_and_enter_target(mapped, 4, cfg)
    end
    enter_sim()

    return M.run_domain_loop({
      maxRuns = params.maxRuns,
      staminaLimit = params.staminaLimit,
      reserveStamina = params.reserveStamina,
      costPerRun = 40,
      doubleClaim = params.doubleClaim == true,
      returnToWorld = params.returnToWorld ~= false,
      skipClaim = params.skipClaim == true,
      teamPreset = params.teamPreset,
      reenter_fn = enter_sim,
      domainLabel = "模拟领域(" .. mapped .. ")",
    }, cfg)
  end)
end

--- 导出任务：凝素领域刷取（按材料/副本名）。
function M.run_farm_forgery(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()

  return run_step_wrapper(step_id, "进入凝素领域刷取", function()
    local ready = om.window.ensure_ready()
    base.require_input_ready(ready)

    local target_name = type(params.targetName) == "string" and params.targetName or ""
    local function enter_forgery()
      M.open_material_category({ "凝素领域", "凝素領域", "凝素领", "产出武器及技能材料" }, CATEGORY_FALLBACK_Y.ningsu, cfg)
      M.find_and_enter_target(target_name, 8, cfg)
    end
    enter_forgery()

    return M.run_domain_loop({
      maxRuns = params.maxRuns,
      staminaLimit = params.staminaLimit,
      reserveStamina = params.reserveStamina,
      costPerRun = 40,
      doubleClaim = params.doubleClaim == true,
      returnToWorld = params.returnToWorld ~= false,
      skipClaim = params.skipClaim == true,
      teamPreset = params.teamPreset,
      reenter_fn = enter_forgery,
      domainLabel = target_name ~= "" and ("凝素领域(" .. target_name .. ")") or "凝素领域",
    }, cfg)
  end)
end

--- 导出任务：无音清剿（无音区）刷取（按套装/区域名）。
function M.run_farm_tacet(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()

  return run_step_wrapper(step_id, "进入无音区刷取", function()
    local ready = om.window.ensure_ready()
    base.require_input_ready(ready)

    local target_name = type(params.targetName) == "string" and params.targetName or ""
    local function enter_tacet()
      M.open_material_category({ "无音清剿", "無音清剿" }, CATEGORY_FALLBACK_Y.wuyin, cfg)
      M.find_and_enter_target(target_name, 10, cfg)
    end
    enter_tacet()

    return M.run_domain_loop({
      maxRuns = params.maxRuns,
      staminaLimit = params.staminaLimit,
      reserveStamina = params.reserveStamina,
      costPerRun = 60,
      doubleClaim = params.doubleClaim == true,
      returnToWorld = params.returnToWorld ~= false,
      skipClaim = params.skipClaim == true,
      teamPreset = params.teamPreset,
      requireStartInteract = false,
      isOpenWorld = true,
      reenter_fn = enter_tacet,
      domainLabel = target_name ~= "" and ("无音区(" .. target_name .. ")") or "无音区",
    }, cfg)
  end)
end

--- 判断某行附近是否标注周本剩余收取次数为 0。
local function is_weekly_exhausted_row(lines, row_y)
  for _, line in ipairs(lines or {}) do
    if type(line) == "table" and math.abs(box_center_y(line) - row_y) <= 0.085 then
      local c = ui.compact(line.text)
      if c:find("剩余收取次数:0", 1, true)
        or c:find("剩余收取次数：0", 1, true)
        or c:find("剩余次数0", 1, true)
        or c:find("剩余次数:0", 1, true)
        or c:match("0/3$") ~= nil
      then
        return true
      end
    end
  end
  return false
end

--- 解析培养目标页当前可见的材料缺口与可点击入口。
local function parse_cultivation_entries(lines)
  local entries = {}
  if type(lines) ~= "table" then
    return entries
  end

  local buttons = {}
  for _, line in ipairs(lines) do
    if type(line) == "table" and box_center_x(line) >= 0.65
      and box_center_y(line) >= 0.18 and box_center_y(line) <= 0.85
      and ui.has_any_text({ line }, PROCEED_KEYWORDS, false)
    then
      local btn_c = ui.compact(line.text)
      -- 严禁把「前往查看 / 合鸣图鉴 / 详情」等只读图鉴入口当成可刷取副本！
      local is_view_only = btn_c:find("查看", 1, true) ~= nil
        or btn_c:find("图鉴", 1, true) ~= nil
        or btn_c:find("圖鑑", 1, true) ~= nil
        or btn_c:find("详情", 1, true) ~= nil
        or btn_c:find("詳情", 1, true) ~= nil
      -- 只有「直接挑战」才是可直接进入的副本/强敌/周本/无音区；「前往」仅对免费残象聚落有效（大世界小怪掉落素材的「前往」只是地图追踪，不是副本）。
      local is_direct_challenge = btn_c:find("直接挑战", 1, true) ~= nil or btn_c:find("直接挑戰", 1, true) ~= nil
      if not is_view_only then
        buttons[#buttons + 1] = {
          btn = line,
          is_direct_challenge = is_direct_challenge,
        }
      end
    end
  end

  table.sort(buttons, function(a, b)
    return box_center_y(a.btn) < box_center_y(b.btn)
  end)

  for _, item_b in ipairs(buttons) do
    local btn = item_b.btn
    local y = box_center_y(btn)
    local parts = {}
    for _, line in ipairs(lines) do
      if type(line) == "table" and line ~= btn and box_center_x(line) >= 0.34 and box_center_x(line) < 0.72
        and math.abs(box_center_y(line) - y) <= 0.075
      then
        parts[#parts + 1] = tostring(line.text or "")
      end
    end
    local title = table.concat(parts, " ")
    if title ~= "" then
      entries[#entries + 1] = {
        title = title,
        button = btn,
        row_y = y,
        is_direct_challenge = item_b.is_direct_challenge,
        weekly_exhausted = is_weekly_exhausted_row(lines, y),
      }
    end
  end

  return entries
end

--- 识别培养目标条目的材料类别：weekly_boss / echo_set / skill / ascension / other。
local function classify_cultivation_entry(entry)
  local title = ui.compact(entry and entry.title or "")
  if entry and entry.weekly_exhausted then
    return "weekly_boss"
  end
  if title:find("战歌重奏", 1, true)
    or title:find("戰歌重奏", 1, true)
    or title:find("周本", 1, true)
    or title:find("每周", 1, true)
    or title:find("剩余收取次数", 1, true)
    or title:find("本周剩余", 1, true)
    or title:match("[0-3]/3") ~= nil
  then
    return "weekly_boss"
  end
  if (title:find("共鸣回响", 1, true) or title:find("共鳴回響", 1, true))
    and not title:find("无音区", 1, true)
    and not title:find("無音區", 1, true)
    and not title:find("聚落", 1, true)
  then
    return "echo_codex"
  end
  if title:find("无音区", 1, true)
    or title:find("無音區", 1, true)
    or title:find("无音清剿", 1, true)
    or title:find("無音清剿", 1, true)
    or title:find("残象聚落", 1, true)
    or title:find("殘象聚落", 1, true)
    or title:find("聚落", 1, true)
    or title:find("合鸣", 1, true)
    or title:find("套装", 1, true)
  then
    return "echo_set"
  end
  if title:find("凝素领域", 1, true)
    or title:find("凝素領域", 1, true)
    or title:find("武器", 1, true)
    or title:find("技能", 1, true)
    or title:find("天赋", 1, true)
  then
    return "skill"
  end
  if title:find("讨伐强敌", 1, true)
    or title:find("討伐強敵", 1, true)
    or title:find("角色突破", 1, true)
    or title:find("突破材料", 1, true)
    or title:find("强敌", 1, true)
    or title:find("首领", 1, true)
  then
    return "ascension"
  end
  return "other"
end

-- 1:1 参考 OK-WW CultivationTask.parse_echo_rows：只有含「聚落」且非「产出」开头的行才是免费残象聚落（绝不误匹配「共鸣回响·梦魇亚当」等图鉴条目）。
local function is_free_nest_entry(entry)
  local title = ui.compact(entry and entry.title or "")
  if title:find("^产出") ~= nil or title:find("^產出") ~= nil then
    return false
  end
  return title:find("残象聚落", 1, true) ~= nil
    or title:find("殘象聚落", 1, true) ~= nil
    or title:find("聚落", 1, true) ~= nil
end

local function is_nest_cleared(entry)
  local title = ui.compact(entry and entry.title or "")
  local cur, total = title:match("已击败残象[:：]?(%d+)/(%d+)")
  if cur == nil then
    cur, total = title:match("(%d+)/(%d+)")
  end
  if cur ~= nil and total ~= nil then
    local c, t = tonumber(cur), tonumber(total)
    if c ~= nil and t ~= nil and t > 0 and c >= t then
      return true
    end
  end
  return false
end

local function entry_allowed_by_filters(entry, filters)
  if entry.weekly_exhausted then
    return false, "weekly_exhausted"
  end
  if is_free_nest_entry(entry) and is_nest_cleared(entry) then
    return false, "nest_cleared"
  end
  local kind = entry.kind or classify_cultivation_entry(entry)
  if kind == "echo_codex" then
    return false, "echo_codex"
  end
  -- 非免费聚落条目若按钮为「前往」而非「直接挑战」，且不是无音区/周本/凝素等明确副本，通常是大世界小怪掉落素材追踪，跳过。
  if entry.is_direct_challenge == false and not is_free_nest_entry(entry) then
    local t = ui.compact(entry.title or "")
    if t:find("武器与技能素材", 1, true) ~= nil or t:find("武器與技能素材", 1, true) ~= nil then
      return false, "overworld_drop"
    end
  end
  if kind == "weekly_boss" and not filters.farm_weekly_boss then
    return false, "filtered"
  end
  if kind == "ascension" and not filters.farm_ascension then
    return false, "filtered"
  end
  if kind == "skill" and not filters.farm_skill then
    return false, "filtered"
  end
  if kind == "echo_set" and not filters.farm_echo_set and not (filters.claim_free_nests_first and is_free_nest_entry(entry)) then
    return false, "filtered"
  end
  return true, nil
end

--- 培养目标刷完或周本用尽后，按 overflowMode 自动转刷无音区 / 凝素领域 / 模拟领域。
local function run_cultivation_overflow(opts, cfg)
  local mode = opts.overflow_mode
  if mode ~= "tacet" and mode ~= "forgery" and mode ~= "simulation" then
    return nil
  end

  local remain_runs = base.clamp_int(opts.remain_runs, 0, 0, 50)
  if remain_runs <= 0 then
    return nil
  end

  local cost_per_run = mode == "tacet" and 60 or 40
  local single_cost = opts.double_claim and (cost_per_run * 2) or cost_per_run
  local remain_stamina_limit = base.clamp_int(opts.remain_stamina_limit, 0, 0, 2400)
  if opts.has_stamina_limit and remain_stamina_limit < single_cost then
    om.task.log("info", string.format("剩余波片预算 %d 不足转刷单次消耗 %d，跳过溢出转刷", remain_stamina_limit, single_cost))
    return nil
  end

  local target = type(opts.overflow_target) == "string" and opts.overflow_target or ""
  local domain_label = "无音区"

  if mode == "tacet" then
    om.task.progress("培养目标已尽，转刷无音清剿（无音区）")
    om.task.log("info", "培养目标无可继续刷取项，按溢出策略转刷无音区（目标=" .. (target ~= "" and target or "首项") .. "）")
    M.open_material_category({ "无音清剿", "無音清剿" }, CATEGORY_FALLBACK_Y.wuyin, cfg)
    M.find_and_enter_target(target, 10, cfg)
    domain_label = target ~= "" and ("无音区(" .. target .. ")") or "无音区"
  elseif mode == "forgery" then
    om.task.progress("培养目标已尽，转刷凝素领域")
    om.task.log("info", "培养目标无可继续刷取项，按溢出策略转刷凝素领域（目标=" .. (target ~= "" and target or "首项") .. "）")
    M.open_material_category({ "凝素领域", "凝素領域", "凝素领", "产出武器及技能材料" }, CATEGORY_FALLBACK_Y.ningsu, cfg)
    M.find_and_enter_target(target, 8, cfg)
    domain_label = target ~= "" and ("凝素领域(" .. target .. ")") or "凝素领域"
  elseif mode == "simulation" then
    local raw_target = target ~= "" and target or "贝币"
    local mapped = SIMULATION_TARGET_MAP[raw_target] or SIMULATION_TARGET_MAP[string.lower(raw_target)] or raw_target
    om.task.progress("培养目标已尽，转刷模拟领域")
    om.task.log("info", "培养目标无可继续刷取项，按溢出策略转刷模拟领域（目标=" .. mapped .. "）")
    M.open_material_category({ "模拟领域", "模擬領域", "模拟领", "产出经验材料" }, CATEGORY_FALLBACK_Y.moni, cfg)
    M.find_and_enter_target(mapped, 4, cfg)
    domain_label = "模拟领域(" .. mapped .. ")"
  end

  local is_tacet_ow = (mode == "tacet")
  local res = M.run_domain_loop({
    maxRuns = remain_runs,
    staminaLimit = opts.has_stamina_limit and remain_stamina_limit or 0,
    reserveStamina = opts.reserve_stamina,
    costPerRun = cost_per_run,
    doubleClaim = opts.double_claim,
    returnToWorld = true,
    teamPreset = opts.team_preset,
    domainLabel = domain_label,
    requireStartInteract = not is_tacet_ow,
    isOpenWorld = is_tacet_ow,
  }, cfg)
  res.domain_label = domain_label
  return res
end

--- 导出任务：培养模式（读取「培养目标」缺口；支持分类筛选、免费聚落优先、只读预览与剩余波片溢出转刷）。
function M.run_cultivation(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local target_character = type(params.targetCharacter) == "string" and params.targetCharacter or ""
  local preview_only = params.previewOnly == true
  local max_runs = base.clamp_int(params.maxRuns, 3, 1, 30)
  local stamina_limit = base.clamp_int(params.staminaLimit, 0, 0, 2400)
  local reserve_stamina = base.clamp_int(params.reserveStamina, 0, 0, 240)
  local double_claim = params.doubleClaim == true
  local team_preset = type(params.teamPreset) == "string" and params.teamPreset or "team1"
  local overflow_mode = type(params.overflowMode) == "string" and params.overflowMode or "none"
  local overflow_target = type(params.overflowTarget) == "string" and params.overflowTarget or ""

  local filters = {
    farm_ascension = params.farmAscension ~= false,
    farm_skill = params.farmSkill ~= false,
    farm_weekly_boss = params.farmWeeklyBoss ~= false,
    farm_echo_set = params.farmEchoSet == true,
    claim_free_nests_first = params.claimFreeNestsFirst ~= false,
  }

  return run_step_wrapper(step_id, preview_only and "只读检查培养目标缺口" or "执行培养目标刷取", function()
    local ready = om.window.ensure_ready()
    if not preview_only then
      base.require_input_ready(ready)
    end

    local snap = nil
    if preview_only then
      local cur = ui.capture_and_inspect()
      if ui.has_any_text(cur.lines, { "培养目标", "培養目標", "养成指南", "所需材料" }, false) then
        snap = cur
      end
    end
    if snap == nil then
      base.require_input_ready(ready)
      snap = M.open_material_category({ "培养目标", "培養目標", "养成指南" }, CATEGORY_FALLBACK_Y.cultivation, cfg)
    end

    if target_character ~= "" then
      om.task.log("info", "培养模式指定目标角色：「" .. target_character .. "」")
      if not preview_only then
        local char_btn = ui.find_text(snap.lines, { target_character }, false)
        if char_btn ~= nil then
          om.input.click_box(char_btn)
          wait_short(cfg, 600)
          snap = ui.capture_and_inspect()
          check_danger(snap.lines)
        end
      end
    end

    -- 非只读实机模式下先点击滚动条顶端将右侧列表归位到顶部。
    if not preview_only and not is_fast_mode(cfg) then
      jump_book_scrollbar(0.0, cfg)
      snap = ui.capture_and_inspect()
      check_danger(snap.lines)
    end

    local entries = parse_cultivation_entries(snap.lines)
    -- 实机非只读模式下若开启声骸/免费聚落刷取，沿滚动条向下扫描最多 3 段以收录下方声骸条目（参考 OK-WW CultivationTask.find_echo_row）。
    local did_scroll = false
    if not preview_only and not is_fast_mode(cfg) and (filters.farm_echo_set or filters.claim_free_nests_first) then
      local seen_titles = {}
      for _, e in ipairs(entries) do seen_titles[e.title] = true end
      for _scroll = 1, 3 do
        jump_book_scrollbar(_scroll / 3, cfg)
        did_scroll = true
        local s_snap = ui.capture_and_inspect()
        local more = parse_cultivation_entries(s_snap.lines)
        local added = 0
        for _, e in ipairs(more) do
          if not seen_titles[e.title] then
            seen_titles[e.title] = true
            entries[#entries + 1] = e
            added = added + 1
          end
        end
        if added == 0 and _scroll >= 2 then break end
      end
      jump_book_scrollbar(0.0, cfg)
    end
    local cur_stamina = M.read_stamina(snap.lines)
    local backup_stamina = M.read_backup_stamina(snap.lines)
    if cur_stamina ~= nil then
      om.task.watch("stamina_current", cur_stamina, "当前波片")
    end
    if backup_stamina ~= nil then
      om.task.watch("stamina_backup", backup_stamina, "备用波片")
    end

    local gap_names = {}
    local available = {}
    local skipped_weekly = 0
    local skipped_filtered = 0
    for _, e in ipairs(entries) do
      e.kind = classify_cultivation_entry(e)
      local allowed, reason = entry_allowed_by_filters(e, filters)
      if not allowed then
        if reason == "weekly_exhausted" then
          skipped_weekly = skipped_weekly + 1
          gap_names[#gap_names + 1] = e.title .. "(周本次数已尽)"
        else
          skipped_filtered = skipped_filtered + 1
          gap_names[#gap_names + 1] = e.title .. "(已按设置过滤)"
        end
      else
        available[#available + 1] = e
        gap_names[#gap_names + 1] = e.title
      end
    end

    -- 开启「优先清理免费梦魇/残象聚落」时，将残象聚落条目排到最前。
    if filters.claim_free_nests_first and #available > 1 then
      local prioritized = {}
      local others = {}
      for _, e in ipairs(available) do
        if is_free_nest_entry(e) then
          prioritized[#prioritized + 1] = e
        else
          others[#others + 1] = e
        end
      end
      for _, e in ipairs(others) do
        prioritized[#prioritized + 1] = e
      end
      available = prioritized
    end

    om.task.watch("cultivation_gaps", #entries, "培养缺口项数")
    if preview_only then
      local summary = #entries == 0
        and "培养目标预览：当前未检测到待刷取材料缺口"
        or string.format("培养目标预览：发现 %d 项缺口（跳过周本 0 次 %d 项）：%s",
          #entries, skipped_weekly, table.concat(gap_names, "；"))
      om.task.log("info", summary)
      return {
        status = "success",
        message = summary,
      }
    end

    local total_runs = 0
    local total_stamina = 0
    for idx, item in ipairs(available) do
      om.task.check_cancelled()
      local remain_runs = max_runs - total_runs
      if remain_runs <= 0 then
        break
      end
      local is_nest = is_free_nest_entry(item)
      local remain_stamina_limit = 0
      if not is_nest and stamina_limit > 0 then
        remain_stamina_limit = stamina_limit - total_stamina
        if remain_stamina_limit < 40 then
          break
        end
      end

      -- 滚动扫描后或非首个目标时，实时重新定位按钮坐标（先按标题键匹配当前页，必要时再向下滚轮找到下方声骸/聚落条目）。
      local function normalize_entry_key(t)
        local c = ui.compact(t or "")
        return c:gsub("[%d/／%.:：%-]+", "")
      end
      local want_key = normalize_entry_key(item.title)
      local target_btn = item.button
      if idx > 1 or did_scroll then
        local re_snap = (idx > 1)
          and M.open_material_category({ "培养目标", "培養目標", "养成指南" }, CATEGORY_FALLBACK_Y.cultivation, cfg)
          or ui.capture_and_inspect()
        local function match_live_entry(cur_lines)
          local fresh = parse_cultivation_entries(cur_lines)
          local exact_btn, key_btn, fallback_btn = nil, nil, nil
          for _, f in ipairs(fresh) do
            f.kind = classify_cultivation_entry(f)
            if entry_allowed_by_filters(f, filters) then
              if f.title == item.title then
                exact_btn = f.button
                break
              end
              if key_btn == nil and want_key ~= "" and normalize_entry_key(f.title) == want_key then
                key_btn = f.button
              end
              if fallback_btn == nil and f.kind == item.kind then
                fallback_btn = f.button
              end
            end
          end
          return exact_btn or key_btn, fallback_btn
        end
        local matched_btn, fallback_btn = match_live_entry(re_snap.lines)
        if matched_btn == nil and not is_fast_mode(cfg) then
          for _s = 1, 3 do
            jump_book_scrollbar(_s / 3, cfg)
            local s_snap = ui.capture_and_inspect()
            matched_btn = match_live_entry(s_snap.lines)
            if matched_btn ~= nil then break end
          end
        end
        target_btn = matched_btn or fallback_btn
        if target_btn == nil then
          break
        end
      end

      om.task.progress("培养模式进入：" .. item.title)
      om.task.log("info", string.format("点击培养目标入口「%s」(%.3f, %.3f)", item.title, box_center_x(target_btn), box_center_y(target_btn)))
      hover_click_box(target_btn, cfg)
      wait_short(cfg, 900)
      -- 若仍停留在索拉指南（例如弹性回弹或首次点击仅选中行），重新采集按钮实时坐标后补点一次。
      if not is_fast_mode(cfg) then
        local chk = ui.capture_and_inspect()
        if chk.scene == "guide_menu" and ui.has_any_text(chk.lines, { "培养目标", "培養目標", "素材获取" }, false) then
          local retry_btn = target_btn
          local fresh_chk = parse_cultivation_entries(chk.lines)
          for _, f in ipairs(fresh_chk) do
            f.kind = classify_cultivation_entry(f)
            if entry_allowed_by_filters(f, filters) and (want_key == "" or normalize_entry_key(f.title) == want_key or f.kind == item.kind) then
              retry_btn = f.button
              break
            end
          end
          om.task.log("info", string.format("首次点击未跳转，按最新坐标 (%.3f, %.3f) 补点「直接挑战」", box_center_x(retry_btn), box_center_y(retry_btn)))
          hover_click_box(retry_btn, cfg)
          wait_short(cfg, 800)
        end
      end
      M.handle_travel_and_enter(cfg)

      -- 1:1 对齐 OK-WW CultivationTask：仅凝素领域（武器与技能素材，skill）需要 [F] 开启挑战；讨伐强敌(ascension)、战歌重奏(weekly_boss)、无音区(echo_set)与残象聚落均进场直接刷怪开打。
      local is_open_world_target = is_nest or (item.kind == "echo_set")
      local needs_start_crystal = (item.kind == "skill")
      local item_cost = is_nest and 0
        or ((item.kind == "ascension" or item.kind == "weekly_boss" or item.kind == "echo_set") and 60 or 40)
      local loop_res = M.run_domain_loop({
        maxRuns = is_nest and 1 or remain_runs,
        staminaLimit = is_nest and 0 or remain_stamina_limit,
        reserveStamina = is_nest and 0 or reserve_stamina,
        costPerRun = item_cost,
        doubleClaim = double_claim,
        returnToWorld = true,
        teamPreset = team_preset,
        domainLabel = "培养(" .. item.title .. ")",
        skipClaim = is_nest,
        requireStartInteract = needs_start_crystal,
        isOpenWorld = is_open_world_target,
        collectOptionalEcho = (item.kind == "ascension"),
      }, cfg)

      if loop_res.status == "unknown" then
        return loop_res
      end
      total_runs = total_runs + (loop_res.runs_done or 0)
      total_stamina = total_stamina + (loop_res.stamina_used or 0)
    end

    -- 培养目标全部刷完或仅有周本 0/3 项时，按 overflowMode 自动转刷剩余波片。
    local overflow_note = ""
    local remain_runs = max_runs - total_runs
    local remain_stamina_limit = stamina_limit > 0 and math.max(0, stamina_limit - total_stamina) or 0
    if overflow_mode ~= "none" and remain_runs > 0 then
      local overflow_res = run_cultivation_overflow({
        overflow_mode = overflow_mode,
        overflow_target = overflow_target,
        remain_runs = remain_runs,
        has_stamina_limit = stamina_limit > 0,
        remain_stamina_limit = remain_stamina_limit,
        reserve_stamina = reserve_stamina,
        double_claim = double_claim,
        team_preset = team_preset,
      }, cfg)
      if type(overflow_res) == "table" then
        if overflow_res.status == "unknown" then
          return overflow_res
        end
        local ov_runs = overflow_res.runs_done or 0
        local ov_stamina = overflow_res.stamina_used or 0
        total_runs = total_runs + ov_runs
        total_stamina = total_stamina + ov_stamina
        overflow_note = string.format("；已转刷%s %d 轮", tostring(overflow_res.domain_label or overflow_mode), ov_runs)
      end
    end

    if #available == 0 and total_runs == 0 then
      return {
        status = "skipped",
        message = string.format(
          "培养目标无可刷取项（检测到 %d 项，跳过周本 0 次 %d 项，过滤 %d 项），已跳过",
          #entries,
          skipped_weekly,
          skipped_filtered
        ),
      }
    end

    return {
      status = "success",
      message = string.format(
        "培养目标刷取完成：共 %d 轮，消耗波片约 %d（跳过周本 0 次 %d 项%s）",
        total_runs,
        total_stamina,
        skipped_weekly,
        overflow_note
      ),
    }
  end)
end

return M
