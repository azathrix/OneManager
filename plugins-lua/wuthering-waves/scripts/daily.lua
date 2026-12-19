-- 鸣潮核心任务模块：只读检查画面、自动登录进大世界、领取日常活跃度奖励、返回大世界。

local base = require("base")
local Labels = require("labels")
local ui = require("ui")

local M = {}

local function mono_sec()
  return om.task.monotonic_ms() / 1000.0
end

-- 1:1 对应 OK-WW DailyTask.py 额外任务常量。
local CHECK_WEEKLY_GARDEN = "Check Weekly Garden"
local AUTO_FARM_NIGHTMARE_NEST = "Auto Farm all Nightmare Nest"
local MERGE_ECHO_IF_DISCARDED_OVER_1000 = "Merge Echo If discarded > 1000"
local TELEPORT_AND_FARM_4C_ECHO = "Teleport and Farm 4C Echo"

-- 1:1 对应 OK-WW EchoBoxMixin.py 常量。
local ECHO_BOX_FEATURES = {
  Labels.echo_box_item_1,
  Labels.echo_box_item_2,
  Labels.echo_box_item_3,
  Labels.echo_box_item_4,
  Labels.echo_box_item_5,
  Labels.echo_box_item_6,
  Labels.echo_box_item_7,
  Labels.echo_box_item_1_selected,
}
local ECHO_BOX_SPECIAL_FEATURES = {
  Labels.echo_box_special_normal,
  Labels.echo_box_special_hover,
  Labels.echo_box_special_selected,
}
local ECHO_BOX_GAME_TEXT = {
  zh_CN = {
    special = { "特殊" },
    use = { "使用" },
    confirm = { "确认" },
    cancel = { "取消" },
    quantity = { "使用数目" },
    reward = { "点击空白处继续" },
  },
  zh_TW = {
    special = { "特殊" },
    use = { "使用" },
    confirm = { "確認", "确认" },
    cancel = { "取消" },
    quantity = { "使用數目", "使用数目" },
    reward = { "點擊空白處繼續", "点击空白处继续" },
  },
  en_US = {
    special = { "Special" },
    use = { "Use" },
    confirm = { "Confirm" },
    cancel = { "Cancel" },
    quantity = { "Quantity to Use", "Quantity", "Use Amount", "Use Quantity", "Amount" },
    reward = {
      "Click anywhere to continue",
      "Click anywhere to close",
      "Tap anywhere to continue",
      "Tap anywhere to close",
      "Click the blank area to continue",
      "Click the blank space to continue",
      "Click to Continue",
    },
  },
}

local function check_danger(lines)
  local danger = ui.detect_danger_prompt(lines)
  if danger ~= nil then
    error("检测到确认或消耗提示（" .. tostring(danger) .. "），为防误触已立即停止。")
  end
end

local function select_next_claim_target(activity, claim_tasks, claim_milestones)
  if not activity then
    return nil, nil
  end
  if (claim_tasks or claim_milestones) and #activity.all_claim_buttons > 0 then
    return activity.all_claim_buttons[1], "全部领取"
  end
  if claim_tasks and #activity.task_claim_buttons > 0 then
    return activity.task_claim_buttons[1], "日常任务奖励"
  end
  if claim_milestones and #activity.milestone_claim_buttons > 0 then
    return activity.milestone_claim_buttons[1], "活跃度里程碑奖励"
  end
  return nil, nil
end

local function count_enabled_claimables(activity, claim_tasks, claim_milestones)
  if not activity then
    return 0
  end
  local count = 0
  if claim_tasks or claim_milestones then
    count = count + #activity.all_claim_buttons
  end
  if claim_tasks then
    count = count + #activity.task_claim_buttons
  end
  if claim_milestones then
    count = count + #activity.milestone_claim_buttons
  end
  return count
end

--- 任务 1：只读检查画面（绝不调用任何 om.input.*）。
function M.run_check_window(step_id, _params)
  local summary = ""
  om.task.step(step_id, function()
    local ready = om.window.ensure_ready()
    om.task.watch("capture_backend", ready.capture_backend, "采集后端")
    om.task.watch("input_backend", ready.input_backend, "输入后端")
    om.task.watch("can_input", ready.can_input, "后台输入可用")

    local snap = ui.capture_and_inspect()
    om.task.watch("scene", snap.scene, "当前画面")
    om.task.watch("in_team_badges", snap.in_team_badges or 0, "大世界队标命中")
    om.task.watch("in_realm", snap.in_realm == true, "位于副本内")
    om.task.watch("has_pick_up_f", snap.has_pick_up_f == true, "命中F交互键")
    if type(snap.badge_scores) == "table" then
      for name, score in pairs(snap.badge_scores) do
        om.task.log("debug", string.format("模板命中 %s：score=%.3f", name, tonumber(score) or 0))
      end
    end
    if type(snap.lines) == "table" then
      local texts = {}
      for i = 1, math.min(#snap.lines, 12) do
        texts[#texts + 1] = tostring(snap.lines[i].text or "")
      end
      om.task.log("debug", "OCR 行数=" .. tostring(#snap.lines) .. "：" .. table.concat(texts, " | "))
    end

    if snap.activity ~= nil then
      om.task.watch("activity", snap.activity.score or -1, "当前活跃度")
      om.task.watch("claimable", snap.activity.claimable_count, "可领数量")
      om.task.watch("claimed", snap.activity.claimed_count, "已领数量")
      summary = string.format(
        "只读检查完成：场景=%s，活跃度=%s，可领=%d，已领=%d",
        snap.scene,
        tostring(snap.activity.score or "未知"),
        snap.activity.claimable_count,
        snap.activity.claimed_count
      )
    else
      om.task.watch("activity", "未在活跃度页", "当前活跃度")
      summary = string.format("只读检查完成：场景=%s（窗口 %dx%d）", snap.scene, ready.width, ready.height)
    end
    om.task.log("info", summary)
  end)

  return {
    success = true,
    message = summary,
  }
end

--- 任务 2：自动登录进大世界（等待加载、处理隐私协议与登录界面、关闭月卡弹窗，直到进入大世界）。
function M.run_auto_login(step_id, _params)
  local cfg = base.read_settings()
  local summary = ""

  om.task.step(step_id, function()
    local ready = om.window.ensure_ready()
    om.task.watch("capture_backend", ready.capture_backend, "采集后端")
    om.task.watch("input_backend", ready.input_backend, "输入后端")
    base.require_input_ready(ready)

    base.ensure_main({ esc = true }, cfg)
    M.leave_realm_after_login(cfg)
    summary = "已自动登录并进入大世界"
    om.task.log("info", summary)
  end)

  return {
    success = true,
    message = summary,
  }
end

--- 1:1 参考 OK-WW DailyTask.leave_realm_after_login：登录后若停留在副本内先安全退回大世界，残留确认弹窗按返回键关闭而非盲点确认。
function M.leave_realm_after_login(cfg, timeout_ms)
  cfg = cfg or base.read_settings()
  local deadline = mono_sec() + ((tonumber(timeout_ms) or 20000) / 1000.0)
  while mono_sec() < deadline do
    om.task.check_cancelled()
    local snap = ui.capture_and_inspect()
    if snap.scene == "daily_activity" or snap.scene == "guide_menu" then
      return false
    end
    if snap.in_realm or snap.scene == "realm_exit_dialog" then
      om.task.log("info", "登录后检测到位于副本内，先安全退出返回大世界")
      base.esc_world_confirm(snap.scene ~= "realm_exit_dialog", cfg)
      return true
    end
    if base.in_team_and_world(snap) then
      return false
    end
    local f <close> = om.window.capture()
    if ui.find_confirm_btn(f) ~= nil then
      om.task.log("info", "登录后检测到弹窗遮挡主界面，按返回键关闭")
      base.back(2000)
    else
      om.task.sleep(math.min(cfg.sample_interval_ms or 500, 600))
    end
  end
  om.task.log("info", "登录后未检测到副本或世界图标，继续执行后续流程")
  return false
end

--- 1:1 移植自 OK-WW EchoBoxMixin.py：严格通过 12 张模板 + 双帧核验 + 数量=1 检查 + 消耗复核开 1 个声骸箱。
-- 返回: { status = "used" | "skipped" | "unknown", message = string }
local function echo_box_text(lang, key)
  local table_lang = ECHO_BOX_GAME_TEXT[lang]
  return table_lang and table_lang[key] or nil
end

local function is_special_inventory(lang)
  local pats = echo_box_text(lang, "special")
  if pats == nil then return false end
  local f <close> = om.window.capture()
  local lines = om.vision.ocr(f, { box = { x = 0.05, y = 0.035, w = 0.17, h = 0.05 } })
  for _, line in ipairs(lines or {}) do
    local c = ui.compact(line.text)
    for _, pat in ipairs(pats) do
      if c:find(pat, 1, true) == 1 then
        local rest = c:sub(#pat + 1)
        if rest == "" or rest:match("^[0-9]") then
          return true
        end
      end
    end
  end
  return false
end

local function echo_box_scroll_sidebar(x, y)
  pcall(om.input.move, x, y)
  om.task.sleep(200)
  local ok_s, err_s = pcall(function()
    om.input.mouse_down(x, y)
    om.task.sleep(200)
    om.input.scroll(x, y, -4)
    om.task.sleep(300)
  end)
  pcall(om.input.mouse_up, x, y)
  if not ok_s then
    error(err_s)
  end
end

local function open_special_inventory(cfg, lang)
  local step_timeout = math.max(cfg.step_timeout_ms or 10000, 10000)
  om.task.log("info", "打开背包并定位特殊分类页签")
  om.input.key_press(cfg.bag_key or "B", 80)
  om.task.sleep(1000)
  local sidebar = { x = 0.015, y = 0.10, w = 0.055, h = 0.85 }

  local function locate_special()
    local f <close> = om.window.capture()
    for _, feat in ipairs(ECHO_BOX_SPECIAL_FEATURES) do
      local ok_m, hits = pcall(om.vision.find_template, f, feat, {
        box = sidebar,
        threshold = 0.85,
        use_gray_scale = true,
        max_results = 1,
      })
      if ok_m and type(hits) == "table" and #hits > 0 then
        return hits[1]
      end
    end
    return nil
  end

  local ok_t, target = om.task.wait_until(function()
    return locate_special() or false
  end, { timeout_ms = 2000, interval_ms = 200, stable_frames = 1 })

  if not ok_t or type(target) ~= "table" then
    local ok_a, anchor = om.task.wait_until(function()
      local f <close> = om.window.capture()
      local ok_m, hits = pcall(om.vision.find_template, f, Labels.echo_box_sidebar_anchor, {
        box = sidebar,
        threshold = 0.6,
        use_gray_scale = true,
        max_results = 1,
      })
      if ok_m and type(hits) == "table" and #hits > 0 then
        return hits[1]
      end
      return false
    end, { timeout_ms = step_timeout, interval_ms = 250, stable_frames = 1 })
    if not ok_a or type(anchor) ~= "table" then
      error("未能在背包侧栏定位锚点（echo_box_sidebar_anchor）")
    end
    local ax = anchor.x + anchor.w * 0.5
    local ay = anchor.y + anchor.h * 0.5
    for _ = 1, 10 do
      om.task.check_cancelled()
      echo_box_scroll_sidebar(ax, ay)
      om.task.sleep(300)
      target = locate_special()
      if target ~= nil then
        break
      end
    end
  end

  if type(target) ~= "table" then
    error("未能在背包侧栏找到特殊分类页签")
  end
  om.input.click_box(target, { hold_ms = 150 })
  om.task.sleep(500)
  local ok_spec = om.task.wait_until(function()
    return is_special_inventory(lang)
  end, { timeout_ms = step_timeout, interval_ms = 300, stable_frames = 1 })
  if not ok_spec then
    error("点击特殊页签后未确认进入特殊背包页")
  end
end

local function find_visible_echo_boxes()
  local area = { x = 0.085, y = 0.12, w = 0.545, h = 0.735 }
  local matches = {}
  local f <close> = om.window.capture()
  for _, feat in ipairs(ECHO_BOX_FEATURES) do
    local ok_m, hits = pcall(om.vision.find_template, f, feat, {
      box = area,
      threshold = 0.88,
      max_results = 12,
    })
    if ok_m and type(hits) == "table" then
      for _, h in ipairs(hits) do
        h.name = feat
        matches[#matches + 1] = h
      end
    end
  end
  table.sort(matches, function(a, b) return (tonumber(a.score) or 0) > (tonumber(b.score) or 0) end)
  local unique = {}
  for _, box in ipairs(matches) do
    local dup = false
    for _, other in ipairs(unique) do
      if math.abs(box.x - other.x) < (box.w * 0.5) and math.abs(box.y - other.y) < (box.h * 0.5) then
        dup = true
        break
      end
    end
    if not dup then
      unique[#unique + 1] = box
    end
  end
  table.sort(unique, function(a, b)
    local ra = math.floor((a.y / 0.196) + 0.5)
    local rb = math.floor((b.y / 0.196) + 0.5)
    if ra ~= rb then return ra < rb end
    return a.x < b.x
  end)
  return unique
end

local function echo_box_quantity_region(target)
  -- 基准 2048x1152，模板裁剪 130x115，数量区相对偏移 (-5, 122)，尺寸 (150, 39)，归一化后宽高比自动消去。
  local sx = target.w / 130.0
  local sy = target.h / 115.0
  local x = math.max(0.0, math.min(1.0, target.x - 5.0 * sx))
  local y = math.max(0.0, math.min(1.0, target.y + 122.0 * sy))
  local w = math.max(0.001, math.min(1.0 - x, 150.0 * sx))
  local h = math.max(0.001, math.min(1.0 - y, 39.0 * sy))
  return { x = x, y = y, w = w, h = h }
end

local function verify_echo_box_consumption(original_name, original_count, current_name, current_count)
  if original_count == 1 then
    if current_name ~= original_name then
      return true
    end
    if current_count == 1 then
      return false
    end
  elseif current_name == original_name then
    if current_count == original_count - 1 then
      return true
    end
    if current_count == original_count then
      return false
    end
  end
  error("ECHO_BOX_UNCERTAIN:声骸箱消耗结果异常，请先检查背包，严禁重试")
end

local function read_echo_box_item(lang, quantity_box, original_name, original_count, timeout_ms)
  local previous_name, previous_count = nil, nil
  local repeats = 0
  local ok_v, val = om.task.wait_until(function()
    local cur_name, cur_count = nil, nil
    if is_special_inventory(lang) then
      local f <close> = om.window.capture()
      local titles = om.vision.ocr(f, { box = { x = 0.69, y = 0.10, w = 0.29, h = 0.07 }, threshold = 0.8 })
      table.sort(titles or {}, function(a, b)
        if (a.y or 0) ~= (b.y or 0) then return (a.y or 0) < (b.y or 0) end
        return (a.x or 0) < (b.x or 0)
      end)
      local parts = {}
      for _, ln in ipairs(titles or {}) do
        local c = ui.compact(ln.text)
        if c ~= "" then parts[#parts + 1] = c end
      end
      local title = table.concat(parts, "")
      if title ~= "" and (title:match("[%a\128-\255]") ~= nil) then
        if original_count == 1 and title ~= original_name then
          cur_name, cur_count = title, nil
        else
          local counts = om.vision.ocr(f, { box = quantity_box, threshold = 0.8 })
          if type(counts) == "table" and #counts == 1 then
            local cs = ui.compact(counts[1].text)
            if cs:match("^%d+$") then
              local n = tonumber(cs)
              if n ~= nil and n > 0 then
                cur_name, cur_count = title, n
              end
            end
          end
        end
      end
    end
    if cur_name ~= nil and cur_name == previous_name and cur_count == previous_count then
      repeats = repeats + 1
    else
      repeats = 1
      previous_name, previous_count = cur_name, cur_count
    end
    if cur_name == nil or repeats < 2 then
      return false
    end
    if original_count ~= nil and not verify_echo_box_consumption(original_name, original_count, cur_name, cur_count) then
      return false
    end
    return { name = cur_name, count = cur_count }
  end, { timeout_ms = timeout_ms, interval_ms = 250, stable_frames = 1 })

  if not ok_v or type(val) ~= "table" then
    if original_count ~= nil then
      error("ECHO_BOX_UNCERTAIN:声骸箱消耗核验超时，请先检查背包，严禁重试")
    end
    error("未能稳定读取声骸箱名称与数量，未执行开箱")
  end
  return val.name, val.count
end

local function click_echo_box_text(lang, key, region, timeout_ms)
  local pats = echo_box_text(lang, key)
  local ok_b, boxes = om.task.wait_until(function()
    local f <close> = om.window.capture()
    local lines = om.vision.ocr(f, { box = region })
    local hits = {}
    for _, ln in ipairs(lines or {}) do
      local c = ui.compact(ln.text):lower()
      for _, pat in ipairs(pats) do
        if c == ui.compact(pat):lower() then
          hits[#hits + 1] = ln
          break
        end
      end
    end
    if #hits > 0 then
      return hits
    end
    return false
  end, { timeout_ms = timeout_ms, interval_ms = 200, stable_frames = 1 })
  if not ok_b or type(boxes) ~= "table" or #boxes ~= 1 then
    error("未能唯一定位声骸箱按钮：" .. tostring(key))
  end
  om.input.click_box(boxes[1], { hold_ms = 150 })
  om.task.sleep(300)
end

local function matches_quantity_one(text, lang)
  local c = ui.compact(text):lower()
  local pats = echo_box_text(lang, "quantity") or {}
  for _, pat in ipairs(pats) do
    local p = ui.compact(pat):lower()
    if c == (p .. ":1") or c == (p .. "：1") then
      return true
    end
  end
  return false
end

local function try_open_echo_box_for_daily(cfg)
  local lang = base.game_lang()
  if ECHO_BOX_GAME_TEXT[lang] == nil then
    om.task.log("info", "当前游戏语言不支持声骸箱识别，跳过：" .. tostring(lang))
    return { status = "skipped", message = "unsupported_lang" }
  end
  local step_timeout = math.max(cfg.step_timeout_ms or 10000, 10000)

  local ok_open, open_err = pcall(function()
    base.ensure_main({ esc = true }, cfg)
    open_special_inventory(cfg, lang)
  end)
  if not ok_open then
    if om.error_kind(open_err) == "cancelled" then error(open_err) end
    om.task.log("warn", "打开背包特殊页失败，跳过声骸箱补活跃度：" .. tostring(open_err))
    return { status = "skipped", message = tostring(open_err) }
  end

  local matches = find_visible_echo_boxes()
  if #matches == 0 then
    om.task.sleep(500)
    matches = find_visible_echo_boxes()
  end
  if #matches == 0 then
    om.task.log("info", "背包当前页未匹配到声骸箱模板，跳过补活跃度")
    pcall(base.ensure_main, { esc = true }, cfg)
    return { status = "skipped", message = "no_box" }
  end

  local target = matches[1]
  om.task.log("debug", string.format("命中声骸箱模板 %s (x=%.3f, y=%.3f)", tostring(target.name), target.x, target.y))
  om.input.click_box(target, { hold_ms = 150 })
  om.task.sleep(500)
  local quantity_box = echo_box_quantity_region(target)

  local ok_read, orig_name_or_err, orig_count = pcall(read_echo_box_item, lang, quantity_box, nil, nil, step_timeout)
  if not ok_read then
    if om.error_kind(orig_name_or_err) == "cancelled" then error(orig_name_or_err) end
    om.task.log("warn", "读取声骸箱数量失败，未执行开箱：" .. tostring(orig_name_or_err))
    pcall(base.ensure_main, { esc = true }, cfg)
    return { status = "skipped", message = tostring(orig_name_or_err) }
  end
  local orig_name = orig_name_or_err

  -- 点击使用并严格核验数目为 1（确认发送前若失败仍可安全跳过）。
  local ok_prep, prep_err = pcall(function()
    click_echo_box_text(lang, "use", { x = 0.76, y = 0.87, w = 0.22, h = 0.09 }, step_timeout)
    local ok_q = om.task.wait_until(function()
      local f <close> = om.window.capture()
      local lines = om.vision.ocr(f, { box = { x = 0.35, y = 0.53, w = 0.30, h = 0.06 } })
      for _, ln in ipairs(lines or {}) do
        if matches_quantity_one(ln.text, lang) then
          return true
        end
      end
      return false
    end, { timeout_ms = step_timeout, interval_ms = 200, stable_frames = 1 })
    if not ok_q then
      error("未检测到使用数目为 1，取消开箱")
    end
  end)
  if not ok_prep then
    if om.error_kind(prep_err) == "cancelled" then error(prep_err) end
    om.task.log("warn", "声骸箱开箱前校验未通过，未发送确认：" .. tostring(prep_err))
    pcall(base.ensure_main, { esc = true }, cfg)
    return { status = "skipped", message = tostring(prep_err) }
  end

  -- 确认只发送一次；发送后任何识别失败均上报 unknown，禁止重试。
  local ok_use, use_err = pcall(function()
    click_echo_box_text(lang, "confirm", { x = 0.60, y = 0.69, w = 0.19, h = 0.07 }, step_timeout)
    click_echo_box_text(lang, "reward", { x = 0.22, y = 0.85, w = 0.56, h = 0.08 }, step_timeout)
    if orig_count > 1 then
      click_echo_box_text(lang, "cancel", { x = 0.20, y = 0.69, w = 0.20, h = 0.07 }, step_timeout)
    end
    read_echo_box_item(lang, quantity_box, orig_name, orig_count, step_timeout)
  end)
  if not ok_use then
    if om.error_kind(use_err) == "cancelled" then error(use_err) end
    local msg = "声骸箱确认后结果待核实，请先检查背包，严禁重试：" .. tostring(use_err)
    om.task.log("error", msg)
    return { status = "unknown", message = msg }
  end

  om.task.log("info", "已开启 1 个声骸箱并核验数量减一")
  pcall(base.ensure_main, { esc = true }, cfg)
  return { status = "used", message = "已开启 1 个声骸箱" }
end

--- 1:1 对应 OK-WW DailyTask.battle_pass_open / claim_battle_pass。
local function battle_pass_open()
  local f <close> = om.window.capture()
  if ui.is_in_team(f) or base.in_world(f) then
    return false
  end
  local lines = om.vision.ocr(f, { box = { x = 0.20, y = 0.13, w = 0.12, h = 0.09 } })
  for _, ln in ipairs(lines or {}) do
    if ui.compact(ln.text):match("%d+") then
      return true
    end
  end
  return false
end

function M.claim_battle_pass(cfg)
  cfg = cfg or base.read_settings()
  om.task.log("info", "打开先约电台尝试领取日常/周常电台奖励")
  om.input.key_down("ALT")
  local ok_click, err_click = pcall(function()
    om.task.sleep(50)
    om.input.click(0.86, 0.05)
  end)
  pcall(om.input.key_up, "ALT")
  if not ok_click then error(err_click) end

  local opened = om.task.wait_until(battle_pass_open, { timeout_ms = 10000, interval_ms = 250, stable_frames = 2 })
  if opened then
    om.input.click(0.04, 0.30)
    om.task.sleep(1000)
    om.input.click(0.68, 0.91)
    om.task.sleep(3000)
    om.input.click(0.04, 0.17)
    om.task.sleep(2000)
    om.input.click(0.68, 0.91)
    om.task.sleep(2000)
    om.task.wait_until(battle_pass_open, { timeout_ms = 10000, interval_ms = 250, stable_frames = 2 })
  else
    om.task.log("warn", "未检测到先约电台页面，跳过领取")
  end
  base.ensure_main({ esc = true }, cfg)
  return opened == true
end

--- 1:1 对应 OK-WW DailyTask.run_additional_tasks（按需 lazy require 避免循环依赖）。
local function run_additional_tasks(step_id, additional_tasks, cfg)
  if type(additional_tasks) ~= "table" or #additional_tasks == 0 then
    return
  end
  local set = {}
  for _, item in ipairs(additional_tasks) do
    if type(item) == "string" then
      set[item] = true
    end
  end
  if set[CHECK_WEEKLY_GARDEN] then
    local ok_w, weekly = pcall(require, "weekly")
    if ok_w and type(weekly.run_weekly_garden) == "function" then
      om.task.log("info", "额外任务：检查周常乐园")
      local ok_g, err_g = pcall(weekly.run_weekly_garden, step_id .. ":garden", { returnToWorld = true })
      if not ok_g then
        if om.error_kind(err_g) == "cancelled" then error(err_g) end
        om.task.log("error", "周常乐园额外任务失败：" .. tostring(err_g))
        pcall(base.ensure_main, { esc = true }, cfg)
      end
    end
  end
  if set[AUTO_FARM_NIGHTMARE_NEST] then
    local ok_e, echo = pcall(require, "echo")
    if ok_e and type(echo.run_farm_nightmare) == "function" then
      om.task.log("info", "额外任务：自动刷取全部残象聚落")
      local ok_n, err_n = pcall(echo.run_farm_nightmare, step_id .. ":nightmare", {})
      if not ok_n then
        if om.error_kind(err_n) == "cancelled" then error(err_n) end
        om.task.log("error", "残象聚落额外任务失败：" .. tostring(err_n))
        pcall(base.ensure_main, { esc = true }, cfg)
      end
    end
  end
  if set[MERGE_ECHO_IF_DISCARDED_OVER_1000] then
    local ok_e, echo = pcall(require, "echo")
    if ok_e and type(echo.run_merge_echo) == "function" then
      om.task.log("info", "额外任务：弃置声骸超过 1000 时自动融合")
      local ok_m, err_m = pcall(echo.run_merge_echo, step_id .. ":merge", { notifyIfNotEnough = false })
      if not ok_m then
        if om.error_kind(err_m) == "cancelled" then error(err_m) end
        om.task.log("error", "声骸融合额外任务失败：" .. tostring(err_m))
        pcall(base.ensure_main, { esc = true }, cfg)
      end
    end
  end
  if set[TELEPORT_AND_FARM_4C_ECHO] then
    local ok_e, echo = pcall(require, "echo")
    if ok_e and type(echo.run_farm_4c) == "function" then
      om.task.log("info", "额外任务：传送刷取 4C 声骸")
      local ok_4c, err_4c = pcall(echo.run_farm_4c, step_id .. ":farm4c", {})
      if not ok_4c then
        if om.error_kind(err_4c) == "cancelled" then error(err_4c) end
        om.task.log("error", "4C 声骸额外任务失败：" .. tostring(err_4c))
        pcall(base.ensure_main, { esc = true }, cfg)
      end
    end
  end
end

--- 任务 3：领取日常活跃度奖励。
function M.run_claim_daily(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local claim_tasks = params.claimTasks ~= false
  local claim_milestones = params.claimMilestones ~= false
  local return_to_world = params.returnToWorld ~= false
  local use_echo_box_fallback = params.useEchoBoxFallback == true

  om.task.step_begin(step_id, "检查窗口并进入活跃度页")

  local ok, outcome = pcall(function()
    local ready = om.window.ensure_ready()
    om.task.watch("capture_backend", ready.capture_backend, "采集后端")
    om.task.watch("input_backend", ready.input_backend, "输入后端")
    base.require_input_ready(ready)

    -- 1. 登录后若停留在副本内先退本，再通过底座进入索拉指南「活跃度」页。
    M.leave_realm_after_login(cfg)
    local snap = base.open_f2_book("activity", cfg)
    check_danger(snap.lines)

    if snap.scene ~= "daily_activity" then
      error("当前页面不是日常活跃度页（识别结果：" .. tostring(snap.scene) .. "）。")
    end

    -- 2. 双帧确认活跃度与按钮状态。
    local first_act = snap.activity or ui.parse_activity(snap.lines)
    om.task.sleep(cfg.sample_interval_ms)
    local verify_snap = ui.capture_and_inspect()
    check_danger(verify_snap.lines)
    if verify_snap.scene ~= "daily_activity" then
      error("活跃度页画面不稳定，已停止领奖。")
    end
    local act = verify_snap.activity or ui.parse_activity(verify_snap.lines)
    if first_act.score ~= act.score then
      om.task.log("warn", "相邻两帧活跃度读数变化，采用最新读数继续复核")
    end

    om.task.watch("activity", act.score or -1, "当前活跃度")
    om.task.watch("claimable", count_enabled_claimables(act, claim_tasks, claim_milestones), "可领数量")

    -- 3. 无文字可领项且未显示「全部已领取」时，若开启里程碑领取且明确读到活跃度 >= 20（实机底部常为图标宝箱），复核右下角一键领取位 (0.930, 0.882)。
    local initial_target = select_next_claim_target(act, claim_tasks, claim_milestones)
    local all_already_claimed = ui.has_any_text(verify_snap.lines, { "全部已领取", "已全部领取" }, false)
    if initial_target == nil and claim_milestones and (not all_already_claimed) and act.score ~= nil and act.score >= 20 then
      om.task.progress("复核右下角活跃度里程碑宝箱")
      om.input.click(0.930, 0.882)
      om.task.sleep(math.min(cfg.sample_interval_ms or 500, 700))
      local m_snap = ui.capture_and_inspect()
      if m_snap.scene == "reward_popup" then
        ui.dismiss_reward_popup(cfg.back_key, {
          timeout_ms = cfg.step_timeout_ms,
          interval_ms = cfg.sample_interval_ms,
        })
        om.task.sleep(cfg.sample_interval_ms or 500)
        verify_snap = ui.capture_and_inspect()
        act = verify_snap.activity or ui.parse_activity(verify_snap.lines)
        if params.claimBattlePass == true then
          M.claim_battle_pass(cfg)
        end
        run_additional_tasks(step_id, params.additionalTasks, cfg)
        if return_to_world then
          base.ensure_main({ esc = true }, cfg)
        end
        return {
          status = "success",
          message = string.format("已领取底部活跃度里程碑宝箱（活跃度=%s）", tostring(act.score or "未知")),
        }
      end
    end
    if initial_target == nil then
      if use_echo_box_fallback and act.score ~= nil and act.score < 100 then
        local box_res = try_open_echo_box_for_daily(cfg)
        if box_res.status == "unknown" then
          return box_res
        end
      elseif use_echo_box_fallback and act.score == nil then
        om.task.log("info", "活跃度读数未知（nil），为防误耗不开启声骸箱")
      end
      if params.claimBattlePass == true then
        M.claim_battle_pass(cfg)
      end
      run_additional_tasks(step_id, params.additionalTasks, cfg)
      if return_to_world then
        local ok_ret, ret_err = pcall(base.ensure_main, { esc = true }, cfg)
        if not ok_ret then
          om.task.log("warn", "跳过领奖后返回大世界未确认：" .. tostring(ret_err))
        end
      end
      local reason = string.format(
        "当前无可领取项（活跃度=%s，已领=%d），已跳过",
        tostring(act.score or "未知"),
        act.claimed_count
      )
      om.task.log("info", reason)
      return {
        status = "skipped",
        message = reason,
      }
    end

    -- 4. 逐项领取并核对回执。
    local claimed_actions = 0
    for _round = 1, 8 do
      om.task.check_cancelled()
      local btn, label = select_next_claim_target(act, claim_tasks, claim_milestones)
      if btn == nil then
        break
      end

      local before_score = act.score or 0
      local before_claimable = count_enabled_claimables(act, claim_tasks, claim_milestones)
      local before_claimed = act.claimed_count

      om.task.progress("点击领取：" .. label)
      om.task.log("info", string.format("点击「%s」（当前活跃度=%s，可领=%d）", btn.text, tostring(act.score or "未知"), before_claimable))
      om.input.click_box(btn)

      -- 等待领奖回执（出现获得物品弹窗，或活跃度页按钮/数值变化）。
      local got_receipt, receipt_info = om.task.wait_until(function()
        local cur = ui.capture_and_inspect()
        if cur.scene == "reward_popup" then
          return { kind = "popup", snap = cur }
        end
        if cur.scene == "daily_activity" and cur.activity ~= nil then
          local after_score = cur.activity.score or 0
          local after_claimable = count_enabled_claimables(cur.activity, claim_tasks, claim_milestones)
          local after_claimed = cur.activity.claimed_count
          if after_score > before_score or after_claimed > before_claimed or after_claimable < before_claimable then
            return { kind = "state_changed", snap = cur }
          end
        end
        return false
      end, {
        timeout_ms = cfg.step_timeout_ms,
        interval_ms = cfg.sample_interval_ms,
        stable_frames = 1,
      })

      if not got_receipt or type(receipt_info) ~= "table" then
        return {
          status = "unknown",
          message = "已点击领取但未能核实领奖回执，为避免重复操作已停止",
        }
      end

      claimed_actions = claimed_actions + 1

      if receipt_info.kind == "popup" then
        om.task.log("info", "检测到领奖弹窗回执，关闭弹窗后复核状态")
        local dismissed = ui.dismiss_reward_popup(cfg.back_key, {
          timeout_ms = cfg.step_timeout_ms,
          interval_ms = cfg.sample_interval_ms,
        })
        if not dismissed then
          return {
            status = "unknown",
            message = "已收到领奖弹窗但未能关闭确认后续状态，为避免重复操作已停止",
          }
        end
        local settled, after_snap = ui.read_stable_scene({
          timeout_ms = cfg.step_timeout_ms,
          interval_ms = cfg.sample_interval_ms,
          stable_frames = 1,
          expected_scenes = { "daily_activity" },
        })
        if not settled or after_snap.activity == nil then
          return {
            status = "unknown",
            message = "关闭领奖弹窗后未能确认活跃度页状态，为避免重复操作已停止",
          }
        end
        check_danger(after_snap.lines)
        act = after_snap.activity
      else
        check_danger(receipt_info.snap.lines)
        act = receipt_info.snap.activity
      end

      om.task.watch("activity", act.score or -1, "当前活跃度")
      om.task.watch("claimable", count_enabled_claimables(act, claim_tasks, claim_milestones), "可领数量")
    end

    -- 5. 领奖完成后按需执行电台/额外任务并返回大世界。
    if params.claimBattlePass == true then
      M.claim_battle_pass(cfg)
    end
    run_additional_tasks(step_id, params.additionalTasks, cfg)
    local world_note = ""
    if return_to_world then
      om.task.progress("返回大世界")
      base.ensure_main({ esc = true, max_esc_attempts = 5 }, cfg)
      world_note = "，已返回大世界"
    end

    return {
      status = "success",
      message = string.format(
        "日常领奖完成：共领取 %d 次（活跃度=%s）%s",
        claimed_actions,
        tostring(act.score or "未知"),
        world_note
      ),
    }
  end)

  if not ok then
    if om.error_kind(outcome) == "cancelled" then
      om.task.step_end(step_id, "cancelled", "任务已取消")
      error(outcome)
    end
    local msg = tostring(outcome)
    om.task.step_end(step_id, "failed", msg)
    error(outcome)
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

--- 任务 4：返回大世界。
function M.run_return_world(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local max_attempts = base.clamp_int(params.maxAttempts, 5, 1, 10)
  local summary = ""

  om.task.step(step_id, function()
    local ready = om.window.ensure_ready()
    base.require_input_ready(ready)
    base.ensure_main({ esc = true, max_esc_attempts = max_attempts }, cfg)
    summary = "已返回大世界"
    om.task.log("info", summary)
  end)

  return {
    success = true,
    message = summary,
  }
end

return M
