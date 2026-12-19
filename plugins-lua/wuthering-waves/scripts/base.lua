-- 鸣潮插件公共任务底座（参照 OK-WW BaseWWTask 架构：登录/月卡/大世界就绪与索拉指南打开）。

local ui = require("ui")

local M = {}

local CHAR_BADGE_FEATURES = {
  "char_1_badge",
  "char_2_badge",
  "char_3_badge",
}

local PRIMARY_LOGIN_BUTTONS = {
  "点击进入游戏",
  "进入游戏",
  "开始游戏",
  "点击连接",
}

local CENTER_LOGIN_BUTTONS = {
  "登录",
  "登入",
}

local registered_char_badges = nil
local default_login_state = { last_click_at = -1, last_scene = nil }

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

local function is_fast_mode(cfg)
  return (cfg and cfg.step_timeout_ms or 12000) < 5000
end

local function read_key_setting(s, key, fallback)
  if type(s) == "table" and type(s[key]) == "string" and s[key] ~= "" then
    return s[key]
  end
  return fallback
end

--- 统一读取插件设置。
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
    interact_key = read_key_setting(s, "interactKey", "F"),
    dodge_key = read_key_setting(s, "dodgeKey", "LSHIFT"),
    jump_key = read_key_setting(s, "jumpKey", "SPACE"),
    bag_key = read_key_setting(s, "bagKey", "B"),
    step_timeout_ms = M.clamp_int(s.stepTimeoutMs, 12000, 100, 60000),
    login_timeout_ms = M.clamp_int(s.loginTimeoutMs, 120000, 1000, 600000),
  }
end

--- 校验游戏窗口是否可发送后台输入，不可用时提示管理员权限要求。
function M.require_input_ready(ready)
  if not ready or ready.can_input ~= true then
    error("当前游戏窗口不可发送后台输入，请以管理员权限运行 OneManager（勿以更高权限运行游戏），或在游戏设置中切换输入方式。")
  end
end

local function get_registered_char_badges()
  if registered_char_badges ~= nil then
    return registered_char_badges
  end
  local found = {}
  for _, name in ipairs(CHAR_BADGE_FEATURES) do
    local ok = pcall(om.asset.feature, name)
    if ok then
      found[#found + 1] = name
    end
  end
  registered_char_badges = found
  return registered_char_badges
end

--- 判断是否处于大世界且在编队中：优先复用同帧角色数字标模板结果，未配置模板时回退 OCR 大世界判定。
function M.in_team_and_world(snap, frame)
  if type(snap) == "table" and type(snap.in_team_badges) == "number" then
    if snap.in_team_badges >= 1 and snap.in_team_badges <= 2 then
      return true
    end
  end
  return type(snap) == "table" and snap.scene == "world"
end

--- 处理月卡弹窗：点击空白关闭区并轮询确认退出月卡/获得物品弹窗（参考 OK-WW BaseWWTask.handle_monthly_card）。
function M.handle_monthly_card(snap, cfg)
  cfg = cfg or M.read_settings()
  if type(snap) ~= "table" or snap.scene ~= "monthly_card" then
    return false
  end
  om.task.progress("关闭月卡弹窗")
  om.task.log("info", "检测到月卡弹窗，点击空白处关闭并确认退出")
  local wait_ms = is_fast_mode(cfg) and cfg.sample_interval_ms or 1200
  local max_clicks = is_fast_mode(cfg) and 1 or 3
  for _ = 1, max_clicks do
    om.input.click_box(om.asset.box("blank_dismiss"))
    om.task.sleep(wait_ms)
    if is_fast_mode(cfg) then
      break
    end
    local after = ui.capture_and_inspect()
    if after.scene ~= "monthly_card" and after.scene ~= "reward_popup" then
      break
    end
  end
  return true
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
      if cx >= 0.25 and cx <= 0.75 and cy >= 0.25 and cy <= 0.98 then
        return line
      end
    end
  end
  return nil
end

--- 处理登录验证拦截、隐私协议弹窗与登录界面进入按钮。
function M.handle_login_screen(snap, cfg, state)
  cfg = cfg or M.read_settings()
  state = type(state) == "table" and state or default_login_state
  if type(snap) ~= "table" then
    return false
  end

  if snap.scene == "cloud_disconnect" then
    local reconnect_btn = ui.find_text(snap.lines, { "重新连接", "重试", "确认", "确定", "確認" }, false)
    om.task.progress("检测到网络/云游戏断线弹窗，尝试重连")
    om.task.log("warn", "检测到断线弹窗（cloud_disconnect），点击重连/确认")
    if reconnect_btn ~= nil then
      om.input.click_box(reconnect_btn)
    else
      om.input.click_box(om.asset.box("login_enter"))
    end
    om.task.sleep(is_fast_mode(cfg) and cfg.sample_interval_ms or 2500)
    state.last_scene = "cloud_disconnect"
    state.last_click_at = os.clock()
    return true
  end

  if snap.scene == "restart_dialog" then
    local confirm_btn = ui.find_text(snap.lines, { "确认", "确定", "確認" }, false)
    om.task.progress("检测到热更重启提示，点击确认并等待客户端重启")
    om.task.log("info", "检测到「游戏即将重启」提示，点击确认等待重新加载")
    if confirm_btn ~= nil then
      om.input.click_box(confirm_btn)
    else
      om.input.click_box(om.asset.box("login_enter"))
    end
    om.task.sleep(is_fast_mode(cfg) and cfg.sample_interval_ms or 3000)
    state.last_scene = "restart_dialog"
    state.last_click_at = os.clock()
    return true
  end

  if snap.scene == "auth_required" then
    error("检测到登录验证或客户端更新弹窗，请手动处理。")
  end

  local is_privacy = snap.scene == "privacy_dialog"
    or (ui.has_any_text(snap.lines, { "同意" }, false) and ui.has_any_text(snap.lines, { "隐私" }, false))
  if is_privacy then
    local cooldown = is_fast_mode(cfg) and (cfg.sample_interval_ms / 1000) or 1.5
    local now = os.clock()
    if state.last_scene ~= "privacy_dialog" or state.last_click_at < 0 or (now - state.last_click_at) >= cooldown then
      local agree_btn = ui.find_text(snap.lines, { "同意" }, false)
      om.task.progress("检测到隐私协议弹窗，点击同意")
      if agree_btn then
        om.task.log("info", "检测到隐私协议弹窗，点击「" .. tostring(agree_btn.text) .. "」")
        om.input.click_box(agree_btn)
      else
        om.task.log("warn", "检测到隐私协议弹窗但未定位到同意按钮，点击中心确认区")
        om.input.click_box(om.asset.box("login_enter"))
      end
      state.last_click_at = os.clock()
      state.last_scene = "privacy_dialog"
    end
    return true
  end

  local login_btn = find_login_button(snap.lines)
  if snap.scene == "login_screen" or login_btn ~= nil then
    local now = os.clock()
    -- 参考 OK-WW wait_login (#1356)：非快速模式下首次看到登录页先静置 3.5s，避免打断游戏自动登录。
    if not is_fast_mode(cfg) then
      if state.login_first_seen_at == nil or state.last_scene ~= "login_screen" then
        state.login_first_seen_at = now
        state.last_scene = "login_screen"
        om.task.progress("检测到登录界面，静置等待自动登录确认")
        om.task.sleep(500)
        return true
      end
      if (now - state.login_first_seen_at) < 3.5 then
        om.task.sleep(500)
        return true
      end
    end
    local cooldown = is_fast_mode(cfg) and (cfg.sample_interval_ms / 1000) or 2.5
    if state.last_scene ~= "login_screen" or state.last_click_at < 0 or (now - state.last_click_at) >= cooldown then
      om.task.progress("检测到登录界面，点击进入游戏")
      if login_btn then
        om.task.log("info", "检测到登录界面，点击「" .. tostring(login_btn.text) .. "」")
        om.input.click_box(login_btn)
      elseif ui.has_any_text(snap.lines, { "切换账号", "点击连接" }, false) then
        om.task.log("info", "检测到登录界面，点击底部连接进入区域")
        om.input.click_box(om.asset.box("login_connect_bottom"))
      else
        om.task.log("info", "检测到登录界面，点击预设进入区域")
        om.input.click_box(om.asset.box("login_enter"))
      end
      state.last_click_at = os.clock()
      state.last_scene = "login_screen"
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

--- 确保进入大世界（或允许的场景集合），自动处理登录界面、隐私协议、月卡、奖励弹窗、退出弹窗与菜单返回。
-- opts: { esc?: boolean(默认 true), timeout_ms?: integer, allow_scenes?: string[], max_esc_attempts?: integer }
function M.ensure_main(opts, cfg)
  opts = type(opts) == "table" and opts or {}
  cfg = cfg or M.read_settings()

  local allow_esc = opts.esc ~= false
  local allow_scenes = opts.allow_scenes
  local max_esc_attempts = opts.max_esc_attempts and M.clamp_int(opts.max_esc_attempts, 5, 1, 20) or nil
  local timeout_ms = tonumber(opts.timeout_ms)
  if timeout_ms == nil then
    timeout_ms = is_fast_mode(cfg) and cfg.step_timeout_ms or cfg.login_timeout_ms
  end

  local login_state = { last_click_at = -1, last_scene = nil }
  local last_action_at = -1
  local last_esc_at = -1
  local unknown_since = nil
  local esc_count = 0
  local last_snap = nil
  local last_logged_scene = nil
  local unknown_esc_wait_sec = (is_fast_mode(cfg) and (cfg.sample_interval_ms * 2) or 8000) / 1000

  local ok, stable_snap = om.task.wait_until(function()
    -- 1:1 对应 OK-WW BaseWWTask.is_main：先走纯模板互斥检测（0 OCR），未命中大世界/副本时才跑 OCR。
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
      -- 若处于副本场地内（互斥判定：illusive_realm_exit 命中 且 world_earth_icon 未命中 且 在队内）且需要回到大世界，按 ESC 并等待离开确认弹窗。
      if allow_esc and cur.in_realm == true and opts.allow_in_realm ~= true then
        if last_esc_at < 0 or (os.clock() - last_esc_at) >= 3.0 then
          om.task.progress("检测到位于副本内，正在退出返回大世界")
          om.task.log("info", "检测到副本退出门图标（in_realm=true），按 " .. cfg.back_key .. " 离开副本")
          om.input.key_press(cfg.back_key)
          om.task.sleep(is_fast_mode(cfg) and cfg.sample_interval_ms or 900)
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
              om.task.log("info", "点击离开副本弹窗右侧确认按钮 (0.65, 0.63)")
              om.input.click(0.65, 0.63)
            end
          end
          last_esc_at = os.clock()
        end
        return false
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

    if cur.scene == "privacy_dialog" or cur.scene == "login_screen" then
      M.handle_login_screen(cur, cfg, login_state)
      return false
    end

    local action_cooldown = is_fast_mode(cfg) and (cfg.sample_interval_ms / 1000) or 1.5
    local now = os.clock()

    if cur.scene == "reward_popup" then
      if last_action_at < 0 or (now - last_action_at) >= action_cooldown then
        om.task.progress("关闭奖励弹窗")
        om.task.log("info", "检测到奖励弹窗，点击空白处关闭")
        om.input.click_box(om.asset.box("blank_dismiss"))
        last_action_at = os.clock()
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
          om.task.log("info", "模板命中离开副本确认按钮：" .. tostring(tpl_confirm.name))
          om.input.click_box(tpl_confirm)
        elseif confirm ~= nil and (tonumber(confirm.y) or 0) >= 0.55 then
          om.task.log("info", "点击离开副本确认按钮：「" .. tostring(confirm.text) .. "」")
          om.input.click_box(confirm)
        else
          om.task.log("info", "点击离开副本弹窗右侧确认按钮 (0.65, 0.63)")
          om.input.click(0.65, 0.63)
        end
        last_action_at = os.clock()
      end
      return false
    end

    if cur.scene == "exit_dialog" then
      if last_action_at < 0 or (now - last_action_at) >= action_cooldown then
        om.task.log("warn", "检测到退出游戏弹窗，自动取消返回")
        local cancel_btn = ui.find_text(cur.lines, { "取消", "返回" }, true)
        if cancel_btn then
          om.input.click_box(cancel_btn)
        else
          om.input.key_press(cfg.back_key)
        end
        last_action_at = os.clock()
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
        last_esc_at = os.clock()
      end
      return false
    end

    -- 某些加载后过渡登录页可能未命中主关键词，兜底交给 handle_login_screen 检查中心区登录按钮。
    if M.handle_login_screen(cur, cfg, login_state) then
      unknown_since = nil
      return false
    end

    -- 未知界面（如地图、背包、角色详情、活动页等）：有 OCR 文本且连续停留超过阈值时自动尝试按 ESC 退出。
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
        om.task.progress("未知界面尝试按返回键退出")
        om.task.log("info", string.format("未知界面持续停留且含文本，第 %d 次按 %s 尝试退出返回大世界", esc_count, cfg.back_key))
        om.input.key_press(cfg.back_key)
        last_esc_at = os.clock()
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
    error(
      "等待进入目标画面超时，未能连续两帧确认当前游戏画面（当前画面："
        .. tostring(last_snap and last_snap.scene or "unknown")
        .. "）。"
    )
  end

  return stable_snap
end

local MATERIAL_PAGE_HINTS = {
  "培养目标",
  "模拟领域",
  "凝素领域",
  "讨伐强敌",
  "战歌重奏",
  "无音清剿",
  "残象聚落",
}

local WEEKLY_PAGE_HINTS = {
  "千道门扉",
  "千道门扉的异想",
  "冥歌海墟",
  "逆境深塔",
}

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

--- 打开索拉指南并按需切换到目标页签（"activity" / "material" / "weekly"）；按 F2 无响应时自动 Alt+点击右上角指南图标。
function M.open_f2_book(target_tab, cfg)
  cfg = cfg or M.read_settings()
  local normalized_tab = target_tab == "periodic" and "weekly" or target_tab

  local snap = M.ensure_main({
    esc = true,
    allow_scenes = { "world", "guide_menu", "daily_activity" },
  }, cfg)

  if M.in_team_and_world(snap) then
    om.task.progress("打开索拉指南")
    om.task.log("info", "在大世界按 " .. cfg.guide_key .. " 打开索拉指南")
    om.input.key_press(cfg.guide_key)

    local f2_timeout = is_fast_mode(cfg)
      and math.max(math.floor(cfg.step_timeout_ms / 2), cfg.sample_interval_ms * 3)
      or math.min(cfg.step_timeout_ms, 5000)

    local entered, next_snap = ui.read_stable_scene({
      timeout_ms = f2_timeout,
      interval_ms = cfg.sample_interval_ms,
      stable_frames = 2,
      expected_scenes = { "guide_menu", "daily_activity" },
    })
    snap = next_snap
    om.task.watch("scene", snap.scene, "当前画面")

    if not entered and M.in_team_and_world(snap) then
      om.task.progress("快捷键未响应，尝试 Alt+点击索拉指南图标")
      om.task.log("warn", "按 " .. cfg.guide_key .. " 后仍停留在大世界，改用 Alt+点击右上角索拉指南图标")
      om.input.hold_key("ALT", 120, function()
        om.input.click_box(om.asset.box("guide_icon_world"))
        return false
      end)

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
    om.task.progress("切换至活跃度页")
    if tab then
      om.task.log("info", "点击索拉指南中的「活跃度」文字入口")
      om.input.click_box(tab)
    elseif tpl_tab ~= nil then
      om.task.log("info", "模板命中索拉指南「活跃度」图标：" .. tostring(tpl_tab.name))
      om.input.click_box(tpl_tab)
    else
      om.task.log("info", "索拉指南为图标侧栏，点击首个「活跃度」图标页签")
      om.input.click_box(om.asset.box("guide_tab_activity"))
    end

    local entered, next_snap = ui.read_stable_scene({
      timeout_ms = cfg.step_timeout_ms,
      interval_ms = cfg.sample_interval_ms,
      stable_frames = 2,
      expected_scenes = { "daily_activity" },
    })
    snap = next_snap
    om.task.watch("scene", snap.scene, "当前画面")
    if not entered then
      error("点击活跃度入口后超时未进入活跃度页。")
    end
  elseif normalized_tab == "material" then
    local bf <close> = om.window.capture()
    local tpl_tab = ui.find_book_tab(bf, "material")
    local tab = ui.find_text(snap.lines, { "素材获取", "素材獲取" }, false)
    om.task.progress("切换至素材获取页")
    if tab then
      om.task.log("info", "点击索拉指南中的「素材获取」文字入口")
      om.input.click_box(tab)
    elseif tpl_tab ~= nil then
      om.task.log("info", "模板命中索拉指南「素材获取」图标：" .. tostring(tpl_tab.name))
      om.input.click_box(tpl_tab)
    else
      om.task.log("info", "索拉指南为图标侧栏，点击「素材获取」图标页签")
      om.input.click_box(om.asset.box("guide_tab_material"))
    end

    local entered, next_snap = om.task.wait_until(function()
      local cur = ui.capture_and_inspect()
      if is_on_guide_tab(cur, "material") then
        return cur
      end
      return false
    end, {
      timeout_ms = cfg.step_timeout_ms,
      interval_ms = cfg.sample_interval_ms,
      stable_frames = 2,
    })
    if entered and type(next_snap) == "table" then
      snap = next_snap
      om.task.watch("scene", snap.scene, "当前画面")
    else
      snap = ui.capture_and_inspect()
      om.task.watch("scene", snap.scene, "当前画面")
    end
  elseif normalized_tab == "weekly" then
    local tab = ui.find_text(snap.lines, { "周期挑战", "週期挑戰" }, false)
    om.task.progress("切换至周期挑战页")
    if tab then
      om.task.log("info", "点击索拉指南中的「周期挑战」文字入口")
      om.input.click_box(tab)
    else
      om.task.log("info", "索拉指南为图标侧栏，点击「周期挑战」图标页签")
      om.input.click_box(om.asset.box("guide_tab_weekly"))
    end

    local entered, next_snap = om.task.wait_until(function()
      local cur = ui.capture_and_inspect()
      if is_on_guide_tab(cur, "weekly") then
        return cur
      end
      return false
    end, {
      timeout_ms = cfg.step_timeout_ms,
      interval_ms = cfg.sample_interval_ms,
      stable_frames = 2,
    })
    if entered and type(next_snap) == "table" then
      snap = next_snap
      om.task.watch("scene", snap.scene, "当前画面")
    else
      snap = ui.capture_and_inspect()
      om.task.watch("scene", snap.scene, "当前画面")
    end
  end

  return snap
end

--- 按 M 开地图（若后台消息未响应 M 则回退通过 F2 讨伐强敌→前往打开地图），
-- 点击传送点并执行「快速旅行/传送」回到大世界，借助信标自动复活并回满全队血量（参考 OK-WW teleport_to_heal）。
function M.teleport_to_heal(cfg)
  cfg = cfg or M.read_settings()
  M.ensure_main({ esc = true, max_esc_attempts = 8 }, cfg)

  om.task.progress("打开地图寻找信标复活回血")
  local map_key = cfg.map_key or "M"
  om.task.log("info", "按 " .. map_key .. " 尝试打开大地图寻找传送点回血")
  om.input.key_press(map_key, 80)
  om.task.sleep(cfg.step_timeout_ms < 5000 and cfg.sample_interval_ms or 1200)

  local snap = ui.capture_and_inspect()
  -- 若仍在 world（某些窗口配置下后台 M 键不响应），回退 F2 素材获取 -> 讨伐强敌 -> 首个「前往」打开地图。
  if snap.scene == "world" then
    om.task.log("info", "按 " .. map_key .. " 未打开地图，改用 F2 → 讨伐强敌 → 前往 打开地图信标")
    local guide = M.open_f2_book("material", cfg)
    local boss_cat = ui.find_text(guide.lines, { "讨伐强敌", "討伐強敵" }, false)
    if boss_cat ~= nil then
      om.input.click_box(boss_cat)
    else
      om.input.click(0.24, 0.49)
    end
    om.task.sleep(cfg.step_timeout_ms < 5000 and cfg.sample_interval_ms or 900)
    local list_snap = ui.capture_and_inspect()
    local go_btn = nil
    for _, line in ipairs(list_snap.lines or {}) do
      if type(line) == "table" and ((tonumber(line.x) or 0) >= 0.70)
        and ui.has_any_text({ line }, { "前往", "追踪" }, false)
      then
        go_btn = line
        break
      end
    end
    if go_btn ~= nil then
      om.input.click_box(go_btn)
    else
      om.input.click(0.935, 0.300)
    end
    om.task.sleep(cfg.step_timeout_ms < 5000 and cfg.sample_interval_ms or 1400)
    snap = ui.capture_and_inspect()
  end

  -- 在地图上寻找「快速旅行 / 传送」按钮；按距离遍历候选信标，遇重叠图标列表点左侧空白关闭后试下一个（参考 OK-WW _travel_to_nearest_waypoint）。
  local travel_btn = ui.find_text(snap.lines, { "快速旅行", "传送", "傳送" }, false)
  if travel_btn == nil then
    local candidates = {}
    local ok_feat = pcall(om.asset.feature, "map_way_point")
    if ok_feat then
      local frame <close> = om.window.capture()
      local ok_m, hits = pcall(om.vision.find_template, frame, "map_way_point", { max_results = 6 })
      if ok_m and type(hits) == "table" and #hits > 0 then
        table.sort(hits, function(a, b)
          local da = ((a.x or 0) - 0.5) ^ 2 + ((a.y or 0) - 0.5) ^ 2
          local db = ((b.x or 0) - 0.5) ^ 2 + ((b.y or 0) - 0.5) ^ 2
          return da < db
        end)
        candidates = hits
      end
    end
    if #candidates == 0 then
      candidates = { { x = 0.48, y = 0.48, w = 0.04, h = 0.04 } }
    end
    local wait_ms = cfg.step_timeout_ms < 5000 and cfg.sample_interval_ms or 1200
    for idx, wp in ipairs(candidates) do
      om.input.click_box(wp)
      om.task.sleep(wait_ms)
      snap = ui.capture_and_inspect()
      travel_btn = ui.find_text(snap.lines, { "快速旅行", "传送", "傳送" }, false)
      if travel_btn ~= nil then
        break
      end
      if idx < #candidates then
        -- 关闭可能弹出的重叠图标列表再试下一个信标
        om.input.click(0.06, 0.50)
        om.task.sleep(cfg.step_timeout_ms < 5000 and cfg.sample_interval_ms or 500)
      end
    end
  end

  if travel_btn ~= nil then
    om.task.progress("传送至信标复活回血")
    om.task.log("info", "点击地图「" .. tostring(travel_btn.text) .. "」传送至信标复活回血")
    om.input.click_box(travel_btn)
    om.task.sleep(cfg.step_timeout_ms < 5000 and cfg.sample_interval_ms or 2000)
  else
    om.task.log("warn", "地图界面未识别到「快速旅行/传送」按钮，退出地图返回大世界")
  end

  M.ensure_main({ esc = true, max_esc_attempts = 8, timeout_ms = math.max(cfg.step_timeout_ms * 2, 30000) }, cfg)
  om.task.sleep(cfg.step_timeout_ms < 5000 and cfg.sample_interval_ms or 2000)
  return true
end

--- 进副本前检查队伍健康度：若检测到倒下槽位或复苏弹窗，先传送至信标自动复活回血。
function M.ensure_team_healthy(cfg)
  cfg = cfg or M.read_settings()
  local snap = ui.capture_and_inspect()
  local has_dead = type(snap.dead_slots) == "table" and #snap.dead_slots > 0
  if snap.scene == "revive_dialog" or has_dead then
    local detail = has_dead and ("槽位 " .. table.concat(snap.dead_slots, ",")) or "复苏弹窗"
    om.task.log("warn", "进本前检测到队伍有倒下角色（" .. detail .. "），先传送至信标复活回血")
    M.teleport_to_heal(cfg)
    return true
  end
  return false
end

return M
