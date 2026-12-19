-- 鸣潮插件公共任务底座（1:1 移植自 OK-WW BaseWWTask.py + WWOneTimeTask.py）。
-- 已修复：
-- 1. 移除全部 is_fast_mode (step_timeout_ms < 5000) 生产逻辑污染；
-- 2. 所有单调计时改用 om.task.monotonic_ms()，跨任务会话态改用 om.session；
-- 3. 修复 OK-WW Bug #1（do_walk_to_box 按下右键退出错抬 Dodge Key）与 Bug #4（2 人队假设缺失最小位）。

local Labels = require("labels")
local pre = require("preprocess")
local ui = require("ui")

local M = {}

local LOGIN_CLICK_SETTLE_SEC = 4.0
local BOOK_SCROLL_X = 0.973
local BOOK_SCROLL_BOTTOM = 0.8806
local BOOK_VISIBLE_ROWS = 4
local TEAM_SCREEN_FEATURES = { Labels.team_start_challenge, Labels.team_close }
local PRIMARY_LOGIN_BUTTONS = { "点击进入游戏", "进入游戏", "开始游戏", "点击连接", "Click to Connect" }
local CENTER_LOGIN_BUTTONS = { "登录", "登入", "Log" }
local CONNECT_TEXT_LIST = { "點擊連線", "點擊連接", "点击连接", "点击联线", "点击联接", "Click to Connect" }

local default_login_state = { last_click_at = -1, last_scene = nil, login_first_seen_at = nil }
local next_monthly_card_epoch = 0

local function now_sec()
  return om.task.monotonic_ms() / 1000.0
end

--- 将数值限制在给定整数区间内。
function M.clamp_int(value, fallback, min_val, max_val)
  local n = tonumber(value)
  if n == nil then
    n = fallback
  end
  n = math.floor(n)
  if min_val ~= nil and n < min_val then
    n = min_val
  end
  if max_val ~= nil and n > max_val then
    n = max_val
  end
  return n
end

local function read_key_setting(s, key, fallback)
  if type(s) == "table" and type(s[key]) == "string" and s[key] ~= "" then
    return s[key]
  end
  return fallback
end

--- 统一读取插件设置（补齐 OK-WW 全部热键与选项）。
function M.read_settings()
  local s = om.task.settings()
  if type(s) ~= "table" then
    s = {}
  end
  return {
    sample_interval_ms = M.clamp_int(s.sampleIntervalMs, 500, 10, 3000),
    guide_key = read_key_setting(s, "guideKey", "F2"),
    back_key = read_key_setting(s, "backKey", "ESC"),
    radio_key = read_key_setting(s, "radioKey", "F4"),
    skill_key = read_key_setting(s, "skillKey", "E"),
    liberation_key = read_key_setting(s, "liberationKey", "R"),
    echo_key = read_key_setting(s, "echoKey", "Q"),
    tool_key = read_key_setting(s, "toolKey", "T"),
    wheel_key = read_key_setting(s, "wheelKey", "TAB"),
    interact_key = read_key_setting(s, "interactKey", "F"),
    dodge_key = read_key_setting(s, "dodgeKey", "LSHIFT"),
    jump_key = read_key_setting(s, "jumpKey", "SPACE"),
    bag_key = read_key_setting(s, "bagKey", "B"),
    map_key = read_key_setting(s, "mapKey", "M"),
    check_monthly_card = s.checkMonthlyCard ~= false,
    monthly_card_time = M.clamp_int(s.monthlyCardTime, 4, 1, 24),
    check_levitator = s.checkLevitator ~= false,
    switch_healer = s.switchHealer ~= false,
    step_timeout_ms = M.clamp_int(s.stepTimeoutMs, 12000, 100, 60000),
    login_timeout_ms = M.clamp_int(s.loginTimeoutMs, 120000, 1000, 600000),
  }
end

--- 校验游戏窗口是否可发送后台输入。
function M.require_input_ready(ready)
  if not ready or ready.can_input ~= true then
    error("当前游戏窗口不可发送后台输入，请以管理员权限运行 OneManager（勿以更高权限运行游戏），或在游戏设置中切换输入方式。")
  end
end

--- 1:1 对齐 WWOneTimeTask.py：重置状态、开启防抢光标守卫、静置 500ms。
function M.onetime_preamble(reset_combat_fn)
  if type(reset_combat_fn) == "function" then
    reset_combat_fn("onetime task start")
  end
  if type(om.window.set_cursor_guard) == "function" then
    om.window.set_cursor_guard(true)
  end
  om.task.sleep(500)
end

--- 1:1 对齐 BaseWWTask.game_lang。
function M.game_lang()
  local ok, title = pcall(om.window.title)
  title = (ok and type(title) == "string") and title or ""
  if title:find("鸣潮", 1, true) then
    return "zh_CN"
  elseif title:find("Wuthering", 1, true) then
    return "en_US"
  elseif title:find("鳴潮", 1, true) then
    return "zh_TW"
  end
  return "zh_CN"
end

function M.logged_in()
  return om.session.get("logged_in") == true
end

function M.set_logged_in(val)
  om.session.set("logged_in", val == true)
end

function M.back(after_sleep_ms)
  local cfg = M.read_settings()
  om.input.key_press(cfg.back_key)
  if after_sleep_ms and after_sleep_ms > 0 then
    om.task.sleep(after_sleep_ms)
  end
end

function M.jump(after_sleep_ms)
  local cfg = M.read_settings()
  om.input.key_press(cfg.jump_key, 10)
  if after_sleep_ms and after_sleep_ms > 0 then
    om.task.sleep(after_sleep_ms)
  end
end

function M.in_team_and_world(snap)
  if type(snap) == "table" and type(snap.in_team_badges) == "number" then
    if snap.in_team_badges >= 1 and snap.in_team_badges <= 2 then
      return true
    end
  end
  return type(snap) == "table" and snap.scene == "world"
end

function M.in_realm(frame)
  local _, badges = ui.count_char_badges(frame)
  local cnt = 0
  for _, _ in pairs(badges or {}) do cnt = cnt + 1 end
  local in_team = cnt == 1 or cnt == 2
  return in_team and ui.has_realm_exit(frame) and not ui.has_world_earth(frame)
end

function M.in_world(frame)
  local _, badges = ui.count_char_badges(frame)
  local cnt = 0
  for _, _ in pairs(badges or {}) do cnt = cnt + 1 end
  local in_team = cnt == 1 or cnt == 2
  return in_team and ui.has_world_earth(frame) and not ui.has_realm_exit(frame)
end

function M.in_illusive_realm(frame)
  local ok1, h1 = pcall(om.vision.find_template, frame, Labels.new_realm_4, { max_results = 1 })
  local ok2, h2 = pcall(om.vision.find_template, frame, Labels.illusive_realm_menu, { max_results = 1, threshold = 0.6 })
  return (ok1 and #h1 > 0) and M.in_realm(frame) and (ok2 and #h2 > 0)
end

--- 1:1 对齐 BaseWWTask.set_check_monthly_card。
function M.set_check_monthly_card(next_day, cfg)
  cfg = cfg or M.read_settings()
  if not cfg.check_monthly_card then
    next_monthly_card_epoch = 0
    return
  end
  local now_ts = os.time()
  local t = os.date("*t", now_ts)
  local target_hour = cfg.monthly_card_time == 24 and 0 or cfg.monthly_card_time
  local target_ts = os.time({
    year = t.year,
    month = t.month,
    day = t.day,
    hour = target_hour,
    min = 0,
    sec = 0,
  })
  if now_ts >= target_ts or next_day then
    target_ts = target_ts + 86400
  end
  next_monthly_card_epoch = target_ts - 30
  om.task.log("info", "设定下次月卡检测时间戳：" .. tostring(next_monthly_card_epoch))
end

function M.should_check_monthly_card()
  if next_monthly_card_epoch <= 0 then
    return false
  end
  local diff = os.time() - next_monthly_card_epoch
  return diff > 0 and diff < 120
end

--- 1:1 对齐 BaseWWTask.handle_monthly_card。
function M.handle_monthly_card(snap, cfg)
  cfg = cfg or M.read_settings()
  if type(snap) ~= "table" or snap.scene ~= "monthly_card" then
    return false
  end
  om.task.progress("关闭月卡弹窗")
  om.task.log("info", "检测到月卡弹窗，点击空白处关闭并确认返回大世界")
  om.input.click(0.50, 0.89)
  om.task.sleep(2000)
  om.input.click(0.50, 0.89)
  om.task.sleep(2000)
  om.task.wait_until(function()
    local after = ui.capture_and_inspect()
    if M.in_team_and_world(after) then
      return true
    end
    om.input.click(0.50, 0.89)
    om.task.sleep(1000)
    return false
  end, { timeout_ms = 10000, interval_ms = 300, stable_frames = 1 })
  M.set_check_monthly_card(true, cfg)
  return true
end

function M.check_for_monthly_card(in_combat_fn, cfg)
  if not M.should_check_monthly_card() then
    return 0
  end
  local start = now_sec()
  if type(in_combat_fn) == "function" and in_combat_fn() then
    return now_sec() - start
  end
  local snap = ui.capture_and_inspect()
  if M.in_team_and_world(snap) then
    om.task.wait_until(function()
      local cur = ui.capture_and_inspect()
      return M.handle_monthly_card(cur, cfg)
    end, { timeout_ms = 120000, interval_ms = 500, stable_frames = 1 })
  end
  return now_sec() - start
end

local function find_login_button(lines)
  local primary = ui.find_text(lines, PRIMARY_LOGIN_BUTTONS, false)
  if primary then
    return primary
  end
  if type(lines) ~= "table" then
    return nil
  end
  for _, line in ipairs(lines) do
    if type(line) == "table" and ui.has_any_text({ line }, CENTER_LOGIN_BUTTONS, false) then
      local cx = (line.x or 0) + (line.w or 0) * 0.5
      local cy = (line.y or 0) + (line.h or 0) * 0.5
      if cx >= 0.3 and cx <= 0.7 and cy >= 0.3 and cy <= 0.7 then
        return line
      end
    end
  end
  return nil
end

--- 1:1 对齐 BaseWWTask.wait_login / handle_login_screen：
-- - cloud_disconnect 仅匹配明确断线文本 + "退出游戏"/"确定"；
-- - "+86" 手机号登录页不抛出致命错误，而是记录并等待人工处理；
-- - 登录按钮先静置 4.0s 并二次确认仍在场，避免打断自动登录；
-- - 处理 login_close 公告弹窗与 switch_account + CONNECT_TEXT 双重确认。
function M.handle_login_screen(snap, cfg, state)
  cfg = cfg or M.read_settings()
  state = type(state) == "table" and state or default_login_state
  if type(snap) ~= "table" then
    return false
  end

  if snap.scene == "cloud_disconnect" then
    local exit_btn = ui.find_text(snap.lines, { "退出游戏", "退出遊戲", "确定", "確定" }, true)
    if exit_btn == nil then
      return false
    end
    om.task.progress("检测到云游戏断线弹窗，退出准备重登")
    om.task.log("warn", "检测到云游戏断线弹窗，点击「" .. tostring(exit_btn.text) .. "」")
    om.notify("warn", "云游戏断线", "检测到服务器断开连接弹窗，正在尝试重新进入。")
    om.input.click_box(exit_btn)
    M.set_logged_in(false)
    om.task.sleep(3000)
    state.last_scene = "cloud_disconnect"
    state.last_click_at = now_sec()
    return true
  end

  if snap.scene == "restart_dialog" then
    local confirm_btn = ui.find_text(snap.lines, { "确认", "确定", "確認" }, false)
    if confirm_btn == nil then
      return false
    end
    om.task.progress("检测到热更重启提示，点击确认并等待")
    om.task.log("info", "检测到「游戏即将重启」提示，点击「" .. tostring(confirm_btn.text) .. "」")
    om.input.click_box(confirm_btn)
    M.set_logged_in(false)
    om.task.sleep(3000)
    state.last_scene = "restart_dialog"
    state.last_click_at = now_sec()
    return true
  end

  if snap.scene == "auth_required" then
    error("检测到登录验证或客户端更新弹窗，请手动处理。")
  end

  -- 检查 login_close 公告关闭按钮
  do
    local f <close> = om.window.capture()
    local ok_lc, lc_hits = pcall(om.vision.find_template, f, Labels.login_close, {
      h_variance = 0.15,
      v_variance = 0.1,
      max_results = 1,
    })
    if ok_lc and type(lc_hits) == "table" and #lc_hits > 0 then
      om.task.log("info", "检测到登录公告关闭按钮，点击关闭")
      om.input.click_box(lc_hits[1])
      om.task.sleep(1000)
      return true
    end
  end

  local is_privacy = snap.scene == "privacy_dialog"
    or (ui.has_any_text(snap.lines, { "同意" }, false) and ui.has_any_text(snap.lines, { "隐私" }, false))
  if is_privacy then
    local agree_btn = ui.find_text(snap.lines, { "同意" }, false)
    if agree_btn ~= nil then
      local now = now_sec()
      if state.last_scene ~= "privacy_dialog" or state.last_click_at < 0 or (now - state.last_click_at) >= 1.5 then
        om.task.progress("检测到隐私协议弹窗，点击同意")
        om.task.log("info", "点击隐私协议「" .. tostring(agree_btn.text) .. "」")
        om.input.click_box(agree_btn)
        state.last_click_at = now_sec()
        state.last_scene = "privacy_dialog"
      end
      return true
    end
  end

  -- 检查 "+86" 手机号登录页：静置等待用户完成登录，而非抛错中止
  if ui.has_any_text(snap.lines, { "+86" }, false) then
    state.last_scene = "login_phone"
    om.task.progress("检测到手机号登录页，等待登录完成…")
    om.task.sleep(1000)
    return true
  end

  local login_btn = find_login_button(snap.lines)
  if snap.scene == "login_screen" or login_btn ~= nil then
    local now = now_sec()
    if state.login_first_seen_at == nil or state.last_scene ~= "login_screen" then
      state.login_first_seen_at = now
      state.last_scene = "login_screen"
      om.task.progress("检测到登录界面，静置等待自动登录确认")
      om.task.sleep(500)
      return true
    end
    if (now - state.login_first_seen_at) < LOGIN_CLICK_SETTLE_SEC then
      om.task.sleep(500)
      return true
    end
    -- 二次抓帧确认按钮仍存在且未切到 +86 页面
    local confirm_snap = ui.capture_and_inspect()
    if ui.has_any_text(confirm_snap.lines, { "+86" }, false) then
      return true
    end
    local confirmed_btn = find_login_button(confirm_snap.lines)
    if confirmed_btn ~= nil then
      om.task.progress("检测到登录界面，点击进入游戏")
      om.task.log("info", "二次确认登录按钮，点击「" .. tostring(confirmed_btn.text) .. "」")
      om.input.click_box(confirmed_btn)
      state.last_click_at = now_sec()
      state.last_scene = "login_screen"
      om.task.sleep(1000)
      return true
    end

    -- 1:1 对齐 OK-WW wait_login:859-868：switch_account + CONNECT_TEXT 双重确认
    local f <close> = om.window.capture()
    local ok_sw, sw_hits = pcall(om.vision.find_template, f, Labels.switch_account, {
      v_variance = 0.1,
      threshold = 0.7,
      max_results = 1,
    })
    if ok_sw and type(sw_hits) == "table" and #sw_hits > 0 then
      local lower_lines = om.vision.ocr(f, { box = { x = 0.37, y = 0.63, w = 0.26, h = 0.36 } })
      if ui.has_any_text(lower_lines, CONNECT_TEXT_LIST, false) then
        om.task.log("info", "检测到 switch_account 与点击连接提示，点击底部进入区")
        om.input.click(0.503, 0.926)
        om.task.sleep(3000)
        state.last_click_at = now_sec()
        return true
      end
    end
    return true
  end

  return false
end

local function matches_allowed_scenes(snap, allow_scenes)
  if type(allow_scenes) == "table" and #allow_scenes > 0 then
    for _, scene in ipairs(allow_scenes) do
      if scene == "world" then
        if M.in_team_and_world(snap) then
          return true
        end
      elseif snap.scene == scene then
        return true
      end
    end
    return false
  end
  return M.in_team_and_world(snap)
end

--- 1:1 对齐 BaseWWTask.click_dialog_right_button（无盲点坐标兜底）。
function M.click_dialog_right_button(frame)
  local owns = frame == nil
  local f = owns and om.window.capture() or frame
  local hit = ui.find_confirm_btn(f)
  if owns and f ~= nil then f:close() end
  if hit == nil then
    error("未找到弹窗右侧确认按钮（confirm_btn）")
  end
  om.input.click_box(hit)
  om.task.sleep(2000)
  return hit
end

--- 1:1 对齐 BaseWWTask.click_dialog_left_button（无盲点坐标兜底）。
function M.click_dialog_left_button(frame)
  local owns = frame == nil
  local f = owns and om.window.capture() or frame
  local hit = ui.find_cancel_btn(f)
  if owns and f ~= nil then f:close() end
  if hit == nil then
    error("未找到弹窗左侧取消按钮（cancel_button）")
  end
  om.input.click_box(hit)
  om.task.sleep(2000)
  return hit
end

function M.esc_world_confirm(send_esc, cfg)
  cfg = cfg or M.read_settings()
  if send_esc ~= false then
    om.input.key_press(cfg.back_key)
    om.task.sleep(1000)
  end
  M.click_dialog_right_button()
  M.ensure_main({ esc = false, timeout_ms = 120000 }, cfg)
end

function M.esc_cancel(send_esc, cfg)
  cfg = cfg or M.read_settings()
  if send_esc ~= false then
    om.input.key_press(cfg.back_key)
    om.task.sleep(1000)
  end
  M.click_dialog_left_button()
  M.ensure_main({ esc = false, timeout_ms = 120000 }, cfg)
end

--- 确保进入大世界（或指定允许的场景集合）。
-- 彻底移除盲目点击 (0.65, 0.63) 与 is_fast_mode 分支。
function M.ensure_main(opts, cfg)
  opts = type(opts) == "table" and opts or {}
  cfg = cfg or M.read_settings()

  local allow_esc = opts.esc ~= false
  local allow_scenes = opts.allow_scenes
  local max_esc_attempts = opts.max_esc_attempts and M.clamp_int(opts.max_esc_attempts, 5, 1, 20) or nil
  local timeout_ms = tonumber(opts.timeout_ms)
  if timeout_ms == nil then
    timeout_ms = M.logged_in() and 30000 or 600000
  end

  local login_state = { last_click_at = -1, last_scene = nil, login_first_seen_at = nil }
  local last_action_at = -1
  local last_esc_at = -1
  local unknown_since = nil
  local esc_count = 0
  local last_snap = nil
  local last_logged_scene = nil
  local unknown_esc_wait_sec = 8.0
  local action_cooldown = 1.5

  local ok, stable_snap = om.task.wait_until(function()
    local cur = ui.capture_and_inspect()
    last_snap = cur
    om.task.watch("scene", cur.scene, "当前画面")
    local state_key = string.format("%s|%s|%s", tostring(cur.scene), tostring(cur.in_world == true), tostring(cur.in_realm == true))
    if state_key ~= last_logged_scene then
      last_logged_scene = state_key
      om.task.log("info", string.format("画面切换：scene=%s, badges=%s, in_world=%s, in_realm=%s",
        tostring(cur.scene), tostring(cur.in_team_badges or 0), tostring(cur.in_world == true), tostring(cur.in_realm == true)))
    end

    if cur.scene == "auth_required" then
      error("检测到登录验证或客户端更新弹窗，请手动处理。")
    end

    if matches_allowed_scenes(cur, allow_scenes) then
      if allow_esc and cur.in_realm == true and opts.allow_in_realm ~= true then
        if last_esc_at < 0 or (now_sec() - last_esc_at) >= 3.0 then
          om.task.progress("检测到位于副本内，正在退出返回大世界")
          om.task.log("info", "检测到副本退出门图标（in_realm=true），按 " .. cfg.back_key .. " 离开副本")
          om.input.key_press(cfg.back_key)
          om.task.sleep(900)
          local df <close> = om.window.capture()
          local tpl_confirm = ui.find_exit_confirm_btn(df)
          if tpl_confirm ~= nil then
            om.task.log("info", "模板命中离开副本确认按钮：" .. tostring(tpl_confirm.name))
            om.input.click_box(tpl_confirm)
          else
            local lines = ui.ocr_lines(df)
            local confirm = ui.find_text(lines, { "确认", "确定", "確認" }, true)
            if confirm ~= nil and (tonumber(confirm.y) or 0) >= 0.55 then
              om.task.log("info", "点击离开副本确认按钮：「" .. tostring(confirm.text) .. "」")
              om.input.click_box(confirm)
            else
              om.task.log("warn", "按返回键后未检测到离开副本确认按钮，等待下一轮重试")
            end
          end
          last_esc_at = now_sec()
        end
        return false
      end
      if M.in_team_and_world(cur) then
        M.set_logged_in(true)
      end
      unknown_since = nil
      return cur
    end

    if cur.scene ~= "unknown" then
      unknown_since = nil
    end

    if cur.scene == "monthly_card" then
      M.handle_monthly_card(cur, cfg)
      return false
    end

    if cur.scene == "privacy_dialog" or cur.scene == "login_screen" or cur.scene == "cloud_disconnect" or cur.scene == "restart_dialog" then
      M.handle_login_screen(cur, cfg, login_state)
      return false
    end

    local now = now_sec()

    if cur.scene == "reward_popup" then
      if last_action_at < 0 or (now - last_action_at) >= action_cooldown then
        om.task.progress("关闭奖励弹窗")
        om.input.click_box(om.asset.box("blank_dismiss"))
        last_action_at = now_sec()
      end
      return false
    end

    if cur.scene == "realm_exit_dialog" then
      if last_action_at < 0 or (now - last_action_at) >= action_cooldown then
        om.task.progress("确认离开副本")
        local df <close> = om.window.capture()
        local tpl_confirm = ui.find_exit_confirm_btn(df)
        local confirm = ui.find_text(cur.lines, { "确认", "确定", "確認" }, true)
        if tpl_confirm ~= nil then
          om.input.click_box(tpl_confirm)
        elseif confirm ~= nil and (tonumber(confirm.y) or 0) >= 0.55 then
          om.input.click_box(confirm)
        else
          om.task.log("warn", "离开副本弹窗未匹配到确认按钮，跳过盲点")
        end
        last_action_at = now_sec()
      end
      return false
    end

    if cur.scene == "exit_dialog" then
      if last_action_at < 0 or (now - last_action_at) >= action_cooldown then
        local cancel_btn = ui.find_text(cur.lines, { "取消", "返回" }, true)
        if cancel_btn then
          om.input.click_box(cancel_btn)
        else
          om.input.key_press(cfg.back_key)
        end
        last_action_at = now_sec()
      end
      return false
    end

    if allow_esc and cur.scene ~= "unknown" then
      if last_esc_at < 0 or (now - last_esc_at) >= action_cooldown then
        if max_esc_attempts ~= nil and esc_count >= max_esc_attempts then
          error(string.format("尝试 %d 次返回键后仍未确认回到大世界（当前画面：%s）", max_esc_attempts, tostring(cur.scene)))
        end
        esc_count = esc_count + 1
        om.task.log("info", string.format("第 %d 次按 %s 退出当前界面（%s）", esc_count, cfg.back_key, cur.scene))
        om.input.key_press(cfg.back_key)
        last_esc_at = now_sec()
      end
      return false
    end

    if M.handle_login_screen(cur, cfg, login_state) then
      unknown_since = nil
      return false
    end

    local has_ocr_text = type(cur.lines) == "table" and #cur.lines > 0
    if allow_esc and cur.scene == "unknown" and has_ocr_text then
      if unknown_since == nil then
        unknown_since = now
      elseif (now - unknown_since) >= unknown_esc_wait_sec
        and (last_esc_at < 0 or (now - last_esc_at) >= action_cooldown)
      then
        if max_esc_attempts ~= nil and esc_count >= max_esc_attempts then
          error(string.format("尝试 %d 次返回键后仍未确认回到大世界（当前画面：%s）", max_esc_attempts, tostring(cur.scene)))
        end
        esc_count = esc_count + 1
        om.task.log("info", string.format("未知界面持续停留且含文本，第 %d 次按 %s 退出", esc_count, cfg.back_key))
        om.input.key_press(cfg.back_key)
        last_esc_at = now_sec()
        unknown_since = nil
        return false
      end
    else
      unknown_since = nil
    end

    om.task.progress("等待游戏加载进入大世界…")
    return false
  end, {
    timeout_ms = timeout_ms,
    interval_ms = cfg.sample_interval_ms,
    stable_frames = 2,
  })

  if not ok or type(stable_snap) ~= "table" then
    error("等待进入目标画面超时（当前画面：" .. tostring(last_snap and last_snap.scene or "unknown") .. "）。")
  end

  return stable_snap
end

local MATERIAL_PAGE_HINTS = { "培养目标", "模拟领域", "凝素领域", "讨伐强敌", "战歌重奏", "无音清剿", "残象聚落" }
local WEEKLY_PAGE_HINTS = { "千道门扉", "千道门扉的异想", "冥歌海墟", "逆境深塔" }

local function is_on_guide_tab(snap, tab)
  if type(snap) ~= "table" then
    return false
  end
  if tab == "activity" then
    return snap.scene == "daily_activity"
  end
  if tab == "material" then
    return snap.scene == "guide_menu" and ui.has_any_text(snap.lines, MATERIAL_PAGE_HINTS, false)
  end
  if tab == "weekly" or tab == "periodic" then
    return snap.scene == "guide_menu" and ui.has_any_text(snap.lines, WEEKLY_PAGE_HINTS, false)
  end
  return snap.scene == "guide_menu" or snap.scene == "daily_activity"
end

--- 打开索拉指南并按需切换到目标页签（"activity" / "material" / "weekly"）。
function M.open_f2_book(target_tab, cfg)
  cfg = cfg or M.read_settings()
  local normalized_tab = target_tab == "periodic" and "weekly" or target_tab

  local snap = M.ensure_main({
    esc = true,
    allow_scenes = { "world", "guide_menu", "daily_activity" },
  }, cfg)

  if M.in_team_and_world(snap) then
    om.task.progress("打开索拉指南")
    om.input.key_press(cfg.guide_key)
    local f2_timeout = math.min(cfg.step_timeout_ms, 5000)
    local entered, next_snap = ui.read_stable_scene({
      timeout_ms = f2_timeout,
      interval_ms = cfg.sample_interval_ms,
      stable_frames = 2,
      expected_scenes = { "guide_menu", "daily_activity" },
    })
    snap = next_snap
    om.task.watch("scene", snap.scene, "当前画面")

    if not entered and M.in_team_and_world(snap) then
      om.task.log("warn", "按 " .. cfg.guide_key .. " 未打开指南，改用 Alt+点击右上角指南图标")
      om.input.key_down("ALT")
      om.task.sleep(50)
      om.input.click_box(om.asset.box("guide_icon_world"))
      om.task.sleep(20)
      om.input.key_up("ALT")
      entered, next_snap = ui.read_stable_scene({
        timeout_ms = cfg.step_timeout_ms,
        interval_ms = cfg.sample_interval_ms,
        stable_frames = 2,
        expected_scenes = { "guide_menu", "daily_activity" },
      })
      snap = next_snap
      om.task.watch("scene", snap.scene, "当前画面")
    end

    if not entered then
      error("已按索拉指南快捷键并尝试 Alt+点击图标，但超时未检测到指南或活跃度页。")
    end
  end

  if normalized_tab == nil or normalized_tab == "" or is_on_guide_tab(snap, normalized_tab) then
    return snap
  end

  if normalized_tab == "activity" then
    local bf <close> = om.window.capture()
    local tpl_tab = ui.find_book_tab(bf, "activity")
    local tab = ui.find_text(snap.lines, { "活跃度", "日常活跃度", "活跃任务" }, false)
    if tab then
      om.input.click_box(tab)
    elseif tpl_tab ~= nil then
      om.input.click_box(tpl_tab)
    else
      om.input.click_box(om.asset.box("guide_tab_activity"))
    end
    local entered, next_snap = ui.read_stable_scene({
      timeout_ms = cfg.step_timeout_ms,
      interval_ms = cfg.sample_interval_ms,
      stable_frames = 2,
      expected_scenes = { "daily_activity" },
    })
    snap = next_snap
    if not entered then
      error("点击活跃度入口后超时未进入活跃度页。")
    end
  elseif normalized_tab == "material" then
    local bf <close> = om.window.capture()
    local tpl_tab = ui.find_book_tab(bf, "material")
    local tab = ui.find_text(snap.lines, { "素材获取", "素材獲取" }, false)
    if tab then
      om.input.click_box(tab)
    elseif tpl_tab ~= nil then
      om.input.click_box(tpl_tab)
    else
      om.input.click_box(om.asset.box("guide_tab_material"))
    end
    local entered, next_snap = om.task.wait_until(function()
      local cur = ui.capture_and_inspect()
      if is_on_guide_tab(cur, "material") then
        return cur
      end
      return false
    end, { timeout_ms = cfg.step_timeout_ms, interval_ms = cfg.sample_interval_ms, stable_frames = 2 })
    snap = (entered and type(next_snap) == "table") and next_snap or ui.capture_and_inspect()
  elseif normalized_tab == "weekly" then
    local tab = ui.find_text(snap.lines, { "周期挑战", "週期挑戰" }, false)
    if tab then
      om.input.click_box(tab)
    else
      om.input.click_box(om.asset.box("guide_tab_weekly"))
    end
    local entered, next_snap = om.task.wait_until(function()
      local cur = ui.capture_and_inspect()
      if is_on_guide_tab(cur, "weekly") then
        return cur
      end
      return false
    end, { timeout_ms = cfg.step_timeout_ms, interval_ms = cfg.sample_interval_ms, stable_frames = 2 })
    snap = (entered and type(next_snap) == "table") and next_snap or ui.capture_and_inspect()
  end

  om.task.watch("scene", snap.scene, "当前画面")
  return snap
end

--- 1:1 对齐 BaseWWTask.open_boss_book（修正 canxiang y=0.83 与 mengyan 两步点击）。
function M.open_boss_book(name, after_sleep_ms)
  local x = 0.24
  local y = nil
  om.task.sleep(400)
  if name == "ningsu" then
    y = 0.40
  elseif name == "moni" then
    y = 0.30
  elseif name == "qiangdi" then
    y = 0.49
  elseif name == "wuyin" then
    y = 0.73
  elseif name == "zhange" then
    y = 0.61
  elseif name == "canxiang" then
    y = 0.83
  elseif name == "mengyan" then
    om.input.click(0.356, 0.882)
    om.task.sleep(after_sleep_ms or 2000)
    y = 0.86
  else
    error("未知的索拉指南分类：" .. tostring(name))
  end
  om.input.click(x, y)
  if after_sleep_ms == nil or after_sleep_ms > 0 then
    om.task.sleep(after_sleep_ms or 2000)
  end
end

--- 1:1 对齐 BaseWWTask._find_book_scroll_top。
local function find_book_scroll_top(frame)
  local roi = { x = 0.969, y = 0.191, w = 0.009, h = 0.080 }
  local min_w = math.max(1, math.floor(frame.width * (5 / 2560) + 0.5))
  local min_h = math.max(1, math.floor(frame.height * (10 / 1440) + 0.5))
  local ok, boxes = pcall(om.vision.find_color_rectangles, frame, roi, pre.BOOK_BAR_COLOR, {
    min_width = min_w,
    min_height = min_h,
    min_fill_ratio = 0.8,
    max_results = 2,
  })
  if ok and type(boxes) == "table" and #boxes > 0 then
    return boxes[1].y
  end
  return 424 / 2160
end

local function book_proceed_buttons(frame)
  local roi = { x = 0.9113, y = 0.229, w = 0.050, h = 0.632 }
  local ok, hits = pcall(om.vision.find_template, frame, Labels.boss_proceed, {
    box = roi,
    threshold = 0.8,
    max_results = 8,
  })
  if not ok or type(hits) ~= "table" then
    return {}
  end
  table.sort(hits, function(a, b) return (a.y or 0) < (b.y or 0) end)
  return hits
end

local function first_scroll_target(serial_number, scroll_y, item_h)
  local f0 <close> = om.window.capture()
  local buttons = book_proceed_buttons(f0)
  if #buttons < BOOK_VISIBLE_ROWS then
    return nil
  end
  local centers = {}
  for i, b in ipairs(buttons) do
    centers[i] = b.y + b.h * 0.5
  end
  local gaps = {}
  for i = 2, #centers do
    gaps[#gaps + 1] = centers[i] - centers[i - 1]
  end
  table.sort(gaps)
  local pitch = gaps[math.ceil(#gaps / 2)]
  if pitch < 0.08 then
    return nil
  end
  for _, g in ipairs(gaps) do
    if math.abs(g - pitch) > pitch * 0.2 then
      return nil
    end
  end
  if serial_number <= #buttons then
    return buttons[serial_number]
  end
  local anchor = centers[#centers]
  local radius = pitch * 0.32
  local src_box = { x = 0.39, y = math.max(0.0, anchor - radius), w = 0.29, h = math.min(0.99, radius * 2) }
  local search_box = { x = 0.39, y = 0.19, w = 0.29, h = math.max(0.05, math.min(0.99 - 0.19, anchor + radius - 0.19)) }
  for _, adj in ipairs({ 0, 0.55, 1.1 }) do
    om.input.click(BOOK_SCROLL_X, math.min(scroll_y + adj * item_h, BOOK_SCROLL_BOTTOM))
    om.task.sleep(1000)
    local cur <close> = om.window.capture()
    local ok_m, hits = pcall(om.vision.match_crop, cur, src_box, search_box, { threshold = 0.8, max_results = 3 })
    if ok_m and type(hits) == "table" and #hits > 0 then
      local peak = hits[1]
      local ambiguous = false
      for i = 2, #hits do
        if math.abs((hits[i].y + hits[i].h * 0.5) - (peak.y + peak.h * 0.5)) > pitch * 0.5
          and hits[i].score > peak.score - 0.05
        then
          ambiguous = true
          break
        end
      end
      if not ambiguous then
        local expected = peak.y + peak.h + (serial_number - #buttons) * pitch
        local found = {}
        for _, b in ipairs(book_proceed_buttons(cur)) do
          if math.abs((b.y + b.h * 0.5) - expected) < pitch * 0.25 then
            found[#found + 1] = b
          end
        end
        if #found == 1 then
          return found[1]
        end
      end
    end
  end
  return nil
end

--- 1:1 对齐 BaseWWTask.click_on_book_target（精确滚条计算 + 交叉分类标题高度 + 首滚标题匹配）。
function M.click_on_book_target(serial_number, total_number, structure)
  om.task.sleep(500)
  if serial_number < 1 or serial_number > total_number then
    error(string.format("索引越界：%d（最大 %d）", serial_number, total_number))
  end
  local cross = 0
  if type(structure) == "table" then
    local sum = 0
    for _, count in ipairs(structure) do
      sum = sum + count
      if serial_number > sum then
        cross = cross + 1
      else
        break
      end
    end
  end
  local headers = (type(structure) == "table" and #structure > 0) and (#structure - 1) or 0
  local header_h = 0.028
  local f0 <close> = om.window.capture()
  local bar_top = find_book_scroll_top(f0)
  local item_h = (BOOK_SCROLL_BOTTOM - bar_top - headers * header_h) / total_number
  local scroll_y = math.min(bar_top + item_h * serial_number + cross * header_h, BOOK_SCROLL_BOTTOM)
  local target = nil
  if serial_number <= BOOK_VISIBLE_ROWS then
    local buttons = book_proceed_buttons(f0)
    if serial_number <= #buttons then
      target = buttons[serial_number]
    end
  elseif serial_number <= BOOK_VISIBLE_ROWS + 2 and cross == 0 then
    target = first_scroll_target(serial_number, scroll_y, item_h)
    if target == nil then
      error("滚动后未找到目标 boss_proceed 按钮")
    end
  end
  if target == nil then
    om.input.click(BOOK_SCROLL_X, scroll_y)
    om.task.sleep(1000)
    local f1 <close> = om.window.capture()
    local buttons = book_proceed_buttons(f1)
    if serial_number > BOOK_VISIBLE_ROWS and structure and (#buttons == 3 or #buttons == 4)
      and buttons[#buttons].y < 0.73
    then
      om.input.click(BOOK_SCROLL_X, math.min(scroll_y + item_h * 0.55, BOOK_SCROLL_BOTTOM))
      om.task.sleep(1000)
      local f2 <close> = om.window.capture()
      buttons = book_proceed_buttons(f2)
    end
    if #buttons == 0 then
      error("未找到 boss_proceed 按钮")
    end
    target = buttons[#buttons]
  end
  om.input.click_box(target)
  om.task.sleep(1000)
  local wait_names = { Labels.fast_travel_custom, Labels.gray_teleport, Labels.remove_custom, TEAM_SCREEN_FEATURES[1], TEAM_SCREEN_FEATURES[2] }
  local ok_w, hit = om.task.wait_until(function()
    local cf <close> = om.window.capture()
    local ok_m, res = pcall(om.vision.find_template, cf, wait_names, { max_results = 1 })
    if ok_m and type(res) == "table" and #res > 0 then
      return res[1]
    end
    return false
  end, { timeout_ms = 10000, interval_ms = 300, stable_frames = 1 })
  if not ok_w or type(hit) ~= "table" then
    error("点击前往后未检测到传送或编队界面")
  end
  return hit.name == TEAM_SCREEN_FEATURES[1] or hit.name == TEAM_SCREEN_FEATURES[2]
end

--- 1:1 对齐 BaseWWTask.click_traval_button（含自定义锚点不再提醒与跳过对话确认）。
function M.click_travel_button()
  local names = { Labels.fast_travel_custom, Labels.gray_teleport, Labels.remove_custom }
  local f0 <close> = om.window.capture()
  local hit = nil
  for _, name in ipairs(names) do
    local ok_m, res = pcall(om.vision.find_template, f0, name, { threshold = 0.7, max_results = 1 })
    if ok_m and type(res) == "table" and #res > 0 then
      hit = res[1]
      hit.name = name
      break
    end
  end
  if hit == nil then
    return false
  end
  om.task.sleep(500)
  local f1 <close> = om.window.capture()
  local ok_m, res = pcall(om.vision.find_template, f1, hit.name, { threshold = 0.7, max_results = 1 })
  if not ok_m or type(res) ~= "table" or #res == 0 then
    return false
  end
  om.input.click_box(res[1])
  om.task.sleep(1000)
  if hit.name == Labels.fast_travel_custom then
    local ok_c, confirm = om.task.wait_until(function()
      local cf <close> = om.window.capture()
      local ok_cm, ch = pcall(om.vision.find_template, cf, {
        Labels.confirm_btn_hcenter_vcenter,
        Labels.confirm_btn_highlight_hcenter_vcenter,
      }, { threshold = 0.6, max_results = 1 })
      if ok_cm and type(ch) == "table" and #ch > 0 then
        return ch[1]
      end
      return false
    end, { timeout_ms = 2000, interval_ms = 200, stable_frames = 1 })
    if ok_c and type(confirm) == "table" then
      om.input.click(0.49, 0.55)
      om.task.sleep(500)
      om.input.click_box(confirm)
      om.task.sleep(500)
      ui.click_skip_dialog_confirm()
    end
  end
  if hit.name ~= Labels.remove_custom then
    om.task.wait_until(function()
      return ui.click_skip_dialog_confirm()
    end, { timeout_ms = 3000, interval_ms = 200, stable_frames = 1 })
  end
  return true
end

function M.wait_click_travel()
  local ok = om.task.wait_until(M.click_travel_button, { timeout_ms = 10000, interval_ms = 200, stable_frames = 1 })
  if not ok then
    error("等待点击快速旅行/传送按钮超时")
  end
end

function M.click_team_challenge()
  local ok, hit = om.task.wait_until(function()
    local f <close> = om.window.capture()
    local ok_m, res = pcall(om.vision.find_template, f, Labels.team_start_challenge, { max_results = 1 })
    if ok_m and type(res) == "table" and #res > 0 then
      return res[1]
    end
    return false
  end, { timeout_ms = 10000, interval_ms = 200, stable_frames = 1 })
  if not ok or type(hit) ~= "table" then
    error("未找到编队开启挑战按钮（team_start_challenge）")
  end
  om.task.sleep(500)
  om.input.click_box(hit)
  om.task.sleep(1000)
  om.task.wait_until(function()
    return ui.click_skip_dialog_confirm()
  end, { timeout_ms = 3000, interval_ms = 200, stable_frames = 1 })
end

--- 1:1 对齐 BaseWWTask.get_stamina。
function M.get_stamina(frame)
  local owns = frame == nil
  local f = owns and om.window.capture() or frame
  local lines = om.vision.ocr(f, { box = { x = 0.49, y = 0.0, w = 0.43, h = 0.10 } })
  if owns and f ~= nil then f:close() end
  if type(lines) ~= "table" or #lines == 0 then
    return -1, -1, -1
  end
  local current = 0
  local back_up = 0
  local found_any = false
  for _, line in ipairs(lines) do
    local txt = ui.compact(line.text)
    local cur_s = txt:match("(%d+)/%d+")
    if cur_s then
      current = tonumber(cur_s) or 0
      found_any = true
    else
      local num_s = txt:match("(%d+)")
      if num_s then
        back_up = tonumber(num_s) or 0
        found_any = true
      end
    end
  end
  if not found_any then
    return -1, -1, -1
  end
  om.task.watch("current_stamina", current, "当前波片")
  om.task.watch("back_up_stamina", back_up, "结晶单质")
  return current, back_up, current + back_up
end

--- 1:1 对齐 BaseWWTask.use_stamina（含 gem_add_stamina 备用波片流）。
function M.use_stamina(once, must_use)
  once = once or 60
  must_use = must_use or 0
  om.task.sleep(1000)
  local current, back_up, total = M.get_stamina()
  if current < 0 then
    error("无法读取当前结晶波片数量，终止领取以避免误消耗星声")
  end
  local used = once
  local use_double = false
  if current >= once * 2 then
    used = once * 2
    use_double = true
  elseif must_use > once and total >= once * 2 then
    used = once * 2
    use_double = true
  end
  local btn
  if use_double then
    btn = M.click_dialog_right_button()
  else
    btn = M.click_dialog_left_button()
  end
  om.task.sleep(500)
  local need_gem = om.task.wait_until(function()
    local cf <close> = om.window.capture()
    local ok_m, res = pcall(om.vision.find_template, cf, Labels.gem_add_stamina, {
      h_variance = 0.4,
      v_variance = 0.05,
      max_results = 1,
    })
    return ok_m and type(res) == "table" and #res > 0
  end, { timeout_ms = 2000, interval_ms = 200, stable_frames = 1 })
  if need_gem then
    om.input.click(0.70, 0.71)
    om.task.sleep(1000)
    om.input.click(0.70, 0.71)
    om.task.sleep(1000)
    M.back(1000)
    om.input.click_box(btn)
    om.task.sleep(1000)
  end
  current = current - used
  must_use = must_use - used
  total = total - used
  local can_continue = true
  if total < once then
    can_continue = false
  elseif must_use <= 0 and current < once then
    can_continue = false
  end
  return can_continue, used
end

--- 1:1 对齐 BaseWWTask.handle_claim_button / has_claim / has_claim_stamina。
function M.has_claim(frame)
  local in_team = ui.is_in_team(frame)
  if in_team then return false end
  local ok_m, res = pcall(om.vision.find_template, frame, Labels.claim_cancel_button_hcenter_vcenter, {
    h_variance = 0.05,
    v_variance = 0.1,
    threshold = 0.8,
    max_results = 1,
  })
  return ok_m and type(res) == "table" and #res > 0
end

function M.has_claim_stamina(frame)
  local in_team = ui.is_in_team(frame)
  return not in_team and ui.has_claim_stamina_sign(frame)
end

function M.handle_claim_button()
  local ok = om.task.wait_until(function()
    local f <close> = om.window.capture()
    return M.has_claim(f)
  end, { timeout_ms = 1500, interval_ms = 150, stable_frames = 1 })
  if ok then
    om.task.sleep(500)
    M.back(500)
    return true
  end
  return false
end

--- 1:1 对齐 BaseWWTask.walk_to_box / do_walk_to_box。
-- 修复 OK-WW Bug #1：按住右键进入奔跑态后，退出时正确抬起 mouse_up("right")（而非 Dodge Key）。
function M.do_walk_to_box(find_fn, opts)
  opts = opts or {}
  local time_out = opts.time_out or 30.0
  local end_cond = opts.end_condition
  local y_offset = opts.y_offset or 0.05
  local x_threshold = opts.x_threshold or 0.07
  local use_hook = opts.use_hook == true
  local cfg = opts.cfg or M.read_settings()

  if find_fn ~= nil then
    local ok_init = om.task.wait_until(function()
      local cf <close> = om.window.capture()
      if end_cond and end_cond(cf) then return true end
      return find_fn(cf) ~= nil
    end, { timeout_ms = math.max(500, math.floor(time_out * 1000)), interval_ms = 100, stable_frames = 1 })
    if not ok_init then
      error("walk_to_box 等待目标出现超时")
    end
  end

  local last_dir = nil
  local start = now_sec()
  local ended = false
  local running = false
  local last_target = nil
  local centered = false

  local function opposite(d)
    if d == "w" then return "s" end
    if d == "s" then return "w" end
    if d == "a" then return "d" end
    if d == "d" then return "a" end
    return "w"
  end

  local ok_loop, err = pcall(function()
    while (now_sec() - start) < time_out do
      om.task.check_cancelled()
      local f <close> = om.window.capture()
      if end_cond ~= nil then
        ended = end_cond(f)
        if ended then
          break
        end
      end
      local target = find_fn and find_fn(f) or nil
      if type(target) == "table" and target[1] ~= nil then
        target = target[1]
      end
      if target ~= nil then
        last_target = target
      end
      local next_dir
      if last_target == nil then
        next_dir = opposite(last_dir)
      else
        local cx = last_target.x + last_target.w * 0.5
        local cy = math.max(0, (last_target.y + last_target.h * 0.5) - y_offset)
        local x_abs = math.abs(cx - 0.5)
        local th = last_dir == nil and 0.04 or x_threshold
        centered = centered or (x_abs <= th)
        if not centered then
          next_dir = cx > 0.5 and "d" or "a"
        else
          local center_y = 0.5
          if last_dir == "s" then center_y = 0.45
          elseif last_dir == "w" then center_y = 0.6 end
          next_dir = cy > center_y and "s" or "w"
        end
      end
      if next_dir ~= last_dir then
        if last_dir ~= nil then
          om.input.key_up(string.upper(last_dir))
          om.task.sleep(10)
        end
        last_dir = next_dir
        if next_dir ~= nil then
          om.input.key_down(string.upper(next_dir))
        end
      end
      local ok_wall, wall_hits = pcall(om.vision.find_template, f, Labels.on_the_wall, { threshold = 0.7, max_results = 1 })
      local on_wall = ok_wall and type(wall_hits) == "table" and #wall_hits > 0
      if running then
        if not on_wall then
          om.input.mouse_up(0.5, 0.5, { button = "right" })
          running = false
        end
      elseif next_dir == "w" and on_wall then
        running = true
        om.input.mouse_down(0.5, 0.5, { button = "right" })
        om.task.sleep(100)
      end
      if use_hook and next_dir == "w" then
        local ok_tp, tp_hits = pcall(om.vision.find_template, f, Labels.tool_teleport, { threshold = 0.75, max_results = 1 })
        if ok_tp and type(tp_hits) == "table" and #tp_hits > 0 then
          om.input.key_press(cfg.tool_key)
          om.task.sleep(3000)
        end
      end
      om.task.sleep(20)
    end
  end)

  if last_dir ~= nil then
    pcall(om.input.key_up, string.upper(last_dir))
  end
  if running then
    pcall(om.input.mouse_up, 0.5, 0.5, { button = "right" })
  end
  if not ok_loop then
    error(err)
  end
  if end_cond == nil then
    return last_dir ~= nil
  end
  return ended
end

function M.walk_to_box(find_fn, opts)
  opts = opts or {}
  local total = opts.time_out or 30.0
  local start = now_sec()
  while (now_sec() - start) < total do
    local child = {}
    for k, v in pairs(opts) do child[k] = v end
    child.time_out = total - (now_sec() - start)
    local res = M.do_walk_to_box(find_fn, child)
    if res then
      return res
    end
  end
  return false
end

function M.find_treasure_icon(frame)
  local ok, hits = pcall(om.vision.find_template, frame, Labels.treasure_icon, {
    box = { x = 0.03, y = 0.10, w = 0.94, h = 0.71 },
    threshold = 0.8,
    target_height = 720,
    max_results = 1,
  })
  if ok and type(hits) == "table" and #hits > 0 then
    return hits[1]
  end
  return nil
end

function M.walk_to_treasure(send_f, raise_if_not_found, cfg)
  cfg = cfg or M.read_settings()
  local ok = M.walk_to_box(M.find_treasure_icon, {
    end_condition = function(f) return ui.find_f_with_text(f, { "领取", "領取", "Claim" }, { no_poll = true }) ~= nil end,
    cfg = cfg,
  })
  if not ok then
    ok = M.walk_to_box(M.find_treasure_icon, {
      end_condition = function(f) return ui.find_pick_up_f(f) ~= nil end,
      cfg = cfg,
    })
  end
  if not ok then
    error("无法走到领奖花（treasure_icon）")
  end
  if send_f ~= false then
    M.walk_until_f("w", 2.0, raise_if_not_found ~= false, 0, nil, false, false, cfg)
  end
  om.task.sleep(1000)
end

function M.send_key_and_wait_f(direction, raise_if_not_found, time_out, running, target_text, check_combat_fn, cfg)
  if time_out <= 0 then
    return false
  end
  local dir_key = string.upper(direction)
  om.input.key_down(dir_key)
  if running then
    om.task.sleep(100)
    om.input.mouse_down(0.5, 0.5, { button = "right" })
  end
  local ok_w, found = om.task.wait_until(function()
    local f <close> = om.window.capture()
    if ui.find_f_with_text(f, target_text, { no_poll = true }) ~= nil then
      return true
    end
    if check_combat_fn ~= nil and check_combat_fn(f) then
      return "combat"
    end
    return false
  end, { timeout_ms = math.floor(time_out * 1000), interval_ms = 50, stable_frames = 1 })
  om.input.key_up(dir_key)
  if running then
    om.task.sleep(100)
    om.input.mouse_up(0.5, 0.5, { button = "right" })
  end
  if not ok_w or not found then
    if raise_if_not_found then
      error("未能找到交互键 [F]")
    end
    return false
  end
  return found
end

function M.walk_until_f(direction, time_out, raise_if_not_found, backward_time, target_text, check_combat_fn, running, cfg)
  direction = direction or "w"
  time_out = time_out or 1.0
  backward_time = backward_time or 0
  local f0 <close> = om.window.capture()
  if ui.find_f_with_text(f0, target_text, { no_poll = true }) ~= nil then
    return true
  end
  om.input.click(0.5, 0.5, { button = "middle" })
  om.task.sleep(200)
  if backward_time > 0 then
    if M.send_key_and_wait_f("s", false, backward_time, running, target_text, check_combat_fn, cfg) then
      return true
    end
  end
  return M.send_key_and_wait_f(direction, raise_if_not_found ~= false, time_out, running, target_text, check_combat_fn, cfg)
end

function M.run_until(cond_fn, direction, time_out, raise_if_not_found, running, target_lock, post_walk_sec)
  if time_out <= 0 then return nil end
  local dir_key = string.upper(direction)
  om.input.key_down(dir_key)
  if running then
    om.task.sleep(100)
    om.input.mouse_down(0.5, 0.5, { button = "right" })
  end
  local start = now_sec()
  local result = nil
  local last_mid = -1
  while (now_sec() - start) < time_out do
    om.task.check_cancelled()
    local cur = cond_fn()
    if cur then
      result = cur
      break
    end
    if target_lock and (last_mid < 0 or (now_sec() - last_mid) >= 0.5) then
      om.input.click(0.5, 0.5, { button = "middle" })
      last_mid = now_sec()
    end
    om.task.sleep(20)
  end
  if result and post_walk_sec and post_walk_sec > 0 then
    om.task.sleep(post_walk_sec * 1000)
  end
  om.input.key_up(dir_key)
  if running then
    om.task.sleep(100)
    om.input.mouse_up(0.5, 0.5, { button = "right" })
  end
  if raise_if_not_found and not result then
    error("移动等待条件超时")
  end
  return result
end

--- 1:1 对齐 BaseWWTask.find_echos（使用 assets/echo_model/echo.onnx）。
function M.find_echos(frame, threshold)
  local ok, dets = pcall(om.vision.yolo_detect, frame, "echo_model/echo.onnx", {
    threshold = threshold or 0.3,
    class_id = 0,
    max_results = 20,
  })
  if not ok or type(dets) ~= "table" then
    return {}
  end
  for _, box in ipairs(dets) do
    box.y = box.y + box.h / 3.0
    box.h = 1.0 / math.max(1, frame.height)
  end
  return dets
end

function M.pick_echo(frame, cfg)
  cfg = cfg or M.read_settings()
  if ui.find_f_with_text(frame, { "吸收", "Absorb" }, { no_poll = true }) ~= nil then
    om.input.key_press(cfg.interact_key)
    if not M.handle_claim_button() then
      return true
    end
  end
  return false
end

function M.pick_f(frame, handle_claim, cfg)
  cfg = cfg or M.read_settings()
  if ui.find_pick_up_f(frame) ~= nil then
    om.input.key_press(cfg.interact_key)
    om.task.sleep(1000)
    if handle_claim == false then
      return true
    end
    if not M.handle_claim_button() then
      return true
    end
  end
  return false
end

function M.walk_to_yolo_echo(time_out, in_combat_fn, echo_threshold, cfg)
  time_out = time_out or 8.0
  echo_threshold = echo_threshold or 0.5
  cfg = cfg or M.read_settings()
  local last_dir = nil
  local start = now_sec()
  local no_echo_start = 0
  local picked = false
  local ok_loop, err = pcall(function()
    while (now_sec() - start) < time_out do
      om.task.check_cancelled()
      local f <close> = om.window.capture()
      if M.pick_f(f, true, cfg) then
        picked = true
        break
      end
      if in_combat_fn ~= nil and in_combat_fn(f) then
        break
      end
      local echos = M.find_echos(f, echo_threshold)
      local next_dir
      if #echos == 0 then
        if no_echo_start == 0 then
          no_echo_start = now_sec()
        elseif (now_sec() - no_echo_start) > 3.0 then
          break
        end
        next_dir = "w"
      else
        no_echo_start = 0
        local e = echos[1]
        local center_dist = (e.x + e.w * 0.5) - 0.5
        local th_px = (last_dir == nil) and 0.05 or 0.15
        local th_x = th_px * (f.height / math.max(1, f.width))
        if math.abs(center_dist) < th_x then
          next_dir = (e.y + e.h > 0.65) and "s" or "w"
        else
          next_dir = center_dist > 0 and "d" or "a"
        end
      end
      if next_dir ~= last_dir then
        if last_dir ~= nil then
          om.input.key_up(string.upper(last_dir))
          om.task.sleep(10)
        end
        last_dir = next_dir
        om.input.key_down(string.upper(next_dir))
      end
      om.task.sleep(30)
    end
  end)
  if last_dir ~= nil then
    pcall(om.input.key_up, string.upper(last_dir))
  end
  if not ok_loop then error(err) end
  return picked
end

function M.yolo_find_echo(opts)
  opts = opts or {}
  local use_color = opts.use_color == true
  local turn = opts.turn ~= false
  local time_out = opts.time_out or 8.0
  local threshold = opts.threshold or 0.5
  local cfg = opts.cfg or M.read_settings()
  local max_echo_count = 0

  local f0 <close> = om.window.capture()
  if M.pick_echo(f0, cfg) then
    om.task.sleep(500)
    return true, true
  end

  local front_box = { x = 0.35, y = 0.35, w = 0.30, h = 0.18 }
  for i = 0, 3 do
    if turn then
      om.input.click(0.5, 0.5, { button = "middle", hold_ms = 200 })
      om.task.sleep(1000)
    end
    local f <close> = om.window.capture()
    local echos = M.find_echos(f, threshold)
    if #echos > max_echo_count then max_echo_count = #echos end
    if #echos > 0 then
      return M.walk_to_yolo_echo(time_out, opts.in_combat_fn, threshold, cfg), max_echo_count > 1
    end
    if use_color then
      local ok_p, pct = pcall(om.vision.color_percent, f, front_box, pre.ECHO_COLOR)
      if ok_p and type(pct) == "number" and pct > 0.02 then
        return M.walk_to_yolo_echo(time_out, opts.in_combat_fn, threshold, cfg), max_echo_count > 1
      end
    end
    if not turn and i == 0 then
      return false, max_echo_count > 1
    end
    om.input.key_press("A", 50)
    om.task.sleep(500)
  end
  om.input.click(0.5, 0.5, { button = "middle", hold_ms = 200 })
  om.task.sleep(1000)
  return false, max_echo_count > 1
end

--- 1:1 对齐 BaseWWTask.rotate_arrow_and_find / get_mini_map_turn_angle。
function M.get_angle_between(my_angle, target_angle)
  local to_turn = target_angle - my_angle
  if to_turn > 180 then to_turn = to_turn - 360
  elseif to_turn < -180 then to_turn = to_turn + 360 end
  return to_turn
end

function M.rotate_arrow_and_find(frame)
  local angles = { start = 0, stop = 359, step = 1 }
  local roi = ui.feature_box(Labels.arrow, frame)
  local ok_c, hits = pcall(om.vision.match_rotated, frame, Labels.arrow, angles, {
    box = roi,
    threshold = 0.01,
    max_results = 1,
  })
  if ok_c and type(hits) == "table" and #hits > 0 then
    return hits[1].angle or 0, hits[1]
  end
  return 0, nil
end

function M.get_mini_map_turn_angle(frame, feature_name, threshold, x_offset, y_offset)
  local box = ui.hud_box(Labels.box_minimap, frame) or ui.feature_box(Labels.box_minimap, frame)
  if box == nil then
    return nil
  end
  local ok, hits = pcall(om.vision.find_template, frame, feature_name, {
    box = box,
    threshold = threshold or 0.72,
    max_results = 1,
  })
  if not ok or type(hits) ~= "table" or #hits == 0 then
    return nil
  end
  local t = hits[1]
  local tx = t.x + t.w * (0.5 + (x_offset or 0))
  local ty = t.y + t.h * (0.5 + (y_offset or 0))
  local cx = box.x + box.w * 0.5
  local cy = box.y + box.h * 0.5
  local deg = math.deg(math.atan(ty - cy, tx - cx))
  if deg < 0 then deg = deg + 360 end
  local my_angle = M.rotate_arrow_and_find(frame)
  return M.get_angle_between(my_angle, deg)
end

function M.change_time_to_night()
  om.input.key_press("ESC")
  om.task.sleep(1000)
  om.input.click(0.71, 0.96)
  om.task.sleep(2000)
  om.input.click(0.19, 0.14)
  om.task.sleep(1000)
  for _ = 1, 3 do
    om.input.click(0.82, 0.53)
    om.task.sleep(1000)
  end
  om.input.click(0.52, 0.90)
  om.task.sleep(6000)
  om.input.key_press("ESC")
  om.task.sleep(1000)
  om.input.key_press("ESC")
  om.task.sleep(1000)
end

--- 传送至信标复活回血（严格按 OK-WW map_way_point_big / map_way_point 寻找，移除盲点 (0.48, 0.48)）。
function M.teleport_to_heal(cfg)
  cfg = cfg or M.read_settings()
  M.ensure_main({ esc = true, max_esc_attempts = 8 }, cfg)
  om.task.progress("打开地图寻找信标复活回血")
  om.input.key_press(cfg.map_key, 80)
  om.task.sleep(1200)

  local snap = ui.capture_and_inspect()
  if snap.scene == "world" then
    M.open_f2_book("material", cfg)
    M.open_boss_book("qiangdi", 900)
    local f_list <close> = om.window.capture()
    local buttons = book_proceed_buttons(f_list)
    if #buttons == 0 then
      error("无法通过索拉指南打开地图寻找复活信标")
    end
    om.input.click_box(buttons[1])
    om.task.sleep(1400)
  end

  local f_map <close> = om.window.capture()
  local ok_wp, hits = pcall(om.vision.find_template, f_map, { Labels.map_way_point_big, Labels.map_way_point }, { max_results = 6 })
  if ok_wp and type(hits) == "table" and #hits > 0 then
    table.sort(hits, function(a, b)
      local da = (a.x - 0.5) ^ 2 + (a.y - 0.5) ^ 2
      local db = (b.x - 0.5) ^ 2 + (b.y - 0.5) ^ 2
      return da < db
    end)
    for idx, wp in ipairs(hits) do
      om.input.click_box(wp)
      om.task.sleep(1000)
      if M.click_travel_button() then
        break
      end
      if idx < #hits then
        om.input.click(0.06, 0.50)
        om.task.sleep(500)
      end
    end
  else
    om.task.log("warn", "地图界面未识别到传送点模板，退出地图")
  end

  M.ensure_main({ esc = true, max_esc_attempts = 8, timeout_ms = 30000 }, cfg)
  om.task.sleep(2000)
  return true
end

function M.ensure_team_healthy(cfg)
  cfg = cfg or M.read_settings()
  local snap = ui.capture_and_inspect()
  local has_dead = type(snap.dead_slots) == "table" and #snap.dead_slots > 0
  if snap.scene == "revive_dialog" or has_dead then
    M.teleport_to_heal(cfg)
    return true
  end
  return false
end

return M
