-- 鸣潮福利领取与对话跳过模块：邮件领取、先约电台免费奖励领取、剧情对话跳过。

local base = require("base")
local ui = require("ui")

local M = {}

-- 邮件页消费/付费防误触词表（刻意不含「领取附件」，避免误拦邮件页正常领取）。
local PURCHASE_DANGER_KEYWORDS = {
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
  "解锁先约",
  "解锁电台",
  "寰宇频道",
  "升级电台",
  "兑换码",
}

-- 电台页强消费弹窗危险词（电台主界面常驻「解锁先约电台/购买等级」按钮，改由 RADIO_FORBIDDEN_BUTTON_WORDS 严格屏蔽不点击）。
local RADIO_MODAL_DANGER_KEYWORDS = {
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
  "兑换码",
}

-- 电台页严禁点击的付费按钮文案特征。
local RADIO_FORBIDDEN_BUTTON_WORDS = {
  "解锁",
  "购买",
  "升级",
  "充值",
  "商城",
  "支付",
  "寰宇",
  "高级",
}

local MAIL_PAGE_KEYWORDS = {
  "全部邮件",
  "邮件列表",
  "删除已读",
  "收件箱",
  "暂无邮件",
  "暂无可领取附件",
  "没有可领取的附件",
  "附件已领取",
  "附件已全部领取",
  "领取附件",
  "领取全部附件",
  "邮件",
}

local MAIL_ALL_CLAIM_LABELS = {
  "全部领取",
  "一键领取",
  "领取全部",
  "领取全部附件",
}

local MAIL_SINGLE_CLAIM_LABELS = {
  "领取附件",
  "领取",
}

local MAIL_EMPTY_OR_DONE_KEYWORDS = {
  "暂无邮件",
  "暂无可领取附件",
  "没有可领取的附件",
  "全部已领取",
  "已全部领取",
  "附件已全部领取",
}

local RADIO_PAGE_KEYWORDS = {
  "先约电台",
  "电台任务",
  "电台奖励",
  "基础奖励",
  "免费奖励",
  "今日任务",
  "本周任务",
  "赛季任务",
  "电台等级",
}

local RADIO_CLAIM_LABELS = {
  "一键领取",
  "全部领取",
  "领取全部",
  "领取基础奖励",
  "领取免费奖励",
}

local SKIP_CONFIRM_KEYWORDS = {
  "是否跳过",
  "跳过剧情",
  "跳过当前",
  "跳过对话",
  "确认跳过",
}

local CONFIRM_BUTTON_LABELS = {
  "确认",
  "确定",
}

-- 终端菜单底部邮件图标回退坐标（16:9 归一化坐标）。
local MAIL_ICON_FALLBACK_X = 0.64
local MAIL_ICON_FALLBACK_Y = 0.95

-- 大世界右上角先约电台图标回退坐标（Alt+点击兜底）。
local RADIO_ICON_FALLBACK_X = 0.84
local RADIO_ICON_FALLBACK_Y = 0.05

local function check_purchase_danger(lines, is_radio)
  local keywords = is_radio and RADIO_MODAL_DANGER_KEYWORDS or PURCHASE_DANGER_KEYWORDS
  local hit = ui.find_text(lines, keywords, false)
  if hit ~= nil then
    error("检测到消费或商城危险提示（" .. tostring(hit.text) .. "），为防误触已立即停止。")
  end
end

local function is_forbidden_radio_button(text)
  local compact = ui.compact(text)
  if compact == "" then
    return true
  end
  for _, word in ipairs(RADIO_FORBIDDEN_BUTTON_WORDS) do
    if compact:find(word, 1, true) ~= nil then
      return true
    end
  end
  return false
end

local function read_radio_key()
  local s = om.task.settings()
  if type(s) == "table" and type(s.radioKey) == "string" and s.radioKey ~= "" then
    return s.radioKey
  end
  return "F4"
end

local function is_fast_mode(cfg)
  return (cfg and cfg.step_timeout_ms or 12000) < 5000
end

local function is_mail_page(snap)
  if type(snap) ~= "table" or type(snap.lines) ~= "table" then
    return false
  end
  if snap.scene == "world" or snap.scene == "reward_popup" or snap.scene == "exit_dialog" then
    return false
  end
  return ui.has_any_text(snap.lines, MAIL_PAGE_KEYWORDS, false)
end

local function is_radio_page(snap)
  if type(snap) ~= "table" or type(snap.lines) ~= "table" then
    return false
  end
  if snap.scene == "world" or snap.scene == "reward_popup" or snap.scene == "exit_dialog" then
    return false
  end
  return ui.has_any_text(snap.lines, RADIO_PAGE_KEYWORDS, false)
end

local function find_safe_claim_button(lines, labels, forbid_radio_paid)
  if type(lines) ~= "table" then
    return nil
  end
  -- 优先精确匹配，其次包含匹配（但排除已领取与付费词）。
  for _, exact in ipairs({ true, false }) do
    local matches = ui.find_all_text(lines, labels, exact)
    for _, line in ipairs(matches) do
      local c = ui.compact(line.text)
      local is_claimed = c:find("已领取", 1, true) ~= nil or c:find("已全部", 1, true) ~= nil
      local is_paid = forbid_radio_paid and is_forbidden_radio_button(c) or false
      if not is_claimed and not is_paid then
        return line
      end
    end
  end
  return nil
end

local function count_claim_buttons(lines, labels, forbid_radio_paid)
  if type(lines) ~= "table" then
    return 0
  end
  local count = 0
  local matches = ui.find_all_text(lines, labels, false)
  for _, line in ipairs(matches) do
    local c = ui.compact(line.text)
    local is_claimed = c:find("已领取", 1, true) ~= nil or c:find("已全部", 1, true) ~= nil
    local is_paid = forbid_radio_paid and is_forbidden_radio_button(c) or false
    if not is_claimed and not is_paid then
      count = count + 1
    end
  end
  return count
end

local function lines_signature(lines)
  if type(lines) ~= "table" then
    return ""
  end
  local parts = {}
  for i = 1, #lines do
    local t = ui.compact(lines[i].text)
    if t ~= "" then
      parts[#parts + 1] = t
    end
  end
  return table.concat(parts, "|")
end

--- 点击领取按钮并等待明确回执（奖励弹窗或页面可领状态变化），缺回执返回 nil 禁止重放。
local function click_and_verify_claim(btn, cfg, labels, forbid_radio_paid, page_check_fn)
  local before_snap = ui.capture_and_inspect()
  local before_count = count_claim_buttons(before_snap.lines, labels, forbid_radio_paid)
  local before_sig = lines_signature(before_snap.lines)

  om.task.log("info", "点击「" .. tostring(btn.text) .. "」领取奖励")
  om.input.click_box(btn)

  local got_receipt, receipt = om.task.wait_until(function()
    local cur = ui.capture_and_inspect()
    if cur.scene == "reward_popup" then
      return { kind = "popup", snap = cur }
    end
    if page_check_fn(cur) then
      local after_count = count_claim_buttons(cur.lines, labels, forbid_radio_paid)
      if after_count < before_count then
        return { kind = "state_changed", snap = cur }
      end
      if ui.has_any_text(cur.lines, MAIL_EMPTY_OR_DONE_KEYWORDS, false) and lines_signature(cur.lines) ~= before_sig then
        return { kind = "state_changed", snap = cur }
      end
    end
    return false
  end, {
    timeout_ms = cfg.step_timeout_ms,
    interval_ms = cfg.sample_interval_ms,
    stable_frames = 1,
  })

  if not got_receipt or type(receipt) ~= "table" then
    return nil, "已点击领取但未能核实领奖回执，为避免重复操作已停止"
  end

  if receipt.kind == "popup" then
    om.task.log("info", "检测到领奖弹窗回执，关闭弹窗")
    local dismissed = ui.dismiss_reward_popup(cfg.back_key, {
      timeout_ms = cfg.step_timeout_ms,
      interval_ms = cfg.sample_interval_ms,
    })
    if not dismissed then
      return nil, "已收到领奖弹窗但未能关闭确认后续状态，为避免重复操作已停止"
    end
    return true, "popup"
  end

  return true, "state_changed"
end

--- 通用步骤结果收口：与 daily.lua 保持一致的 cancelled / unknown / skipped / success 语义。
local function finish_step(step_id, ok, outcome)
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

--- 任务 1：领取邮件附件（大世界 → ESC 终端菜单 → 邮件 → 一键/全部领取 → 回执核对 → 返回大世界）。
function M.run_claim_mail(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local claim_all = params.claimAll ~= false
  local return_to_world = params.returnToWorld ~= false

  om.task.step_begin(step_id, "准备进入邮件页面")

  local ok, outcome = pcall(function()
    local ready = om.window.ensure_ready()
    om.task.watch("capture_backend", ready.capture_backend, "采集后端")
    om.task.watch("input_backend", ready.input_backend, "输入后端")
    base.require_input_ready(ready)

    -- 1. 确保回到大世界。
    base.ensure_main({ esc = true }, cfg)

    -- 2. 按返回键（ESC）打开终端菜单。
    om.task.progress("打开终端菜单")
    om.task.log("info", "按 " .. cfg.back_key .. " 打开终端菜单")
    om.input.key_press(cfg.back_key)

    local menu_ok, menu_snap = om.task.wait_until(function()
      local cur = ui.capture_and_inspect()
      if not base.in_team_and_world(cur) and cur.scene ~= "unknown" then
        return cur
      end
      if ui.has_any_text(cur.lines, { "邮件", "邮箱", "终端", "设置", "背包", "编队", "角色" }, false) then
        return cur
      end
      return false
    end, {
      timeout_ms = cfg.step_timeout_ms,
      interval_ms = cfg.sample_interval_ms,
      stable_frames = 1,
    })

    if not menu_ok or type(menu_snap) ~= "table" then
      error("按 " .. cfg.back_key .. " 后超时未检测到终端菜单。")
    end

    -- 3. 识别并点击「邮件」文字或底部邮件图标坐标 (0.64, 0.95)。
    om.task.progress("进入邮件页面")
    local mail_entry = ui.find_text(menu_snap.lines, { "邮件", "邮箱" }, true)
      or ui.find_text(menu_snap.lines, { "邮件", "邮箱" }, false)
    if mail_entry ~= nil then
      om.task.log("info", "点击终端菜单中的「" .. tostring(mail_entry.text) .. "」入口")
      om.input.click_box(mail_entry)
    else
      om.task.log("info", "未识别到邮件文字入口，点击底部邮件图标坐标 (0.64, 0.95)")
      om.input.click(MAIL_ICON_FALLBACK_X, MAIL_ICON_FALLBACK_Y)
    end

    local in_mail, mail_snap = om.task.wait_until(function()
      local cur = ui.capture_and_inspect()
      if is_mail_page(cur) then
        return cur
      end
      return false
    end, {
      timeout_ms = cfg.step_timeout_ms,
      interval_ms = cfg.sample_interval_ms,
      stable_frames = 2,
    })

    if not in_mail or type(mail_snap) ~= "table" then
      error("点击邮件入口后超时未进入邮件页面。")
    end

    -- 4. 检查消费危险词（不拦截「领取附件」）。
    check_purchase_danger(mail_snap.lines)

    -- 5. 查找可领按钮。
    local labels = claim_all and MAIL_ALL_CLAIM_LABELS or MAIL_SINGLE_CLAIM_LABELS
    local claim_btn = find_safe_claim_button(mail_snap.lines, labels, false)

    if claim_btn == nil then
      local msg = "邮件页面当前无可领取附件，已跳过"
      om.task.log("info", msg)
      if return_to_world then
        om.task.progress("返回大世界")
        base.ensure_main({ esc = true, max_esc_attempts = 5 }, cfg)
      end
      return { status = "skipped", message = msg }
    end

    -- 6. 点击领取并核对回执（鸣潮邮件页的「全部领取」常驻显示，无未领附件时点击无弹窗，按无附件跳过处理）。
    om.task.progress("领取邮件附件")
    local mail_wait_cfg = {
      sample_interval_ms = cfg.sample_interval_ms,
      back_key = cfg.back_key,
      step_timeout_ms = claim_all and math.min(cfg.step_timeout_ms, 3000) or cfg.step_timeout_ms,
    }
    local verified, detail = click_and_verify_claim(claim_btn, mail_wait_cfg, labels, false, is_mail_page)
    if not verified then
      if claim_all then
        local after_snap = ui.capture_and_inspect()
        if is_mail_page(after_snap) then
          local msg = "暂无可领取邮件附件，已跳过"
          om.task.log("info", msg)
          if return_to_world then
            om.task.progress("返回大世界")
            base.ensure_main({ esc = true, max_esc_attempts = 5 }, cfg)
          end
          return { status = "skipped", message = msg }
        end
      end
      return { status = "unknown", message = detail }
    end

    -- 7. 完成后返回大世界。
    local world_note = ""
    if return_to_world then
      om.task.progress("返回大世界")
      base.ensure_main({ esc = true, max_esc_attempts = 5 }, cfg)
      world_note = "，已返回大世界"
    end

    return {
      status = "success",
      message = "邮件附件领取完成（回执：" .. tostring(detail) .. "）" .. world_note,
    }
  end)

  return finish_step(step_id, ok, outcome)
end

--- 在电台页切换指定页签并尝试领取免费奖励。
-- 返回: claimed_count(0|1), unknown_msg(string|nil)
local function claim_radio_tab(tab_name, tab_labels, fallback_box, cfg)
  om.task.check_cancelled()
  local snap = ui.capture_and_inspect()
  check_purchase_danger(snap.lines, true)

  -- 尝试点击目标页签。
  local tab_btn = ui.find_text(snap.lines, tab_labels, true)
    or ui.find_text(snap.lines, tab_labels, false)
  om.task.progress("切换先约电台：" .. tab_name)
  if tab_btn ~= nil and not is_forbidden_radio_button(tab_btn.text) then
    om.task.log("info", "点击先约电台页签「" .. tostring(tab_btn.text) .. "」")
    om.input.click_box(tab_btn)
  elseif fallback_box ~= nil then
    om.task.log("info", "未识别到「" .. tab_name .. "」文字页签，点击预设侧栏区域")
    om.input.click(fallback_box.x, fallback_box.y)
  end

  local settle_ms = is_fast_mode(cfg) and cfg.sample_interval_ms or 800
  om.task.sleep(settle_ms)

  local after_snap = ui.capture_and_inspect()
  check_purchase_danger(after_snap.lines, true)

  local claim_btn = find_safe_claim_button(after_snap.lines, RADIO_CLAIM_LABELS, true)
  if claim_btn == nil then
    om.task.log("info", "先约电台「" .. tab_name .. "」无可领取免费奖励")
    return 0, nil
  end

  om.task.progress("领取先约电台：" .. tab_name)
  local verified, detail = click_and_verify_claim(claim_btn, cfg, RADIO_CLAIM_LABELS, true, is_radio_page)
  if not verified then
    return 0, detail
  end
  return 1, nil
end

--- 任务 2：领取先约电台免费奖励（电台任务 + 电台奖励，严禁点击付费/解锁按钮）。
function M.run_claim_radio(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local radio_key = cfg.radio_key or read_radio_key()
  local return_to_world = params.returnToWorld ~= false

  om.task.step_begin(step_id, "准备打开先约电台")

  local ok, outcome = pcall(function()
    local ready = om.window.ensure_ready()
    om.task.watch("capture_backend", ready.capture_backend, "采集后端")
    om.task.watch("input_backend", ready.input_backend, "输入后端")
    base.require_input_ready(ready)

    -- 1. 确保处于大世界。
    base.ensure_main({ esc = true }, cfg)

    -- 2. 按电台快捷键打开先约电台，未响应时回退 Alt+点击顶部电台图标。
    om.task.progress("打开先约电台")
    om.task.log("info", "按 " .. radio_key .. " 打开先约电台")
    om.input.key_press(radio_key)

    local hotkey_timeout = is_fast_mode(cfg)
      and math.max(math.floor(cfg.step_timeout_ms / 2), cfg.sample_interval_ms * 3)
      or math.min(cfg.step_timeout_ms, 5000)

    local opened = om.task.wait_until(function()
      local cur = ui.capture_and_inspect()
      return is_radio_page(cur) and cur or false
    end, {
      timeout_ms = hotkey_timeout,
      interval_ms = cfg.sample_interval_ms,
      stable_frames = 2,
    })

    if not opened then
      local cur = ui.capture_and_inspect()
      if base.in_team_and_world(cur) then
        om.task.progress("快捷键未响应，尝试 Alt+点击顶部电台图标")
        om.task.log("warn", "按 " .. radio_key .. " 未打开先约电台，回退 Alt+点击顶部电台区域")
        om.input.hold_key("ALT", 120, function()
          om.input.click(RADIO_ICON_FALLBACK_X, RADIO_ICON_FALLBACK_Y)
          return false
        end)

        opened = om.task.wait_until(function()
          local next_cur = ui.capture_and_inspect()
          return is_radio_page(next_cur) and next_cur or false
        end, {
          timeout_ms = cfg.step_timeout_ms,
          interval_ms = cfg.sample_interval_ms,
          stable_frames = 2,
        })
      end
    end

    if not opened then
      error("已按电台快捷键并尝试 Alt+点击，但超时未进入先约电台页面。")
    end

    -- 3. 阶段一：电台任务页签一键领取。
    local total_claimed = 0
    local task_claimed, unknown_msg = claim_radio_tab(
      "电台任务",
      { "电台任务", "任务" },
      { x = 0.04, y = 0.28 },
      cfg
    )
    if unknown_msg ~= nil then
      return { status = "unknown", message = unknown_msg }
    end
    total_claimed = total_claimed + task_claimed

    -- 4. 阶段二：电台奖励页签一键领取免费奖励。
    local reward_claimed, reward_unknown = claim_radio_tab(
      "电台奖励",
      { "电台奖励", "奖励" },
      { x = 0.04, y = 0.18 },
      cfg
    )
    if reward_unknown ~= nil then
      return { status = "unknown", message = reward_unknown }
    end
    total_claimed = total_claimed + reward_claimed

    -- 5. 返回大世界。
    local world_note = ""
    if return_to_world then
      om.task.progress("返回大世界")
      base.ensure_main({ esc = true, max_esc_attempts = 5 }, cfg)
      world_note = "，已返回大世界"
    end

    if total_claimed == 0 then
      return {
        status = "skipped",
        message = "先约电台任务与免费奖励均无可领项，已跳过" .. world_note,
      }
    end

    return {
      status = "success",
      message = string.format("先约电台免费奖励领取完成（共领取 %d 处）%s", total_claimed, world_note),
    }
  end)

  return finish_step(step_id, ok, outcome)
end

local function find_top_left_skip(lines)
  if type(lines) ~= "table" then
    return nil
  end
  for _, line in ipairs(lines) do
    if type(line) == "table" then
      local c = ui.compact(line.text)
      local cx = (line.x or 0) + (line.w or 0) * 0.5
      local cy = (line.y or 0) + (line.h or 0) * 0.5
      if c:find("跳过", 1, true) ~= nil and cx <= 0.25 and cy <= 0.20 then
        return line
      end
    end
  end
  return nil
end

local function find_dialog_option(lines)
  if type(lines) ~= "table" then
    return nil
  end
  -- 鸣潮对话分支选项通常位于画面右侧中下区域。
  for _, line in ipairs(lines) do
    if type(line) == "table" then
      local c = ui.compact(line.text)
      local cx = (line.x or 0) + (line.w or 0) * 0.5
      local cy = (line.y or 0) + (line.h or 0) * 0.5
      if #c >= 3 and #c <= 60 and cx >= 0.52 and cx <= 0.94 and cy >= 0.36 and cy <= 0.80 then
        if not ui.has_any_text({ line }, { "UID", "特征码", "跳过", "自动", "回顾" }, false) then
          return line
        end
      end
    end
  end
  return nil
end

--- 任务 3：跳过剧情对话（轮询识别左上角「跳过」/确认弹窗/对话选项/空格推进，回到大世界提前结束）。
function M.run_skip_dialog(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local duration_sec = base.clamp_int(params.durationSec, 30, 3, 300)
  local poll_ms = math.min(cfg.sample_interval_ms, 500)

  om.task.step_begin(step_id, "开始轮询跳过对话")

  local ok, outcome = pcall(function()
    local ready = om.window.ensure_ready()
    base.require_input_ready(ready)

    local deadline = os.clock() + duration_sec
    local world_streak = 0
    local skip_clicks = 0
    local advance_actions = 0

    while os.clock() < deadline do
      om.task.check_cancelled()
      local snap = ui.capture_and_inspect()
      om.task.watch("scene", snap.scene, "当前画面")

      -- 连续两帧确认已回到大世界，提前结束。
      if base.in_team_and_world(snap) then
        world_streak = world_streak + 1
        if world_streak >= 2 then
          return {
            status = "success",
            message = string.format(
              "对话跳过完成并已回到大世界（点击跳过 %d 次，推进 %d 次）",
              skip_clicks,
              advance_actions
            ),
          }
        end
      else
        world_streak = 0

        if snap.scene == "reward_popup" then
          om.task.progress("关闭奖励弹窗")
          om.input.click_box(om.asset.box("blank_dismiss"))
        else
          -- 1. 优先处理确认跳过弹窗（先匹配 OK-WW skip_quest_confirm 模板，未命中回退 OCR）。
          local scf <close> = om.window.capture()
          local skip_confirm_tpl = type(ui.find_skip_confirm) == "function" and ui.find_skip_confirm(scf) or nil
          local has_skip_prompt = ui.has_any_text(snap.lines, SKIP_CONFIRM_KEYWORDS, false)
          local confirm_btn = skip_confirm_tpl or ui.find_text(snap.lines, CONFIRM_BUTTON_LABELS, true)
          if confirm_btn ~= nil and (skip_confirm_tpl ~= nil or has_skip_prompt or ui.has_any_text(snap.lines, { "跳过" }, false)) then
            om.task.progress("确认跳过对话")
            om.task.log("info", "检测到跳过确认弹窗，点击「" .. tostring(confirm_btn.text or confirm_btn.name) .. "」")
            om.input.click_box(confirm_btn)
            skip_clicks = skip_clicks + 1
          else
            -- 2. 识别左上角「跳过」按钮（优先 skip_dialog 模板匹配，回退左上角 OCR）。
            local skip_tpl = nil
            if type(ui.find_skip_dialog) == "function" then
              local f <close> = om.window.capture()
              skip_tpl = ui.find_skip_dialog(f)
            end
            local skip_btn = skip_tpl or find_top_left_skip(snap.lines)
            if skip_btn ~= nil then
              om.task.progress("点击左上角跳过")
              om.task.log("info", "点击左上角跳过按钮")
              om.input.click_box(skip_btn)
              skip_clicks = skip_clicks + 1
            else
              -- 3. 若出现对话分支选项则点击选项，否则按空格推进。
              local option_btn = find_dialog_option(snap.lines)
              if option_btn ~= nil then
                om.task.progress("选择对话选项")
                om.input.click_box(option_btn)
              else
                om.task.progress("按空格推进对话")
                om.input.key_press(cfg.jump_key or "SPACE")
              end
              advance_actions = advance_actions + 1
            end
          end
        end
      end

      om.task.sleep(poll_ms)
    end

    return {
      status = "success",
      message = string.format(
        "跳过对话已运行满 %d 秒（点击跳过 %d 次，推进 %d 次）",
        duration_sec,
        skip_clicks,
        advance_actions
      ),
    }
  end)

  return finish_step(step_id, ok, outcome)
end

return M
