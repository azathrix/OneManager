-- 鸣潮通用战斗引擎：键位上下文、脱战判定、自定义战斗轴解析、智能/自定义轮换主循环与独立战斗任务入口。

local base = require("base")
local ui = require("ui")
local chars = require("chars")

local M = {}

local DEFAULT_TEAM = { "generic", "sanhua", "verina" }

local TEAM_PRESET_DEFAULTS = {
  team1 = {
    name = "主力队",
    slots = { "generic", "sanhua", "verina" },
    mode = "smart",
    axis = "3:E,Q,R; 2:E,R,H700,Q; 1:R,E,A4,H700,Q",
    auto_lock = true,
  },
  team2 = {
    name = "副队",
    slots = { "generic", "generic", "verina" },
    mode = "smart",
    axis = "",
    auto_lock = true,
  },
  team3 = {
    name = "海墟下半队",
    slots = { "generic", "generic", "verina" },
    mode = "smart",
    axis = "",
    auto_lock = true,
  },
}

-- 副本结算、领奖弹窗与非战斗交互界面关键词（不含裸「确认」，避免战斗中误触发）。
local SETTLE_KEYWORDS = {
  "挑战成功",
  "挑战失败",
  "重新挑战",
  "再次挑战",
  "领取奖励",
  "退出副本",
  "离开副本",
  "离开秘境",
}

local NON_COMBAT_SCENES = {
  reward_popup = "reward_popup",
  revive_dialog = "char_dead",
  realm_exit_dialog = "realm_exit_dialog",
  exit_dialog = "exit_dialog",
  daily_activity = "daily_activity",
  guide_menu = "guide_menu",
  login_screen = "login_screen",
  monthly_card = "monthly_card",
  auth_required = "auth_required",
}

local has_no_target_feature = nil

local function check_no_target_registered()
  if has_no_target_feature ~= nil then
    return has_no_target_feature
  end
  local ok = pcall(om.asset.feature, "no_target")
  has_no_target_feature = ok == true
  return has_no_target_feature
end

local function read_key(raw, field, fallback)
  if type(raw) == "table" and type(raw[field]) == "string" and raw[field] ~= "" then
    return raw[field]
  end
  return fallback
end

--- 从插件设置或传入 cfg 解析战斗键位映射。
local function resolve_keys(cfg)
  local settings = om.task.settings()
  if type(settings) ~= "table" then
    settings = {}
  end
  local src = type(cfg) == "table" and cfg or settings
  local keys_tbl = type(src.keys) == "table" and src.keys or src

  return {
    skill = read_key(keys_tbl, "skill", read_key(settings, "skillKey", "E")),
    liberation = read_key(keys_tbl, "liberation", read_key(settings, "liberationKey", "R")),
    echo = read_key(keys_tbl, "echo", read_key(settings, "echoKey", "Q")),
    dodge = read_key(keys_tbl, "dodge", read_key(settings, "dodgeKey", "LSHIFT")),
    jump = read_key(keys_tbl, "jump", read_key(settings, "jumpKey", "SPACE")),
    basic = read_key(keys_tbl, "basic", read_key(settings, "basicKey", "LMB")),
    switch1 = read_key(keys_tbl, "switch1", "1"),
    switch2 = read_key(keys_tbl, "switch2", "2"),
    switch3 = read_key(keys_tbl, "switch3", "3"),
  }
end

local function normalize_char_key(name_or_id)
  if type(name_or_id) ~= "string" then
    return ""
  end
  return name_or_id:gsub("[%s_%-]+", ""):lower()
end

local function read_non_empty_string(tbl, key)
  if type(tbl) == "table" and type(tbl[key]) == "string" and tbl[key] ~= "" then
    return tbl[key]
  end
  return nil
end

--- 按配队编号（"team1" / "team2" / "team3"）从插件设置解析 3 槽角色、战斗模式、自定义轴与锁敌开关。
-- 当新配置键未设置时，team1 自动向后兼容旧版 slot1~slot3 / combatMode / customAxis 字段。
function M.resolve_team_preset(preset_id)
  local id = "team1"
  if preset_id == "team1" or preset_id == "team2" or preset_id == "team3" then
    id = preset_id
  end
  local defaults = TEAM_PRESET_DEFAULTS[id] or TEAM_PRESET_DEFAULTS.team1

  local settings = om.task.settings()
  if type(settings) ~= "table" then
    settings = {}
  end

  local slots = {}
  for slot = 1, 3 do
    local new_key = id .. "Slot" .. tostring(slot)
    local val = read_non_empty_string(settings, new_key)
    if val == nil and id == "team1" then
      if type(settings.combatTeam) == "table" then
        val = read_non_empty_string(settings.combatTeam, slot)
          or read_non_empty_string(settings.combatTeam, "slot" .. tostring(slot))
      elseif type(settings.team) == "table" then
        val = read_non_empty_string(settings.team, slot)
          or read_non_empty_string(settings.team, "slot" .. tostring(slot))
      end
      if val == nil then
        val = read_non_empty_string(settings, "slot" .. tostring(slot))
      end
    end
    slots[slot] = val or defaults.slots[slot] or DEFAULT_TEAM[slot]
  end

  local raw_mode = settings[id .. "Mode"]
  if raw_mode ~= "custom" and raw_mode ~= "smart" then
    if id == "team1" and (settings.combatMode == "custom" or settings.combatMode == "smart") then
      raw_mode = settings.combatMode
    else
      raw_mode = defaults.mode
    end
  end

  local axis = read_non_empty_string(settings, id .. "Axis")
  if axis == nil and id == "team1" then
    axis = read_non_empty_string(settings, "customAxis")
  end
  if axis == nil then
    axis = defaults.axis
  end

  local raw_lock = settings[id .. "AutoLock"]
  local auto_lock = defaults.auto_lock
  if type(raw_lock) == "boolean" then
    auto_lock = raw_lock
  end

  local name = read_non_empty_string(settings, id .. "Name") or defaults.name

  return {
    id = id,
    name = name,
    team = slots,
    mode = raw_mode == "custom" and "custom" or "smart",
    custom_axis = axis,
    auto_lock = auto_lock,
  }
end

--- 规范化 3 人编队槽位（优先 opts.team，其次配队预设）。
local function resolve_team(opt_team, preset)
  local base_slots = (type(preset) == "table" and type(preset.team) == "table") and preset.team or DEFAULT_TEAM
  local raw = type(opt_team) == "table" and opt_team or base_slots

  local team = {}
  for slot = 1, 3 do
    local candidate = nil
    if type(raw) == "table" then
      candidate = raw[slot] or raw["slot" .. tostring(slot)]
    end
    if type(candidate) == "string" and candidate ~= "" then
      team[slot] = candidate
    else
      team[slot] = base_slots[slot] or DEFAULT_TEAM[slot]
    end
  end
  return team
end

--- 构造角色策略执行上下文 ctx。
-- 全部长按走 om.input.hold_key / om.input.hold_mouse，由 Rust HeldInputGuard 保证取消或异常时必然抬键。
function M.build_context(cfg, stop_fn)
  local keys = resolve_keys(cfg)
  local stopped = false

  local function is_done()
    if stopped then
      return true
    end
    if om.task.is_cancelled() then
      stopped = true
      return true
    end
    if type(stop_fn) == "function" and stop_fn() then
      stopped = true
      return true
    end
    return false
  end

  local function sleep(ms)
    local remaining = math.max(0, math.floor(tonumber(ms) or 0))
    while remaining > 0 do
      if is_done() then
        return false
      end
      local slice = math.min(remaining, 100)
      om.task.sleep(slice)
      remaining = remaining - slice
    end
    return not is_done()
  end

  local function press(key_name, wait_ms)
    if is_done() then
      return false
    end
    local k = tostring(key_name or "")
    if k == "" then
      return not is_done()
    end
    local upper = k:upper()
    if upper == "LMB" or upper == "MOUSE_LEFT" then
      om.input.click(0.5, 0.5, { button = "left" })
    elseif upper == "RMB" or upper == "MOUSE_RIGHT" then
      om.input.click(0.5, 0.5, { button = "right" })
    elseif upper == "MMB" or upper == "MOUSE_MIDDLE" then
      om.input.click(0.5, 0.5, { button = "middle" })
    else
      om.input.key_press(k)
    end
    if wait_ms and wait_ms > 0 then
      return sleep(wait_ms)
    end
    return not is_done()
  end

  local function click_attack(times, interval_ms)
    local count = math.max(1, math.floor(tonumber(times) or 1))
    local gap = math.max(40, math.floor(tonumber(interval_ms) or 180))
    for i = 1, count do
      if is_done() then
        return false
      end
      press(keys.basic, 0)
      if i < count then
        if not sleep(gap) then
          return false
        end
      end
    end
    return not is_done()
  end

  local function hold_attack(ms)
    if is_done() then
      return false
    end
    local duration = math.max(80, math.floor(tonumber(ms) or 700))
    local upper = tostring(keys.basic or "LMB"):upper()
    if upper == "LMB" or upper == "MOUSE_LEFT" then
      om.input.hold_mouse(0.5, 0.5, duration, { button = "left" }, function()
        return not is_done()
      end)
    elseif upper == "RMB" or upper == "MOUSE_RIGHT" then
      om.input.hold_mouse(0.5, 0.5, duration, { button = "right" }, function()
        return not is_done()
      end)
    else
      om.input.hold_key(keys.basic, duration, function()
        return not is_done()
      end)
    end
    return not is_done()
  end

  local function hold_skill(ms)
    if is_done() then
      return false
    end
    local duration = math.max(80, math.floor(tonumber(ms) or 650))
    om.input.hold_key(keys.skill, duration, function()
      return not is_done()
    end)
    return not is_done()
  end

  local is_real_mode = (type(cfg) == "table" and (tonumber(cfg.step_timeout_ms) or 12000) >= 5000)
  local WHITE_RANGE = { r = { 225, 255 }, g = { 225, 255 }, b = { 225, 255 } }
  local CONCERTO_BRIGHT_RANGE = { r = { 170, 255 }, g = { 170, 255 }, b = { 170, 255 } }

  --- 1:1 参考 OK-WW BaseCombatTask.available：通过技能图标高亮白色像素占比判断 E/Q/R 是否就绪。
  local function available(skill_name)
    if not is_real_mode then
      return true
    end
    local box_key = "box_" .. tostring(skill_name)
    local ok_box, box = pcall(om.asset.box, box_key)
    if not ok_box or box == nil then
      return true
    end
    local frame <close> = om.window.capture()
    local ok_pct, ratio = pcall(om.vision.color_percent, frame, box, WHITE_RANGE)
    if not ok_pct or type(ratio) ~= "number" then
      return true
    end
    if skill_name == "liberation" then
      return ratio >= 0.04
    elseif skill_name == "echo" then
      return ratio >= 0.06
    else
      return ratio >= 0.04
    end
  end

  --- 1:1 参考 OK-WW is_con_full：检测血条左侧协奏能量环是否高亮满能。
  local function is_con_full()
    if not is_real_mode then
      return true
    end
    local ok_box, box = pcall(om.asset.box, "box_concerto")
    if not ok_box or box == nil then
      return false
    end
    local frame <close> = om.window.capture()
    local ok_pct, ratio = pcall(om.vision.color_percent, frame, box, CONCERTO_BRIGHT_RANGE)
    return ok_pct and type(ratio) == "number" and ratio >= 0.22
  end

  --- 1:1 参考 OK-WW send_key_and_wait_animation：放共鸣解放后等待演出动画结束（右侧队标恢复）。
  local function cast_liberation()
    if is_real_mode and not available("liberation") then
      return not is_done()
    end
    if not press(keys.liberation, 160) then
      return false
    end
    if not is_real_mode or type(ui.count_char_badges) ~= "function" then
      return not is_done()
    end
    local anim_started = false
    local wait_start = os.clock()
    while (os.clock() - wait_start) < 4.2 do
      if is_done() then
        return false
      end
      local frame <close> = om.window.capture()
      local badges = ui.count_char_badges(frame)
      if badges == 0 then
        anim_started = true
      elseif anim_started then
        -- 演出动画已结束且队标恢复。
        break
      elseif (os.clock() - wait_start) >= 0.55 then
        -- 未进入演出动画（例如被受击打断或刚差一点能量），立即继续输出。
        break
      end
      if not sleep(120) then
        return false
      end
    end
    return not is_done()
  end

  local function cast_skill()
    if is_real_mode and not available("resonance") then
      return not is_done()
    end
    return press(keys.skill, 120)
  end

  local function cast_echo()
    if is_real_mode and not available("echo") then
      return not is_done()
    end
    return press(keys.echo, 120)
  end

  local function dodge()
    return press(keys.dodge, 120)
  end

  local function jump()
    return press(keys.jump, 100)
  end

  return {
    keys = keys,
    press = press,
    click_attack = click_attack,
    hold_attack = hold_attack,
    hold_skill = hold_skill,
    cast_echo = cast_echo,
    cast_liberation = cast_liberation,
    cast_skill = cast_skill,
    dodge = dodge,
    jump = jump,
    sleep = sleep,
    is_done = is_done,
    available = available,
    is_con_full = is_con_full,
  }
end

--- 检测当前帧是否处于交战中。
-- 返回: in_combat(boolean), reason(string)
function M.in_combat(frame, lines)
  if lines == nil and frame ~= nil then
    lines = ui.ocr_lines(frame)
  end
  lines = type(lines) == "table" and lines or {}

  -- 1. 非战斗弹窗/菜单场景直接判定脱战。
  local scene = ui.classify_scene(lines)
  if NON_COMBAT_SCENES[scene] ~= nil then
    return false, NON_COMBAT_SCENES[scene]
  end

  -- 2. 副本结算或交互确认文字命中判定脱战。
  local settle_hit = ui.find_text(lines, SETTLE_KEYWORDS, false)
  if settle_hit ~= nil then
    return false, "settled:" .. tostring(settle_hit.text)
  end

  -- 3. 若 features.json 注册了 no_target 模板且当前帧命中，则判定无目标脱战。
  if frame ~= nil and check_no_target_registered() then
    local ok, matched = pcall(om.vision.find_template, frame, "no_target")
    if ok and type(matched) == "table" and #matched > 0 then
      return false, "no_target"
    end
  end

  return true, "in_combat"
end

--- 解析单段动作指令序列（支持 E / EH<ms> / R / Q / A[n] / H[ms] / D / J / W<ms>）。
local function parse_action_tokens(body)
  local actions = {}
  for raw_tok in body:gmatch("[^,%s]+") do
    local tok = raw_tok:upper()
    if tok == "E" then
      actions[#actions + 1] = { op = "skill" }
    elseif tok:match("^EH(%d+)$") then
      local ms = tonumber(tok:match("^EH(%d+)$"))
      actions[#actions + 1] = { op = "hold_skill", ms = base.clamp_int(ms, 650, 80, 5000) }
    elseif tok == "R" then
      actions[#actions + 1] = { op = "liberation" }
    elseif tok == "Q" then
      actions[#actions + 1] = { op = "echo" }
    elseif tok == "A" then
      actions[#actions + 1] = { op = "attack", times = 1 }
    elseif tok:match("^A(%d+)$") then
      local n = tonumber(tok:match("^A(%d+)$"))
      actions[#actions + 1] = { op = "attack", times = base.clamp_int(n, 1, 1, 12) }
    elseif tok == "H" then
      actions[#actions + 1] = { op = "heavy", ms = 700 }
    elseif tok:match("^H(%d+)$") then
      local ms = tonumber(tok:match("^H(%d+)$"))
      actions[#actions + 1] = { op = "heavy", ms = base.clamp_int(ms, 700, 80, 5000) }
    elseif tok == "D" then
      actions[#actions + 1] = { op = "dodge" }
    elseif tok == "J" then
      actions[#actions + 1] = { op = "jump" }
    elseif tok:match("^W(%d+)$") then
      local ms = tonumber(tok:match("^W(%d+)$"))
      actions[#actions + 1] = { op = "sleep", ms = base.clamp_int(ms, 200, 20, 5000) }
    else
      return nil, "无法识别的战斗轴指令：" .. raw_tok
    end
  end
  if #actions == 0 then
    return nil, "缺少动作指令"
  end
  return actions, nil
end

--- 解析轻量自定义战斗轴文本。
-- 示例: "1:E,Q,R,A4; 2:E,R,H600; 3:E,A3,Q"
-- 支持指令: E / EH<ms> / R / Q / A[n] / H[ms] / D / J / W<ms>
-- 成功返回 compiled_segments 数组，失败返回 nil, err_msg。
function M.parse_custom_axis(axis_text)
  if type(axis_text) ~= "string" then
    return nil, "战斗轴文本为空"
  end

  -- 统一中文标点与换行分隔。
  local normalized = axis_text
    :gsub("；", ";")
    :gsub("，", ",")
    :gsub("：", ":")
    :gsub("[\r\n]+", ";")

  local segments = {}
  for raw_seg in normalized:gmatch("[^;]+") do
    local seg = raw_seg:match("^%s*(.-)%s*$")
    if seg ~= "" then
      local slot_str, body = seg:match("^(%d+)%s*:%s*(.+)$")
      local slot = tonumber(slot_str)
      if slot == nil or slot < 1 or slot > 3 then
        return nil, "无效的槽位段（需为 1/2/3）：" .. seg
      end

      local actions, err = parse_action_tokens(body)
      if actions == nil then
        return nil, "槽位 " .. tostring(slot) .. " " .. tostring(err)
      end

      segments[#segments + 1] = {
        slot = slot,
        actions = actions,
      }
    end
  end

  if #segments == 0 then
    return nil, "未解析到任何有效战斗轴段落"
  end

  return segments, nil
end

--- 解析按角色定制的战斗脚本覆盖表。
-- 每行或分号分隔一条，格式如：encore=R,E,A4,H700 或 散华=E,R,H650,Q。
-- 返回按规范化角色 ID / 名称索引的动作序列映射表。
function M.parse_char_overrides(text)
  local overrides = {}
  if type(text) ~= "string" or text == "" then
    return overrides
  end

  local normalized = text
    :gsub("；", ";")
    :gsub("，", ",")
    :gsub("＝", "=")
    :gsub("：", ":")
    :gsub("[\r\n]+", ";")

  for raw_line in normalized:gmatch("[^;]+") do
    local line = raw_line:match("^%s*(.-)%s*$")
    if line ~= "" and not line:match("^#") and not line:match("^%-%-") then
      local char_key, body = line:match("^([^=:]+)%s*[=:]%s*(.+)$")
      if char_key ~= nil and body ~= nil then
        local norm_key = normalize_char_key(char_key)
        if norm_key ~= "" then
          local actions, err = parse_action_tokens(body)
          if actions ~= nil then
            overrides[norm_key] = actions
            local profile = chars.get(char_key)
            if profile ~= nil and type(profile.id) == "string" and profile.id ~= "" then
              overrides[normalize_char_key(profile.id)] = actions
            end
          elseif om and om.task and om.task.log then
            om.task.log("warn", string.format("忽略无效的角色自定义脚本「%s」：%s", line, tostring(err)))
          end
        end
      end
    end
  end

  return overrides
end

local function execute_axis_actions(ctx, actions)
  for i = 1, #actions do
    if ctx.is_done() then
      return false
    end
    local act = actions[i]
    if act.op == "skill" then
      ctx.cast_skill()
      ctx.sleep(160)
    elseif act.op == "hold_skill" then
      ctx.hold_skill(act.ms)
      ctx.sleep(160)
    elseif act.op == "liberation" then
      ctx.cast_liberation()
      ctx.sleep(850)
    elseif act.op == "echo" then
      ctx.cast_echo()
      ctx.sleep(180)
    elseif act.op == "attack" then
      ctx.click_attack(act.times, 180)
      ctx.sleep(80)
    elseif act.op == "heavy" then
      ctx.hold_attack(act.ms)
      ctx.sleep(160)
    elseif act.op == "dodge" then
      ctx.dodge()
    elseif act.op == "jump" then
      ctx.jump()
    elseif act.op == "sleep" then
      ctx.sleep(act.ms)
    end
  end
  return not ctx.is_done()
end

local function ocr_signature(lines)
  if type(lines) ~= "table" or #lines == 0 then
    return ""
  end
  local buf = {}
  for i = 1, math.min(#lines, 16) do
    local t = ui.compact(lines[i].text)
    if t ~= "" then
      buf[#buf + 1] = t
    end
  end
  return table.concat(buf, "|")
end

--- 通用战斗主循环。
-- opts: {
--   max_duration_ms?: integer (默认 120000),
--   team?: { slot1, slot2, slot3 },
--   mode?: "smart" | "custom" (默认 "smart"),
--   custom_axis?: string,
--   auto_lock?: boolean (默认 true),
--   check_interval_ms?: integer (默认 400),
--   idle_frames_limit?: integer (大世界连续无变化帧上限，默认 0 关闭；设正整数启用),
--   stop_when?: fun(frame, lines): boolean,
-- }
function M.run_fight(opts)
  opts = type(opts) == "table" and opts or {}
  local cfg = base.read_settings()
  local settings = om.task.settings()
  if type(settings) ~= "table" then
    settings = {}
  end

  local max_duration_ms = base.clamp_int(opts.max_duration_ms, 120000, 1000, 1800000)
  local default_check_ms = math.min(cfg.sample_interval_ms, 400)
  local check_interval_sec = base.clamp_int(opts.check_interval_ms, default_check_ms, 10, 3000) / 1000
  local idle_frames_limit = base.clamp_int(opts.idle_frames_limit, 0, 0, 100)
  local preset_id = opts.team_preset or opts.teamPreset or "team1"
  local preset = M.resolve_team_preset(preset_id)
  local team = resolve_team(opts.team, preset)
  local raw_mode = opts.mode
  if raw_mode ~= "custom" and raw_mode ~= "smart" then
    raw_mode = preset.mode
  end
  local mode = raw_mode == "custom" and "custom" or "smart"
  local custom_axis = (type(opts.custom_axis) == "string" and opts.custom_axis ~= "")
    and opts.custom_axis
    or preset.custom_axis
  local auto_lock = preset.auto_lock
  if opts.auto_lock ~= nil then
    auto_lock = opts.auto_lock ~= false
  end
  local stop_when = type(opts.stop_when) == "function" and opts.stop_when or nil
  local keep_fighting_when = type(opts.keep_fighting_when) == "function" and opts.keep_fighting_when or nil
  local char_overrides = M.parse_char_overrides(
    type(opts.char_overrides) == "string" and opts.char_overrides or settings.charScriptOverrides
  )

  local compiled_axis = nil
  if mode == "custom" then
    local parsed, err = M.parse_custom_axis(custom_axis)
    if parsed ~= nil then
      compiled_axis = parsed
      om.task.log("info", string.format("战斗引擎启用自定义轴模式（共 %d 段）", #compiled_axis))
    else
      om.task.log("warn", "自定义战斗轴解析失败（" .. tostring(err) .. "），自动回退智能轮换")
      mode = "smart"
    end
  end

  local start_clock = os.clock()
  local deadline = start_clock + (max_duration_ms / 1000)
  local last_check_at = -1
  local finished_reason = nil
  local last_sig = nil
  local static_streak = 0
  local no_target_since = nil
  local last_relock_at = start_clock
  local no_target_grace_sec = (cfg.step_timeout_ms < 5000) and 0.0 or 6.0

  -- 节流状态检查：检测超时、取消、stop_when、结算画面与脱战状态。
  -- initial_check=true 时仅检查结算/非战斗弹窗，不因尚未锁敌的 no_target 提前退出。
  local function poll_stop_state(force, initial_check)
    if finished_reason ~= nil then
      return true
    end
    if om.task.is_cancelled() then
      finished_reason = "cancelled"
      return true
    end
    local now = os.clock()
    if now >= deadline then
      finished_reason = "timeout"
      return true
    end
    if not force and last_check_at >= 0 and (now - last_check_at) < check_interval_sec then
      return false
    end
    last_check_at = now

    local frame <close> = om.window.capture()
    local lines = ui.ocr_lines(frame)

    if stop_when ~= nil then
      local hit, custom_reason = stop_when(frame, lines)
      if hit then
        finished_reason = type(custom_reason) == "string" and custom_reason ~= "" and custom_reason or "stop_when"
        return true
      end
    end

    local fighting, reason = M.in_combat(frame, lines)
    if not fighting then
      if reason == "no_target" then
        -- 战斗期间未锁敌时每 2.5 秒自动补按一次中键锁敌，避免开战初期刷怪延迟或换波丢锁导致空挥。
        if auto_lock and not initial_check and (now - last_relock_at) >= 2.5 then
          last_relock_at = now
          om.input.click(0.5, 0.5, { button = "middle" })
        end
        if initial_check or (keep_fighting_when ~= nil and keep_fighting_when(frame, lines)) then
          no_target_since = nil
          return false
        end
        if no_target_since == nil then
          no_target_since = now
        end
        if (now - no_target_since) >= no_target_grace_sec then
          finished_reason = "no_target"
          return true
        end
        return false
      end
      finished_reason = reason
      return true
    else
      no_target_since = nil
    end

    -- 可选的大世界连续多帧无变化脱战保护。
    if idle_frames_limit > 0 then
      local sig = ocr_signature(lines)
      if sig ~= "" and sig == last_sig then
        static_streak = static_streak + 1
        if static_streak >= idle_frames_limit then
          finished_reason = "idle_static"
          return true
        end
      else
        last_sig = sig
        static_streak = 0
      end
    end

    return false
  end

  local ctx = M.build_context(cfg, function()
    return poll_stop_state(false, false)
  end)

  -- 入场先检查一次，若已在结算画面直接结束（入场前不因 no_target 退出，先锁敌再判）。
  if poll_stop_state(true, true) then
    local elapsed_ms = math.floor((os.clock() - start_clock) * 1000)
    return {
      finished = finished_reason ~= "timeout" and finished_reason ~= "cancelled",
      reason = finished_reason,
      elapsed_ms = elapsed_ms,
    }
  end

  -- 入场锁敌：校验目标窗口并发送鼠标中键锁定敌人。
  if auto_lock then
    om.input.lock_target()
    om.input.click(0.5, 0.5, { button = "middle" })
    ctx.sleep(120)
  end

  local switch_keys = { ctx.keys.switch1, ctx.keys.switch2, ctx.keys.switch3 }
  local round = 0

  while not poll_stop_state(true) do
    om.task.check_cancelled()
    round = round + 1
    om.task.watch("combat_round", round, "战斗轮次")

    if mode == "custom" and compiled_axis ~= nil then
      for idx = 1, #compiled_axis do
        if poll_stop_state(true) then
          break
        end
        local seg = compiled_axis[idx]
        om.task.progress(string.format("自定义轴：槽位 %d（第 %d 轮）", seg.slot, round))
        ctx.press(switch_keys[seg.slot], 220)
        if not execute_axis_actions(ctx, seg.actions) then
          break
        end
      end
    else
      for slot = 1, 3 do
        if poll_stop_state(true) then
          break
        end
        local char_id = team[slot]
        local profile = chars.get(char_id)
        local label = profile and profile.name or char_id
        local override_actions = (profile and char_overrides[normalize_char_key(profile.id)])
          or char_overrides[normalize_char_key(char_id)]
        om.task.progress(string.format("轮换输出：%d 号位 %s（第 %d 轮）", slot, label, round))
        ctx.press(switch_keys[slot], 240)
        if override_actions ~= nil then
          om.task.log("debug", string.format("执行角色自定义脚本：%s（%d 步）", label, #override_actions))
          if not execute_axis_actions(ctx, override_actions) then
            break
          end
        elseif not chars.execute_turn(char_id, ctx) then
          break
        elseif cfg.step_timeout_ms >= 5000 and not ctx.is_con_full() then
          -- 1:1 参考 OK-WW：本轮打完协奏未满时补打一段快速普攻+技能攒满协奏再切人吃变奏/延奏。
          if ctx.available("liberation") then
            ctx.cast_liberation()
          end
          if ctx.available("resonance") then
            ctx.cast_skill()
          end
          ctx.click_attack(4, 150)
          if not ctx.is_con_full() then
            ctx.hold_attack(600)
          end
        end
      end
    end
  end

  local elapsed_ms = math.floor((os.clock() - start_clock) * 1000)
  if finished_reason == "cancelled" then
    om.task.check_cancelled()
  end

  if finished_reason == "timeout" then
    return {
      finished = false,
      reason = "timeout",
      elapsed_ms = elapsed_ms,
    }
  end

  return {
    finished = true,
    reason = finished_reason or "done",
    elapsed_ms = elapsed_ms,
  }
end

--- 独立战斗任务入口（用于测试或手动辅助战斗）。
function M.run_combat_task(step_id, params)
  params = type(params) == "table" and params or {}
  local max_duration_sec = base.clamp_int(params.maxDurationSec, 120, 5, 1800)
  local mode = (params.mode == "custom" or params.mode == "smart") and params.mode or nil
  local auto_lock = params.autoLock
  local team_preset = type(params.teamPreset) == "string" and params.teamPreset or nil
  local team = params.team
  if type(team) ~= "table" and (params.slot1 ~= nil or params.slot2 ~= nil or params.slot3 ~= nil) then
    team = { params.slot1, params.slot2, params.slot3 }
  end

  om.task.step_begin(step_id, "准备进入自动战斗")

  local ok, result = pcall(function()
    local ready = om.window.ensure_ready()
    om.task.watch("capture_backend", ready.capture_backend, "采集后端")
    om.task.watch("input_backend", ready.input_backend, "输入后端")
    base.require_input_ready(ready)

    local fight_res = M.run_fight({
      max_duration_ms = max_duration_sec * 1000,
      team_preset = team_preset,
      team = team,
      mode = mode,
      custom_axis = params.customAxis,
      auto_lock = auto_lock,
      idle_frames_limit = params.idleFramesLimit,
    })

    return fight_res
  end)

  if not ok then
    if om.error_kind(result) == "cancelled" then
      om.task.step_end(step_id, "cancelled", "自动战斗已取消")
      error(result)
    end
    local msg = tostring(result)
    om.task.step_end(step_id, "failed", msg)
    error(result)
  end

  local elapsed_sec = (tonumber(result.elapsed_ms) or 0) / 1000
  if result.finished then
    local msg = string.format("自动战斗结束（原因：%s，耗时 %.1fs）", tostring(result.reason), elapsed_sec)
    om.task.step_end(step_id, "success", msg)
    return {
      success = true,
      message = msg,
      reason = result.reason,
      elapsed_ms = result.elapsed_ms,
    }
  end

  local msg = string.format("自动战斗超时未检测到结束画面（耗时 %.1fs）", elapsed_sec)
  om.task.step_end(step_id, "failed", msg)
  return {
    success = false,
    retryable = false,
    message = msg,
    reason = result.reason,
    elapsed_ms = result.elapsed_ms,
  }
end

return M
