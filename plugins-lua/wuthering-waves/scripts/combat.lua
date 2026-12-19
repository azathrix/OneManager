-- 鸣潮通用战斗引擎（参考 OK-WW BaseCombatTask.py / BaseChar.py）：
-- 含 68 头像自动识别、HSV 协奏圆环角度测量、CD OCR 遮罩读数、冻结时长补偿、
-- SwitchPriority/Buff/治疗锁定的智能切人、技能与大招演出等待、自定义轴与角色覆盖。

local base = require("base")
local combat_check = require("combat_check")
local Labels = require("labels")
local pre = require("preprocess")
local scene = require("scene")
local ui = require("ui")
local char_db = require("char_db")
local char_logic = require("char_logic")

local M = {}

local function mono_sec()
  return om.task.monotonic_ms() / 1000.0
end

local P = char_db.SWITCH_PRIORITY
local DEFAULT_TEAM = { "generic", "sanhua", "verina" }
local COMBAT_STOP_SENTINEL = "__OM_COMBAT_STOP__"

local MULTI_RES_FEATURE_ALIASES = {
  has_target = { "has_target", "has_target_169", "has_target_cloud" },
  no_target = { "no_target", "no_target_169", "no_target_cloud" },
}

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

local CD_SLOTS = {
  { name = "resonance", box = "box_cd_resonance", x1 = 0.82, x2 = 0.86 },
  { name = "echo",      box = "box_cd_echo",      x1 = 0.86, x2 = 0.91 },
  { name = "liberation",box = "box_cd_liberation",x1 = 0.91, x2 = 0.97 },
}

local function read_key(raw, field, fallback)
  if type(raw) == "table" and type(raw[field]) == "string" and raw[field] ~= "" then
    return raw[field]
  end
  return fallback
end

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
    interact = read_key(keys_tbl, "interact", read_key(settings, "interactKey", "F")),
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

--- 按配队编号（"team1" / "team2" / "team3"）解析 3 槽角色、战斗模式、自定义轴与锁敌开关。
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

--- 读取插件设置中的角色专属开关（参考 OK-WW config.py char_config_option）。
local function read_char_config()
  local settings = om.task.settings()
  if type(settings) ~= "table" then
    settings = {}
  end
  return {
    ["Iuno C6"] = settings.charIunoC6 == true,
    ["Roccia C6"] = settings.charRocciaC6 == true,
    ["Chisa DPS"] = settings.charChisaDps == true,
    ["Suoming DPS"] = settings.charSuomingDps == true,
  }
end

--- 创建单角色运行时状态对象（参考 OK-WW BaseChar 属性）。
local function make_char_obj(index, id, meta, confidence)
  local char_cfg = read_char_config()
  local char_type = (meta and meta.char_type) or char_db.CHAR_TYPE.MAIN_DPS
  local promoted_to_dps = false
  if (id == "iuno" and char_cfg["Iuno C6"])
    or (id == "roccia" and char_cfg["Roccia C6"])
    or (id == "chisa" and char_cfg["Chisa DPS"])
    or (id == "suoming" and char_cfg["Suoming DPS"]) then
    if char_type ~= char_db.CHAR_TYPE.MAIN_DPS then
      promoted_to_dps = true
    end
    char_type = char_db.CHAR_TYPE.MAIN_DPS
  end
  local buff_time = promoted_to_dps and 14 or ((meta and meta.buff_time) or char_db.DEFAULT_BUFF_TIME[char_type] or 14)
  local obj = {
    index = index,
    id = id,
    canonical_template = (meta and meta.canonical_template) or ("char_" .. id),
    name = (meta and meta.name) or id,
    char_type = char_type,
    is_main_dps = char_type == char_db.CHAR_TYPE.MAIN_DPS,
    is_sub_dps = char_type == char_db.CHAR_TYPE.SUB_DPS,
    is_healer = char_type == char_db.CHAR_TYPE.HEALER,
    ring_index = (meta and meta.ring_index) or -1,
    buff_time = buff_time,
    confidence = confidence or 0,
    last_switch_time = -1,
    last_switch_in_time = -1,
    last_full_con_switch_time = -1,
    last_buff_time = -1,
    last_outro_time = -1,
    last_res = -1,
    last_echo = -1,
    last_liberation = -1,
    has_intro = false,
    has_sub_dps_intro = false,
    is_current_char = index == 1,
    current_con = 0,
    intro_motion_freeze_duration = 0.9,
    target_box_short_combat_check = (meta and meta.target_box_short_combat_check == true) or false,
    last_perform = 0,
    cycle_start_time = 0,
    cycle_time_out = 1.1,
    cycle_intro_time = 1.2,
  }
  char_logic.reset_char(obj)
  return obj
end

--- 创建战斗引擎运行时状态（无全局污染，支持独立单测）。
function M.new_state(cfg, opts)
  opts = type(opts) == "table" and opts or {}
  local is_real_mode = opts.stateful ~= false
  return {
    cfg = cfg or {},
    task_name = type(opts.task_name) == "string" and opts.task_name or "",
    is_real_mode = is_real_mode,
    is_open_world = opts.is_open_world == true,
    use_liberation = opts.use_liberation ~= false,
    skip_combat_check = false,
    chars = {},
    cds = {},
    cd_dim_text = false,
    cd_cache_time = -1,
    freeze_durations = {},
    support_chain_without_intro = 0,
    in_liberation = false,
    throw_on_stop = false,
    cached_frame = nil,
    cached_frame_at = -1,
    pinned_frames = {},
    combat_start = mono_sec(),
    now_fn = type(opts.now_fn) == "function" and opts.now_fn or mono_sec,
    check_state = combat_check.new_state(scene.new()),
    last_loaded_names = {},
    last_loaded_conf = {},
  }
end

local function close_frame_safe(f)
  pcall(function()
    if f ~= nil and f.close ~= nil then
      f:close()
    end
  end)
end

--- 释放单帧缓存，在输入动作或休眠推进画面后调用（若仍被上层作用域借用则延后至借用结束时关闭）。
function M.invalidate_frame(state)
  if type(state) ~= "table" or state.cached_frame == nil then
    return
  end
  local old = state.cached_frame
  state.cached_frame = nil
  state.cached_frame_at = -1
  if state.pinned_frames == nil or not state.pinned_frames[old] then
    close_frame_safe(old)
  end
end

--- 获取当前决策周期缓存帧（默认 45ms 内同一拍多次模板/颜色/协奏查询共享同一帧，避免重复 WGC 抓帧）。
function M.get_frame(state, max_age_sec)
  if type(state) ~= "table" then
    return om.window.capture()
  end
  local now = state.now_fn()
  local limit = tonumber(max_age_sec) or 0.045
  if state.cached_frame ~= nil and state.cached_frame_at >= 0 and (now - state.cached_frame_at) <= limit then
    return state.cached_frame
  end
  M.invalidate_frame(state)
  local f = om.window.capture()
  state.cached_frame = f
  state.cached_frame_at = now
  return f
end

--- 借用缓存帧并在 `<close>` 退出作用域时释放；防止回调/子调用触发 invalidate_frame 导致悬空访问。
function M.pin_frame(state, max_age_sec)
  local f = M.get_frame(state, max_age_sec)
  if type(state) == "table" and f ~= nil then
    state.pinned_frames = state.pinned_frames or {}
    state.pinned_frames[f] = (state.pinned_frames[f] or 0) + 1
  end
  local guard = setmetatable({}, {
    __close = function()
      if type(state) ~= "table" or f == nil then
        return
      end
      local pins = state.pinned_frames
      local cnt = pins and pins[f] or 0
      if cnt <= 1 then
        if pins then pins[f] = nil end
        if state.cached_frame ~= f then
          close_frame_safe(f)
        end
      else
        pins[f] = cnt - 1
      end
    end,
  })
  return f, guard
end

--- 记录冻结/大招演出时长（参考 OK-WW BaseCombatTask.add_freeze_duration）。
function M.add_freeze_duration(state, start_t, duration, freeze_time)
  if type(start_t) ~= "number" or start_t <= 0 then
    return
  end
  local now = state.now_fn()
  local dur = (type(duration) == "number" and duration >= 0) and duration or (now - start_t)
  local ft = type(freeze_time) == "number" and freeze_time or 0.1
  if dur > ft then
    local kept = {}
    for _, item in ipairs(state.freeze_durations) do
      if item[1] > now - 60 then
        kept[#kept + 1] = item
      end
    end
    kept[#kept + 1] = { start_t, dur, ft }
    state.freeze_durations = kept
  end
end

--- 计算扣除冻结/演出时长后的经过秒数（参考 OK-WW time_elapsed_accounting_for_freeze）。
function M.time_elapsed_accounting_for_freeze(state, start_t, intro_motion_freeze)
  if type(start_t) ~= "number" or start_t < 0 then
    return 10000
  end
  local to_minus = 0
  for _, item in ipairs(state.freeze_durations) do
    local fstart, dur, ft = item[1], item[2], item[3]
    if start_t < fstart then
      if intro_motion_freeze then
        if ft == -100 then
          ft = 0
        end
      elseif ft == -100 then
        dur = ft
      end
      to_minus = to_minus + (dur - ft)
    end
  end
  return state.now_fn() - start_t - to_minus
end

--- 自动识别队伍 1/2/3 号位角色头像（参考 OK-WW load_chars + CharFactory.get_char_by_pos）。
-- 优先使用 features.json 注册的 68 张角色头像模板匹配，未命中槽位回退到 fallback_team 配置。
function M.load_chars(state, frame, fallback_team)
  local loaded = {}
  local any_tpl_hit = false
  local team_fallback = type(fallback_team) == "table" and fallback_team or DEFAULT_TEAM

  local in_team, current_slot, detected_count = false, 1, 3
  if frame ~= nil then
    local ok_t, t_in, t_cur, t_cnt = pcall(ui.is_in_team, frame)
    if ok_t and t_in then
      in_team = true
      current_slot = t_cur or 1
      if type(t_cnt) == "number" and t_cnt >= 1 and t_cnt <= 3 then
        detected_count = t_cnt
      end
    end
  end

  local available_tpls = nil
  local function get_available_tpls()
    if available_tpls ~= nil then
      return available_tpls
    end
    available_tpls = {}
    for _, name in ipairs(char_db.ALL_TEMPLATES) do
      if pcall(om.asset.feature, name) then
        available_tpls[#available_tpls + 1] = name
      end
    end
    return available_tpls
  end

  -- 对齐 BaseCombatTask.load_chars：支持 2 人队（若第 3 槽未识别到有效头像且 in_team 仅 2 人，不再虚构 3 号位）。
  local slot_limit = (in_team and detected_count == 2) and 2 or 3
  for slot = 1, slot_limit do
    local meta = nil
    local char_id = team_fallback[slot] or DEFAULT_TEAM[slot]
    local confidence = 0

    if frame ~= nil then
      local box = ui.hud_box("box_char_" .. tostring(slot), frame)
      local tpls = get_available_tpls()
      -- 置信度 > 0.92 时直接复用已有缓存，避免反复全角色模板遍历
      if state.last_loaded_conf[slot] and state.last_loaded_conf[slot] > 0.92 and state.last_loaded_names[slot] then
        local cached_meta = char_db.get_by_id(state.last_loaded_names[slot])
        if cached_meta ~= nil then
          meta = cached_meta
          char_id = cached_meta.id
          confidence = state.last_loaded_conf[slot]
          any_tpl_hit = true
        end
      end
      if meta == nil and box ~= nil and #tpls > 0 then
        local ok_m, hits = pcall(om.vision.find_template, frame, tpls, {
          box = box,
          threshold = 0.62,
          max_results = 1,
        })
        if ok_m and type(hits) == "table" and #hits > 0 then
          local hit = hits[1]
          local found_meta = char_db.get_by_template(hit.name)
          if found_meta ~= nil then
            meta = found_meta
            char_id = found_meta.id
            confidence = tonumber(hit.score) or 0
            any_tpl_hit = true
            state.last_loaded_names[slot] = char_id
            state.last_loaded_conf[slot] = confidence
          end
        end
      end
    end

    if meta == nil then
      meta = char_db.get_by_id(char_id)
    end
    local obj = make_char_obj(slot, char_id, meta, confidence)
    obj.is_current_char = (slot == current_slot)
    loaded[slot] = obj
  end

  state.chars = loaded
  state.support_chain_without_intro = 0
  state.combat_start = state.now_fn()
  return loaded, any_tpl_hit, in_team, current_slot
end

--- 确保当前角色协奏属性环索引已识别（参考 OK-WW _ensure_ring_index）。
local function ensure_ring_index(state, frame, char_obj)
  if char_obj.ring_index ~= nil and char_obj.ring_index >= 1 and char_obj.ring_index <= #char_db.CON_HUES then
    return char_obj.ring_index
  end
  local box = ui.hud_box("box_concerto", frame)
  if box == nil or frame == nil then
    return -1
  end
  local best_idx = -1
  local best_pct = 0
  for i = 1, #char_db.CON_COLORS do
    local ok_p, pct = pcall(om.vision.color_percent, frame, box, char_db.CON_COLORS[i])
    if ok_p and type(pct) == "number" and pct > best_pct then
      best_pct = pct
      best_idx = i
    end
  end
  if best_idx > 0 then
    char_obj.ring_index = best_idx
  end
  return best_idx
end

--- 参考 OK-WW BaseCombatTask.measure_con_arc：通过纯 Rust HSV 圆环角度覆盖率读取协奏进度 [0.0..1.0]。
function M.measure_con_arc(state, frame, char_obj)
  if frame == nil or char_obj == nil then
    return 0
  end
  local box = ui.hud_box("box_concerto", frame)
  if box == nil then
    return 0
  end
  local idx = ensure_ring_index(state, frame, char_obj)
  if idx < 1 or idx > #char_db.CON_HUES then
    return 0
  end
  local opts = {
    hue = char_db.CON_HUES[idx],
    hue_tolerance = char_db.CON_RING_OPTS.hue_tolerance,
    min_saturation = char_db.CON_RING_OPTS.min_saturation,
    min_value = char_db.CON_RING_OPTS.min_value,
    inner_ratio = char_db.CON_RING_OPTS.inner_ratio,
    outer_ratio = char_db.CON_RING_OPTS.outer_ratio,
    bins = char_db.CON_RING_OPTS.bins,
    min_pixels_per_bin = char_db.CON_RING_OPTS.min_pixels_per_bin,
    bridge_single_gap = char_db.CON_RING_OPTS.bridge_single_gap,
  }
  local ok, cov = pcall(om.vision.ring_color_coverage, frame, box, opts)
  if ok and type(cov) == "number" then
    char_obj.current_con = cov
    om.task.log("debug", string.format("协奏环测量：%s(el=%d) con=%.2f", tostring(char_obj.name), idx, cov))
    return cov
  end
  return 0
end

-- 参考 OK-WW BaseCombatTask.convert_cd：解析失败兜底返回 1（而非 nil/0），防止冷却数字识别失败误判 CD=0。
local function parse_cd_value(text)
  if type(text) ~= "string" then
    return 1
  end
  local cleaned = text:gsub("%s+", ""):gsub(",", ".")
  local m = cleaned:match("(%d%d?%.%d)")
  if m ~= nil then
    local num = tonumber(m)
    if num ~= nil and num >= 0 and num < 100 then
      return num
    end
  end
  return 1
end

--- 超宽屏（21:9/32:9）CD 槽位 X 边界换算（参考 OK-WW _cd_ocr_relative_x）。
local function cd_boundary_x(frame, x16_9)
  if frame == nil then
    return x16_9
  end
  local w = tonumber(frame.width) or 0
  local h = tonumber(frame.height) or 0
  if w <= 0 or h <= 0 then
    return x16_9
  end
  local ref_w = math.min(w, h * 16.0 / 9.0)
  return 1.0 - (1.0 - x16_9) * (ref_w / w)
end

--- 参考 OK-WW BaseCombatTask.refresh_cd + _cd_ocr_text（白字优先，压暗半透明白回退）。
function M.refresh_cd(state, frame, char_index)
  if frame == nil then
    return {}
  end
  local now = state.now_fn()
  if state.cd_cache_time >= 0 and (now - state.cd_cache_time) < 0.35 and state.cds[char_index] ~= nil then
    return state.cds[char_index]
  end
  local box = ui.hud_box("box_cd_ocr", frame)
  if box == nil then
    return {}
  end

  local function ocr_with_preprocess(spec)
    local ok, lines = pcall(om.vision.ocr, frame, {
      box = box,
      preprocess = spec,
      digits_only = false,
    })
    if not ok or type(lines) ~= "table" then
      return {}
    end
    local filtered = {}
    for _, line in ipairs(lines) do
      if type(line) == "table" and type(line.text) == "string" then
        local c = line.text:gsub("%s+", ""):gsub(",", ".")
        if c:match("%d%d?%.%d") then
          filtered[#filtered + 1] = line
        end
      end
    end
    return filtered
  end

  local function parse_cd_lines(lines, cds, crossed, only_fill_missing)
    local split_res_echo = cd_boundary_x(frame, 0.86)
    local split_echo_lib = cd_boundary_x(frame, 0.91)
    for _, line in ipairs(lines) do
      if type(line) == "table" then
        local left = tonumber(line.x) or 0
        local right = left + (tonumber(line.w) or 0)
        if (left < split_res_echo and right > split_res_echo) or (left < split_echo_lib and right > split_echo_lib) then
          for _, slot in ipairs(CD_SLOTS) do
            local sx1 = cd_boundary_x(frame, slot.x1)
            local sx2 = cd_boundary_x(frame, slot.x2)
            if left < sx2 and right > sx1 and (not only_fill_missing or cds[slot.name] == 0) then
              crossed[slot.name] = true
            end
          end
        else
          local cd = parse_cd_value(line.text)
          if cd ~= nil then
            if left < split_res_echo then
              if not only_fill_missing or cds.resonance == 0 then cds.resonance = cd end
            elseif left > split_echo_lib then
              if not only_fill_missing or cds.liberation == 0 then cds.liberation = cd end
            else
              if not only_fill_missing or cds.echo == 0 then cds.echo = cd end
            end
          end
        end
      end
    end
  end

  local function fill_crossed(crossed, active_pre)
    for _, slot in ipairs(CD_SLOTS) do
      if crossed[slot.name] then
        local sb = ui.hud_box(slot.box, frame)
        if sb ~= nil then
          local ok_s, slines = pcall(om.vision.ocr, frame, { box = sb, preprocess = active_pre })
          if ok_s and type(slines) == "table" and #slines > 0 then
            cds[slot.name] = parse_cd_value(slines[1].text)
          end
        end
      end
    end
  end

  local primary_pre = state.cd_dim_text and pre.ISOLATE_DIM_TEXT_TO_BLACK or pre.ISOLATE_WHITE_TEXT_TO_BLACK
  local alt_pre = state.cd_dim_text and pre.ISOLATE_WHITE_TEXT_TO_BLACK or pre.ISOLATE_DIM_TEXT_TO_BLACK
  local primary_lines = ocr_with_preprocess(primary_pre)
  local cds = { time = now, resonance = 0, echo = 0, liberation = 0 }
  local crossed = {}
  local active_pre = primary_pre

  if #primary_lines == 0 then
    local alt_lines = ocr_with_preprocess(alt_pre)
    if #alt_lines > 0 then
      state.cd_dim_text = not state.cd_dim_text
      active_pre = alt_pre
      parse_cd_lines(alt_lines, cds, crossed, false)
      fill_crossed(crossed, active_pre)
    end
  else
    parse_cd_lines(primary_lines, cds, crossed, false)
    fill_crossed(crossed, active_pre)
    -- 某技能 CD 偏亮而另一技能偏暗时（如白底阈值 240 漏读半透明 E 冷却），用另一通道仅补齐仍为 0 的槽位，避免 E=0.0 抖动。
    if cds.resonance == 0 or cds.echo == 0 or cds.liberation == 0 then
      local alt_lines = ocr_with_preprocess(alt_pre)
      if #alt_lines > 0 then
        local alt_crossed = {}
        parse_cd_lines(alt_lines, cds, alt_crossed, true)
        fill_crossed(alt_crossed, alt_pre)
      end
    end
  end

  state.cds[char_index] = cds
  state.cd_cache_time = now
  if cds.resonance > 0 or cds.echo > 0 or cds.liberation > 0 then
    om.task.log("debug", string.format("CD OCR(槽位%d)：E=%.1f Q=%.1f R=%.1f",
      tonumber(char_index) or 1, cds.resonance, cds.echo, cds.liberation))
  end
  return cds
end

function M.get_cd(state, frame, box_name, char_index)
  local idx = char_index or 1
  if frame ~= nil then
    M.refresh_cd(state, frame, idx)
  end
  local cds = state.cds[idx]
  if type(cds) ~= "table" then
    return 0
  end
  local elapsed = M.time_elapsed_accounting_for_freeze(state, cds.time or -1, false)
  return (tonumber(cds[box_name]) or 0) - elapsed
end

function M.has_cd(state, frame, box_name, char_index)
  return M.get_cd(state, frame, box_name, char_index) > 0.2
end

local function has_buff(state, char_obj)
  return char_obj.buff_time > 0
    and char_obj.last_buff_time > 0
    and M.time_elapsed_accounting_for_freeze(state, char_obj.last_buff_time, false) < char_obj.buff_time
end

local function buff_remaining(state, char_obj)
  if not has_buff(state, char_obj) then
    return 0
  end
  return math.max(0, char_obj.buff_time - M.time_elapsed_accounting_for_freeze(state, char_obj.last_buff_time, false))
end

local function healer_full_con_switch_locked(state, char_obj)
  return char_obj.is_healer
    and char_obj.last_full_con_switch_time >= 0
    and M.time_elapsed_accounting_for_freeze(state, char_obj.last_full_con_switch_time, false)
      < char_db.HEALER_FULL_CON_SWITCH_LOCKOUT
end

local function oldest_switch_target(candidates)
  if #candidates == 0 then
    return nil
  end
  local best = candidates[1]
  for i = 2, #candidates do
    local c = candidates[i]
    if c.last_switch_in_time < best.last_switch_in_time
      or (c.last_switch_in_time == best.last_switch_in_time and c.index < best.index)
    then
      best = c
    end
  end
  return best
end

--- 参考 OK-WW BaseCombatTask._choose_switch_target。
function M.choose_switch_target(state, ctx, current_char, has_intro, target_low_con)
  local candidates = {}
  for _, c in ipairs(state.chars) do
    if c ~= nil and c ~= current_char then
      candidates[#candidates + 1] = c
    end
  end
  if #candidates == 0 then
    return current_char
  end

  local prioritized = {}
  local locked_healers = {}
  for _, c in ipairs(candidates) do
    local pri = char_logic.switch_priority(c, ctx, current_char, has_intro, target_low_con)
    if healer_full_con_switch_locked(state, c) then
      if pri > P.NO then
        locked_healers[#locked_healers + 1] = c
      end
      pri = P.NO
    end
    if pri > P.NO then
      prioritized[#prioritized + 1] = { priority = pri, char = c }
    end
  end

  if #prioritized == 0 then
    if #locked_healers > 0 and (not current_char.is_healer or has_intro) then
      table.sort(locked_healers, function(a, b)
        local ra = char_db.HEALER_FULL_CON_SWITCH_LOCKOUT - M.time_elapsed_accounting_for_freeze(state, a.last_full_con_switch_time, false)
        local rb = char_db.HEALER_FULL_CON_SWITCH_LOCKOUT - M.time_elapsed_accounting_for_freeze(state, b.last_full_con_switch_time, false)
        if ra ~= rb then return ra < rb end
        if a.last_switch_in_time ~= b.last_switch_in_time then
          return a.last_switch_in_time < b.last_switch_in_time
        end
        return a.index < b.index
      end)
      return locked_healers[1]
    end
    return current_char
  end

  local highest = prioritized[1].priority
  for i = 2, #prioritized do
    if prioritized[i].priority > highest then
      highest = prioritized[i].priority
    end
  end
  local top = {}
  for _, item in ipairs(prioritized) do
    if item.priority == highest then
      top[#top + 1] = item.char
    end
  end

  -- 参考 OK-WW _unbuffed_support_target：优先治疗再副 C
  local function pick_unbuffed_support(list)
    for _, role_flag in ipairs({ "is_healer", "is_sub_dps" }) do
      local bucket = {}
      for _, c in ipairs(list) do
        if c[role_flag] and c.buff_time > 0 and not has_buff(state, c) then
          bucket[#bucket + 1] = c
        end
      end
      if #bucket > 0 then
        return oldest_switch_target(bucket)
      end
    end
    return nil
  end

  if has_intro then
    if highest >= P.MUST then
      return oldest_switch_target(top) or current_char
    end
    local unbuffed_sup = pick_unbuffed_support(top)
    if unbuffed_sup ~= nil then
      return unbuffed_sup
    end
    for _, role_flag in ipairs({ "is_main_dps", "is_sub_dps", "is_healer" }) do
      local bucket = {}
      for _, c in ipairs(top) do
        if c[role_flag] then bucket[#bucket + 1] = c end
      end
      if #bucket > 0 then
        return oldest_switch_target(bucket)
      end
    end
    return top[1] or current_char
  end

  -- 非变奏切人：过滤 1 秒切人冷却
  local off_cd = {}
  for _, c in ipairs(top) do
    if c.last_switch_time < 0 or M.time_elapsed_accounting_for_freeze(state, c.last_switch_time, false) > 1.0 then
      off_cd[#off_cd + 1] = c
    end
  end
  if #off_cd > 0 then
    top = off_cd
  end

  if current_char.is_main_dps then
    local buffers = {}
    for _, c in ipairs(top) do
      if not c.is_main_dps and c.buff_time > 0 then buffers[#buffers + 1] = c end
    end
    if #buffers > 0 then
      table.sort(buffers, function(a, b)
        local ra, rb = buff_remaining(state, a), buff_remaining(state, b)
        if ra ~= rb then return ra < rb end
        if a.last_switch_in_time ~= b.last_switch_in_time then
          return a.last_switch_in_time < b.last_switch_in_time
        end
        return a.index < b.index
      end)
      return buffers[1]
    end
  end

  local chain_limited = (not current_char.is_main_dps)
    and state.support_chain_without_intro >= char_db.MAX_SUPPORT_CHAIN_WITHOUT_INTRO
  if chain_limited then
    local mains = {}
    for _, c in ipairs(top) do
      if c.is_main_dps then mains[#mains + 1] = c end
    end
    if #mains > 0 then
      return oldest_switch_target(mains)
    end
  end

  if not current_char.is_main_dps and current_char.buff_time > 0 then
    local unbuffed = pick_unbuffed_support(top)
    if unbuffed ~= nil then
      return unbuffed
    end
  end

  if current_char.is_sub_dps or current_char.is_healer then
    local mains = {}
    for _, c in ipairs(top) do
      if c.is_main_dps then mains[#mains + 1] = c end
    end
    if #mains > 0 then
      return oldest_switch_target(mains)
    end
  end

  -- 规则 3 兜底：未上 Buff 辅助 -> 主 C -> 最久未切
  local r3_sup = pick_unbuffed_support(top)
  if r3_sup ~= nil then
    return r3_sup
  end
  local r3_mains = {}
  for _, c in ipairs(top) do
    if c.is_main_dps then r3_mains[#r3_mains + 1] = c end
  end
  if #r3_mains > 0 then
    return oldest_switch_target(r3_mains)
  end
  return oldest_switch_target(top) or current_char
end

--- 检测顶部中央是否存在副本/深塔/海墟倒计时（MM:SS 或 HH:MM:SS），用于波次间隙战斗保活。
local function has_top_combat_timer(lines)
  for _, line in ipairs(lines or {}) do
    if type(line) == "table" then
      local cx = (tonumber(line.x) or 0) + (tonumber(line.w) or 0) * 0.5
      local cy = (tonumber(line.y) or 0) + (tonumber(line.h) or 0) * 0.5
      if cx >= 0.35 and cx <= 0.65 and cy >= 0.02 and cy <= 0.22 then
        local c = ui.compact(line.text)
        if c:match("^%d%d:%d%d$") or c:match("^%d%d:%d%d:%d%d$") then
          return true
        end
      end
    end
  end
  return false
end

--- 检测当前帧是否处于交战中（参考 OK-WW：优先非战斗场景/结算 -> 锁敌红标 -> 挑战进行中 -> 顶部倒计时 -> no_target）。
function M.in_combat(frame, lines)
  if lines == nil and frame ~= nil then
    lines = ui.ocr_lines(frame)
  end
  lines = type(lines) == "table" and lines or {}

  local scene = ui.classify_scene(lines)
  if NON_COMBAT_SCENES[scene] ~= nil then
    return false, NON_COMBAT_SCENES[scene]
  end

  local settle_hit = ui.find_text(lines, SETTLE_KEYWORDS, false)
  if settle_hit ~= nil then
    return false, "settled:" .. tostring(settle_hit.text)
  end

  if frame ~= nil then
    if ui.has_target_enemy_long(frame) then
      return true, "target_locked"
    end
    if ui.has_challenge_p(frame) then
      return true, "challenge_active"
    end
    if has_top_combat_timer(lines) then
      return true, "timer_active"
    end
    if ui.has_no_target(frame) then
      return false, "no_target"
    end
  end

  return false, "no_combat_signal"
end

--- 正向大世界/常驻进战判定（供 resident.lua 使用，避免无特征时把逛街误判为进战）。
function M.detect_world_combat(snap_or_frame, lines)
  local snap = (type(snap_or_frame) == "table" and snap_or_frame.scene ~= nil) and snap_or_frame or nil
  local ocr = lines or (snap and snap.lines) or {}
  if snap ~= nil then
    if NON_COMBAT_SCENES[snap.scene] ~= nil then
      return false
    end
    if not base.in_team_and_world(snap) then
      return false
    end
  end
  if ui.find_text(ocr, SETTLE_KEYWORDS, false) ~= nil then
    return false
  end
  if has_top_combat_timer(ocr) then
    return true
  end
  local frame <close> = om.window.capture()
  if frame ~= nil then
    if ui.has_target_enemy_long(frame) or ui.has_challenge_p(frame) then
      return true
    end
    if ui.has_no_target(frame) then
      return false
    end
  end
  return false
end

--- 构造角色策略执行上下文 ctx（兼容旧版无参方法 + 完整 OK-WW BaseChar 原语）。
function M.build_context(cfg, stop_fn, state)
  local keys = resolve_keys(cfg)
  local st = state or M.new_state(cfg, { stateful = false })
  local stopped = false
  local switch_keys = { keys.switch1, keys.switch2, keys.switch3 }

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

  local function abort_if_needed()
    if st.throw_on_stop then
      M.invalidate_frame(st)
      error(COMBAT_STOP_SENTINEL, 0)
    end
    return false
  end

  local function sleep(ms)
    local remaining = math.max(0, math.floor(tonumber(ms) or 0))
    if remaining == 0 and is_done() then
      return abort_if_needed()
    end
    while remaining > 0 do
      if is_done() then
        return abort_if_needed()
      end
      local slice = math.min(remaining, 100)
      M.invalidate_frame(st)
      om.task.sleep(slice)
      remaining = remaining - slice
    end
    M.invalidate_frame(st)
    if is_done() then
      return abort_if_needed()
    end
    return true
  end

  local function press(key_name, wait_ms)
    if is_done() then
      return abort_if_needed()
    end
    local k = tostring(key_name or "")
    if k == "" then
      return not is_done()
    end
    M.invalidate_frame(st)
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
    if is_done() then
      return abort_if_needed()
    end
    return true
  end

  local function click_attack(times, interval_ms)
    local count = math.max(1, math.floor(tonumber(times) or 1))
    local gap = math.max(40, math.floor(tonumber(interval_ms) or 180))
    for i = 1, count do
      if is_done() then
        return abort_if_needed()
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

  local function hold_attack(ms, cond_fn)
    if is_done() then
      return abort_if_needed()
    end
    M.invalidate_frame(st)
    local duration = math.max(80, math.floor(tonumber(ms) or 700))
    local upper = tostring(keys.basic or "LMB"):upper()
    local function keep_holding()
      M.invalidate_frame(st)
      if is_done() then
        return false
      end
      if type(cond_fn) == "function" then
        return cond_fn() ~= false
      end
      return true
    end
    if upper == "LMB" or upper == "MOUSE_LEFT" then
      om.input.hold_mouse(0.5, 0.5, duration, { button = "left" }, keep_holding)
    elseif upper == "RMB" or upper == "MOUSE_RIGHT" then
      om.input.hold_mouse(0.5, 0.5, duration, { button = "right" }, keep_holding)
    else
      om.input.hold_key(keys.basic, duration, keep_holding)
    end
    M.invalidate_frame(st)
    if is_done() then
      return abort_if_needed()
    end
    return true
  end

  local function hold_skill(ms)
    if is_done() then
      return abort_if_needed()
    end
    M.invalidate_frame(st)
    local duration = math.max(80, math.floor(tonumber(ms) or 650))
    om.input.hold_key(keys.skill, duration, function()
      M.invalidate_frame(st)
      return not is_done()
    end)
    M.invalidate_frame(st)
    if is_done() then
      return abort_if_needed()
    end
    return true
  end

  local function box_highlighted(name)
    if not st.is_real_mode then
      return true
    end
    local frame = M.get_frame(st)
    local box = ui.hud_box("box_" .. tostring(name), frame)
    if box == nil then
      return true
    end
    local ok_pct, ratio = pcall(om.vision.color_percent, frame, box, char_db.TEXT_WHITE_COLOR)
    if not ok_pct or type(ratio) ~= "number" then
      return true
    end
    return ratio > 0.0
  end

  local function get_current_con(char_obj)
    if not st.is_real_mode then
      return 1.0
    end
    local target = char_obj or st.chars[1]
    if target == nil then
      return 0
    end
    local frame = M.get_frame(st)
    return M.measure_con_arc(st, frame, target)
  end

  local function is_con_full(char_obj)
    if not st.is_real_mode then
      return true
    end
    return get_current_con(char_obj) >= 1.0
  end

  local function is_in_team()
    if not st.is_real_mode then
      return true, 1, 3
    end
    local frame = M.get_frame(st)
    return ui.is_in_team(frame)
  end

  local function wait_in_team(timeout_sec)
    if not st.is_real_mode then
      return true
    end
    local t0 = st.now_fn()
    local limit = tonumber(timeout_sec) or 2.0
    while (st.now_fn() - t0) < limit do
      if is_done() then
        return abort_if_needed()
      end
      local ok_t = is_in_team()
      if ok_t then
        return true
      end
      if not sleep(100) then
        return false
      end
    end
    return false
  end

  local function has_cd(char_obj, box_name)
    if not st.is_real_mode then
      return false
    end
    local frame = M.get_frame(st)
    return M.has_cd(st, frame, box_name, char_obj and char_obj.index or 1)
  end

  local function available(skill_name, char_obj, check_color)
    if not st.is_real_mode then
      return true
    end
    local use_color = (check_color ~= false)
    local frame = M.get_frame(st)
    if use_color then
      local box = ui.hud_box("box_" .. tostring(skill_name), frame)
      if box ~= nil then
        local ok_pct, ratio = pcall(om.vision.color_percent, frame, box, char_db.TEXT_WHITE_COLOR)
        if ok_pct and type(ratio) == "number" and ratio <= 0 then
          return false
        end
      end
    end
    return not M.has_cd(st, frame, skill_name, char_obj and char_obj.index or 1)
  end

  local function resonance_available(char_obj)
    return available("resonance", char_obj, false)
  end

  local function echo_available(char_obj)
    return available("echo", char_obj, false)
  end

  local function liberation_available(char_obj)
    return st.use_liberation and available("liberation", char_obj, true)
  end

  local function is_forte_full(_char_obj)
    if not st.is_real_mode then
      return false
    end
    local frame = M.get_frame(st)
    return ui.is_forte_full(frame)
  end

  local function mark_cd_stale()
    -- 仅在距上次 CD OCR 超过 0.25s 时清空缓存，避免连按重试时把 Windows OCR 打满造成战斗卡顿。
    local now = st.now_fn()
    if st.cd_cache_time < 0 or (now - st.cd_cache_time) >= 0.25 then
      st.cd_cache_time = -1
    end
  end

  local function send_resonance_key(char_obj, down_time_sec)
    if char_obj then char_obj.resonance_ready_cached = false end
    mark_cd_stale()
    local ms = down_time_sec and math.max(10, math.floor(down_time_sec * 1000)) or 40
    return press(keys.skill, ms)
  end

  local function send_echo_key(char_obj, down_time_sec)
    if char_obj then char_obj.echo_ready_cached = false end
    mark_cd_stale()
    local ms = down_time_sec and math.max(10, math.floor(down_time_sec * 1000)) or 40
    return press(keys.echo, ms)
  end

  local function send_liberation_key(char_obj, down_time_sec)
    if char_obj then char_obj.liberation_ready_cached = false end
    mark_cd_stale()
    local ms = down_time_sec and math.max(10, math.floor(down_time_sec * 1000)) or 40
    return press(keys.liberation, ms)
  end

  local function click_resonance(char_obj, opts)
    opts = type(opts) == "table" and opts or {}
    if not st.is_real_mode then
      local ok_p = press(keys.skill, 120)
      if ok_p and char_obj then char_obj.last_res = st.now_fn() end
      if opts.post_sleep and opts.post_sleep > 0 then
        sleep(math.floor(opts.post_sleep * 1000))
      end
      return ok_p, 0, false
    end
    local has_anim = opts.has_animation == true
    local anim_min = tonumber(opts.animation_min_duration) or 0
    local click_f = opts.click_f ~= false
    local check_cd = opts.check_cd == true
    local post_sleep = tonumber(opts.post_sleep) or 0
    local req_timeout = tonumber(opts.time_out) or 0
    local the_timeout = req_timeout > 0 and req_timeout or 15.0
    local still_ready_timeout = 2.0

    if req_timeout == 0 and not has_anim then
      if check_cd and has_cd(char_obj, "resonance") then
        return false, 0, false
      end
      if not resonance_available(char_obj) then
        return false, 0, false
      end
    end

    local clicked = false
    local first_click = 0
    local anim_start = 0
    local last_f = 0
    local last_click = 0
    local start_t = st.now_fn()
    local send_click = opts.send_click ~= false
    local last_op = "click"

    while true do
      if is_done() then
        st.in_liberation = false
        return false, 0, anim_start > 0
      end
      local now = st.now_fn()
      if (now - start_t) > the_timeout then
        st.in_liberation = false
        break
      end
      if st.in_liberation and (now - start_t) > 6.0 then
        st.in_liberation = false
        break
      end
      if has_anim then
        if not is_in_team() then
          local af = M.get_frame(st)
          if af ~= nil and ui.has_revive_popup(af) then
            st.in_liberation = false
            return false, 0, false
          end
          st.in_liberation = true
          if anim_start == 0 then
            anim_start = now
          end
          the_timeout = math.min(15.0, math.max(the_timeout, anim_min + 2.0))
          if first_click > 0 and (now - first_click) > 6.0 then
            st.in_liberation = false
          end
          if click_f and (now - anim_start) >= anim_min and (now - last_f) >= 0.1 then
            press(keys.interact, 0)
            last_f = now
          end
          sleep(90)
          goto continue_res
        elseif st.in_liberation then
          st.in_liberation = false
          break
        end
      end
      local ready = check_cd and (not has_cd(char_obj, "resonance")) or resonance_available(char_obj)
      if not ready and ((not has_anim) or (now - start_t) > anim_min) then
        break
      end
      if req_timeout == 0 and (not has_anim) and first_click > 0 and (now - first_click) > still_ready_timeout then
        break
      end
      if (now - last_click) > 0.1 then
        if send_click and last_op == "resonance" then
          press(keys.basic, 60)
          last_op = "click"
        elseif ready then
          send_resonance_key(char_obj)
          if not clicked then
            clicked = true
            first_click = st.now_fn()
            if char_obj then char_obj.last_res = first_click end
          end
          last_op = "resonance"
          if has_anim then
            sleep(200)
          end
        end
        last_click = st.now_fn()
      end
      sleep(90)
      ::continue_res::
    end
    st.in_liberation = false
    if clicked and post_sleep > 0 then
      sleep(math.floor(post_sleep * 1000))
    end
    local dur = (first_click > 0) and (st.now_fn() - first_click) or 0
    if anim_start > 0 then
      M.add_freeze_duration(st, first_click, st.now_fn() - anim_start, 0.1)
    end
    return clicked, dur, anim_start > 0
  end

  local function click_echo(char_obj, opts)
    opts = type(opts) == "table" and opts or {}
    local duration = tonumber(opts.duration) or 0
    local time_out = tonumber(opts.time_out)
    if time_out == nil then time_out = 1.0 end
    if not st.is_real_mode then
      local ok_p = press(keys.echo, 120)
      if ok_p and char_obj then char_obj.last_echo = st.now_fn() end
      return ok_p
    end
    if time_out == 0 and duration == 0 then
      if echo_available(char_obj) then
        send_echo_key(char_obj)
        if char_obj then char_obj.last_echo = st.now_fn() end
        return true
      end
      return false
    end
    if st.is_open_world and char_obj and char_obj.ring_index == char_db.ELEMENTS.FIRE then
      return false
    end
    if has_cd(char_obj, "echo") then
      return false
    end
    local clicked = false
    local start_t = st.now_fn()
    local last_click = 0
    local limit = time_out + duration
    while (st.now_fn() - start_t) <= limit do
      if is_done() then return false end
      local ready = echo_available(char_obj)
      if not ready and (duration == 0 or not clicked) then
        break
      end
      local now = st.now_fn()
      if duration > 0 and (now - start_t) > duration then
        break
      end
      if (now - last_click) > 0.1 then
        if not clicked then
          clicked = true
          if char_obj then char_obj.last_echo = now end
        end
        send_echo_key(char_obj)
        last_click = now
      end
      sleep(90)
    end
    return clicked
  end

  local function click_liberation(char_obj, opts)
    opts = type(opts) == "table" and opts or {}
    if not st.use_liberation then
      return false
    end
    if not st.is_real_mode then
      local ok_p = press(keys.liberation, 160)
      if ok_p and char_obj then char_obj.last_liberation = st.now_fn() end
      return ok_p
    end
    local con_lt = tonumber(opts.con_less_than) or -1
    if con_lt > 0 and get_current_con(char_obj) > con_lt then
      return false
    end
    local send_click = opts.send_click == true
    local anim_min = tonumber(opts.animation_min_duration) or 0
    local wait_ready = tonumber(opts.wait_if_cd_ready)
    if wait_ready == nil then wait_ready = 0.1 end
    local clicked = false
    local anim_started = false
    local wait_start = st.now_fn()
    local click_f = opts.click_f ~= false
    local last_f = 0

    if liberation_available(char_obj) then
      send_liberation_key(char_obj)
      clicked = true
    elseif wait_ready > 0 and not has_cd(char_obj, "liberation") then
      local ws = st.now_fn()
      while (st.now_fn() - ws) < wait_ready do
        if is_done() then return false end
        send_liberation_key(char_obj)
        clicked = true
        if not is_in_team() then
          anim_started = true
          st.in_liberation = true
          break
        end
        sleep(60)
      end
    end
    if not clicked then
      return false
    end
    -- 参考 OK-WW BaseChar.click_liberation：未进入演出时继续重发 R 直到 timeout，绝不谎报 true。
    local retry_deadline = 0.8
    while (st.now_fn() - wait_start) < 6.5 do
      if is_done() then
        st.in_liberation = false
        return false
      end
      local now = st.now_fn()
      local in_team = is_in_team()
      if not in_team then
        local lf = M.get_frame(st)
        if lf ~= nil and ui.has_revive_popup(lf) then
          st.in_liberation = false
          return false
        end
        if not anim_started then
          anim_started = true
          st.in_liberation = true
        end
        if send_click then
          press(keys.basic, 0)
        end
        if click_f and (now - wait_start) >= anim_min and (now - last_f) >= 0.12 then
          press(keys.interact, 0)
          last_f = now
        end
      elseif anim_started then
        break
      elseif (now - wait_start) < retry_deadline then
        send_liberation_key(char_obj)
      else
        break
      end
      sleep(90)
    end
    st.in_liberation = false
    if anim_started then
      local freeze_dur = st.now_fn() - wait_start
      M.add_freeze_duration(st, wait_start, freeze_dur, 0.1)
      if char_obj then
        char_obj.last_liberation = st.now_fn()
      end
      om.task.log("info", string.format("释放共鸣解放：%s（演出冻结 %.2fs）",
        char_obj and tostring(char_obj.name) or "当前角色", freeze_dur))
      return true
    end
    return false
  end

  local function heavy_attack(_char_obj, duration_sec, opts)
    opts = type(opts) == "table" and opts or {}
    local ms = math.max(80, math.floor((tonumber(duration_sec) or 0.6) * 1000))
    local check_con = opts.until_con_full == true and st.is_real_mode
    local upper = tostring(keys.basic or "LMB"):upper()
    M.invalidate_frame(st)
    if upper == "LMB" or upper == "MOUSE_LEFT" then
      om.input.hold_mouse(0.5, 0.5, ms, { button = "left" }, function()
        M.invalidate_frame(st)
        if is_done() then return false end
        if check_con and is_con_full(_char_obj) then return false end
        if type(opts.check_fn) == "function" and opts.check_fn() == false then return false end
        return true
      end)
    else
      om.input.hold_key(keys.basic, ms, function()
        M.invalidate_frame(st)
        if is_done() then return false end
        if check_con and is_con_full(_char_obj) then return false end
        if type(opts.check_fn) == "function" and opts.check_fn() == false then return false end
        return true
      end)
    end
    M.invalidate_frame(st)
    return not is_done()
  end

  local function heavy_click_forte(char_obj, check_fn, time_out_sec)
    local has_custom = type(check_fn) == "function"
    local initial = has_custom and check_fn() or is_forte_full(char_obj)
    if not initial then
      return false
    end
    local ms = math.max(100, math.floor((tonumber(time_out_sec) or 2.0) * 1000))
    local cleared = false
    M.invalidate_frame(st)
    om.input.hold_mouse(0.5, 0.5, ms, { button = "left" }, function()
      M.invalidate_frame(st)
      if is_done() then return false end
      local still = has_custom and (check_fn() ~= false) or is_forte_full(char_obj)
      if not still then
        cleared = true
        return false
      end
      return true
    end)
    M.invalidate_frame(st)
    sleep(50)
    if cleared then
      return true
    end
    return not (has_custom and (check_fn() ~= false) or (not has_custom and is_forte_full(char_obj)))
  end

  local function continues_normal_attack(char_obj, duration_sec, opts)
    opts = type(opts) == "table" and opts or {}
    local start_t = st.now_fn()
    local limit = tonumber(duration_sec) or 0.6
    local gap_ms = math.max(40, math.floor((tonumber(opts.interval) or 0.095) * 1000))
    while (st.now_fn() - start_t) < limit do
      if is_done() then
        return false
      end
      if opts.click_resonance_if_ready_and_return and resonance_available(char_obj) then
        return click_resonance(char_obj, { send_click = true })
      end
      if opts.until_con_full and is_con_full(char_obj) then
        return true
      end
      press(keys.basic, gap_ms)
    end
    return not is_done()
  end

  local function wait_intro(char_obj, timeout_sec, click)
    if not char_obj or not char_obj.has_intro or not st.is_real_mode then
      return true
    end
    local t0 = st.now_fn()
    local limit = tonumber(timeout_sec) or 1.2
    while (st.now_fn() - t0) < limit do
      if is_done() then return false end
      if resonance_available(char_obj) or liberation_available(char_obj) then
        return true
      end
      if click then press(keys.basic, 90) else sleep(90) end
    end
    return true
  end

  local function need_fast_perform(char_obj)
    for _, other in ipairs(st.chars) do
      if other ~= nil and other ~= char_obj then
        local pri = char_logic.switch_priority(other, st.ctx_ref, char_obj, false, false)
        if pri >= P.MUST then
          return true
        end
      end
    end
    return false
  end

  local function switch_other_char(char_obj, list)
    local arr = list or st.chars
    if #arr == 0 then return false end
    local target_idx = nil
    for _, c in ipairs(arr) do
      if c and c.is_healer and c ~= char_obj then
        target_idx = c.index
        break
      end
    end
    if target_idx == nil then
      target_idx = (char_obj.index % #arr) + 1
    end
    local key = switch_keys[target_idx] or tostring(target_idx)
    if not st.is_real_mode then
      return press(key, 150)
    end
    local start_t = st.now_fn()
    while (st.now_fn() - start_t) < 2.5 do
      if is_done() then return false end
      press(key, 120)
      local in_team, cur_slot = is_in_team()
      if in_team and cur_slot == target_idx then
        local now = st.now_fn()
        for _, c in ipairs(arr) do
          if c then c.is_current_char = (c.index == target_idx) end
        end
        if char_obj then char_obj.last_switch_time = now end
        return true
      end
      sleep(60)
    end
    return false
  end

  local function switch_next_char(current_char, opts)
    opts = type(opts) == "table" and opts or {}
    local has_intro = opts.free_intro == true
    local target_low_con = opts.target_low_con == true
    local con = 0
    if not has_intro and st.is_real_mode then
      con = get_current_con(current_char)
      if con > 0.8 and con < 1.0 then
        sleep(60)
        con = get_current_con(current_char)
      end
      if con >= 1.0 then
        has_intro = true
      end
    end

    local switch_to = M.choose_switch_target(st, st.ctx_ref, current_char, has_intro, target_low_con)
    if switch_to == nil or switch_to == current_char then
      continues_normal_attack(current_char, 0.25)
      return false
    end

    switch_to.has_intro = has_intro
    switch_to.has_sub_dps_intro = has_intro and current_char.is_sub_dps
    local start_t = st.now_fn()
    local target_key = switch_keys[switch_to.index] or tostring(switch_to.index)
    local switched = false

    -- 切人前检查 F 击破（优先调用角色定制 f_break，其次遵循 check_f_on_switch 配置调用 CombatCheck.f_break）
    if st.is_real_mode and char_logic.should_check_f_on_switch(current_char) then
      local custom_fb = char_logic.f_break(current_char, st.ctx_ref, true, false)
      if custom_fb == nil then
        combat_check.f_break(st.check_state, keys.interact, M.get_frame(st))
      end
    end

    local switch_timeout = has_intro and 10.0 or 5.0
    while (st.now_fn() - start_t) < switch_timeout do
      if is_done() then
        break
      end
      if not st.is_real_mode then
        press(target_key, 120)
        switched = true
        break
      end
      if not has_intro and is_con_full(current_char) then
        has_intro = true
        con = 1.0
        switch_timeout = 10.0
        local upgraded = M.choose_switch_target(st, st.ctx_ref, current_char, true, target_low_con)
        if upgraded ~= nil and upgraded ~= current_char then
          switch_to = upgraded
          switch_to.has_intro = true
          switch_to.has_sub_dps_intro = current_char.is_sub_dps
          target_key = switch_keys[switch_to.index] or tostring(switch_to.index)
        end
      end
      local in_team, cur_slot = is_in_team()
      if in_team and cur_slot == switch_to.index then
        switched = true
        break
      end
      if not in_team then
        local sf = M.get_frame(st)
        if sf ~= nil and ui.has_revive_popup(sf) then
          break
        end
        sleep(90)
      else
        if (st.now_fn() - start_t) > switch_timeout then
          break
        end
        press(target_key, 100)
        press(keys.basic, 60)
      end
    end

    if switched then
      local now = st.now_fn()
      st.in_liberation = false
      st.cd_cache_time = -1
      current_char.is_current_char = false
      current_char.last_switch_time = now
      current_char.has_intro = false
      current_char.has_sub_dps_intro = false
      if has_intro then
        current_char.current_con = 0
        if current_char.buff_time > 0 then
          current_char.last_buff_time = now
        end
        current_char.last_outro_time = now
        if current_char.is_healer then
          current_char.last_full_con_switch_time = now
        end
        M.add_freeze_duration(st, now, switch_to.intro_motion_freeze_duration, -100)
      end
      char_logic.switch_out(current_char, st.ctx_ref)
      switch_to.is_current_char = true
      switch_to.last_switch_in_time = now
      switch_to.last_perform = now
      if has_intro or current_char.is_main_dps or switch_to.is_main_dps then
        st.support_chain_without_intro = 0
      else
        st.support_chain_without_intro = st.support_chain_without_intro + 1
      end
      char_logic.wait_switch(switch_to, st.ctx_ref)
      if switch_to.has_tool_box then
        local s = base.read_settings()
        press(s.tool_key, 40)
        switch_to.has_tool_box = false
      end
      om.task.log("info", string.format("切人：%s(%d) -> %s(%d) intro=%s con=%.2f",
        current_char.name, current_char.index, switch_to.name, switch_to.index, tostring(has_intro), con))
    end
    return switched
  end

  local function resolve_box(box_or_name, frame)
    if type(box_or_name) == "table" then
      return ui.adapt_box(box_or_name, frame)
    end
    if type(box_or_name) == "string" and box_or_name ~= "" then
      local b = ui.hud_box(box_or_name, frame)
      if b ~= nil then return b end
      local b2 = ui.hud_box("box_" .. box_or_name, frame)
      if b2 ~= nil then return b2 end
      local fb = ui.feature_box(box_or_name, frame)
      if fb ~= nil then return fb end
    end
    return nil
  end

  local function click(interval_sec, opts)
    opts = type(opts) == "table" and opts or {}
    local btn = (opts.key == "right" or opts.button == "right") and "right"
      or ((opts.key == "middle" or opts.button == "middle") and "middle" or "left")
    if is_done() then return abort_if_needed() end
    M.invalidate_frame(st)
    om.input.click(0.5, 0.5, { button = btn })
    if interval_sec and interval_sec > 0 then
      return sleep(math.floor(interval_sec * 1000))
    end
    if is_done() then return abort_if_needed() end
    return true
  end

  local function hold_key_sec(key_name, duration_sec, cond_fn)
    if is_done() then return abort_if_needed() end
    local ms = math.max(50, math.floor((tonumber(duration_sec) or 0.5) * 1000))
    local k = tostring(key_name or "")
    if k == "" then return not is_done() end
    M.invalidate_frame(st)
    om.input.hold_key(k, ms, function()
      M.invalidate_frame(st)
      if is_done() then return false end
      if type(cond_fn) == "function" then
        return cond_fn() ~= false
      end
      return true
    end)
    M.invalidate_frame(st)
    if is_done() then return abort_if_needed() end
    return true
  end

  local function continues_right_click(_char_obj, duration_sec, opts)
    opts = type(opts) == "table" and opts or {}
    local dur = tonumber(duration_sec) or 0.5
    local interval_sec = tonumber(opts.interval) or 0.1
    local dir_key = opts.direction_key
    if type(dir_key) == "string" and dir_key ~= "" then
      local last_click = -1
      return hold_key_sec(dir_key, dur, function()
        local now = st.now_fn()
        if last_click < 0 or (now - last_click) >= interval_sec then
          om.input.click(0.5, 0.5, { button = "right" })
          last_click = now
        end
        return true
      end)
    end
    local t0 = st.now_fn()
    while (st.now_fn() - t0) < dur do
      if is_done() then return abort_if_needed() end
      M.invalidate_frame(st)
      om.input.click(0.5, 0.5, { button = "right" })
      if not sleep(math.max(40, math.floor(interval_sec * 1000))) then
        return false
      end
    end
    return not is_done()
  end

  local function continues_click(_char_obj, key_name, duration_sec, interval_sec)
    local dur = tonumber(duration_sec) or 0.5
    local gap_ms = math.max(40, math.floor((tonumber(interval_sec) or 0.1) * 1000))
    local t0 = st.now_fn()
    while (st.now_fn() - t0) < dur do
      if is_done() then return abort_if_needed() end
      press(key_name, gap_ms)
    end
    return not is_done()
  end

  local function wait_until(cond_fn, timeout_sec, opts)
    opts = type(opts) == "table" and opts or {}
    if type(cond_fn) ~= "function" then return false end
    local limit = tonumber(timeout_sec) or 1.0
    local interval_ms = math.max(40, math.floor((tonumber(opts.interval) or 0.09) * 1000))
    local settle_sec = tonumber(opts.settle_time) or 0
    local settled_since = nil
    if limit <= 0 then
      if is_done() then return abort_if_needed() end
      return cond_fn() and true or false
    end
    local t0 = st.now_fn()
    while (st.now_fn() - t0) < limit do
      if is_done() then return abort_if_needed() end
      if type(opts.pre_action) == "function" then opts.pre_action() end
      if cond_fn() then
        if settle_sec <= 0 then
          return true
        end
        local now = st.now_fn()
        if settled_since == nil then
          settled_since = now
        elseif (now - settled_since) >= settle_sec then
          return true
        end
      else
        settled_since = nil
      end
      if type(opts.post_action) == "function" then opts.post_action() end
      if not sleep(interval_ms) then return false end
    end
    if cond_fn() then
      if settle_sec <= 0 then return true end
      return settled_since ~= nil and (st.now_fn() - settled_since) >= settle_sec
    end
    return false
  end

  local function continues_click_until(_char_obj, cond_fn, timeout_sec, interval_sec)
    local gap = tonumber(interval_sec) or 0.1
    return wait_until(cond_fn, timeout_sec, {
      post_action = function() click(gap) end,
      interval = 0.05,
    })
  end

  local function color_percent(box_or_name, color_range)
    if not st.is_real_mode then return 0 end
    local frame = M.get_frame(st)
    local box = resolve_box(box_or_name, frame)
    if box == nil then return 0 end
    local ok, ratio = pcall(om.vision.color_percent, frame, box, color_range or char_db.TEXT_WHITE_COLOR)
    if ok and type(ratio) == "number" then return ratio end
    return 0
  end

  local function current_white(box_name)
    if not st.is_real_mode then return 1.0 end
    return color_percent(box_name, char_db.TEXT_WHITE_COLOR)
  end

  local function ring_coverage(box_or_name, opts)
    if not st.is_real_mode then return 0 end
    local frame = M.get_frame(st)
    local box = resolve_box(box_or_name, frame)
    if box == nil then return 0 end
    local ok, cov = pcall(om.vision.ring_color_coverage, frame, box, opts or {})
    if ok and type(cov) == "number" then return cov end
    return 0
  end

  local function pixel_rgb(x, y, rw, rh)
    if not st.is_real_mode then return 0, 0, 0 end
    local frame = M.get_frame(st)
    local ax, ay = ui.adapt_point(x, y, frame)
    local ok, r, g, b
    if rw and rh then
      local abox = ui.adapt_box({ x = x, y = y, w = rw, h = rh }, frame)
      ok, r, g, b = pcall(om.vision.pixel_rgb, frame, abox.x, abox.y, abox.w, abox.h)
    else
      ok, r, g, b = pcall(om.vision.pixel_rgb, frame, ax, ay)
    end
    if ok then return r, g, b end
    return 0, 0, 0
  end

  local function find_features(name_or_list, opts)
    if not st.is_real_mode then return {} end
    local frame = M.get_frame(st)
    local raw_names = type(name_or_list) == "table" and name_or_list or { tostring(name_or_list) }
    local avail = {}
    local seen = {}
    for _, n in ipairs(raw_names) do
      local expanded = MULTI_RES_FEATURE_ALIASES[n]
      if expanded ~= nil then
        for _, en in ipairs(expanded) do
          if not seen[en] and pcall(om.asset.feature, en) then
            seen[en] = true
            avail[#avail + 1] = en
          end
        end
      elseif not seen[n] and pcall(om.asset.feature, n) then
        seen[n] = true
        avail[#avail + 1] = n
      end
    end
    if #avail == 0 then return {} end
    local results = {}
    local opts_t = type(opts) == "table" and opts or {}
    local max_res = tonumber(opts_t.max_results) or 12
    for _, name in ipairs(avail) do
      local q = { max_results = max_res }
      if opts_t.box ~= nil then
        local rb = resolve_box(opts_t.box, frame)
        if rb == nil then return {} end
        q.box = rb
      else
        local fb = ui.feature_box(name, frame)
        if fb ~= nil then q.box = fb end
      end
      if opts_t.threshold ~= nil then q.threshold = opts_t.threshold end
      if opts_t.h_variance ~= nil then q.h_variance = opts_t.h_variance end
      if opts_t.v_variance ~= nil then q.v_variance = opts_t.v_variance end
      if opts_t.use_gray_scale ~= nil then q.use_gray_scale = opts_t.use_gray_scale end
      if opts_t.preprocess ~= nil then q.preprocess = opts_t.preprocess end
      if opts_t.template_crop ~= nil then q.template_crop = opts_t.template_crop end
      if opts_t.target_height ~= nil then q.target_height = opts_t.target_height end
      local ok, hits = pcall(om.vision.find_template, frame, name, q)
      if ok and type(hits) == "table" then
        for _, hit in ipairs(hits) do
          results[#results + 1] = hit
        end
      end
    end
    table.sort(results, function(a, b) return (a.score or 0) > (b.score or 0) end)
    return results
  end

  local function find_one(name_or_list, opts)
    local opts_t = type(opts) == "table" and {} or nil
    if opts_t ~= nil then
      for k, v in pairs(opts) do opts_t[k] = v end
      opts_t.max_results = 1
    else
      opts_t = { max_results = 1 }
    end
    local hits = find_features(name_or_list, opts_t)
    return hits[1]
  end

  local function ocr_box(box_or_name, opts)
    if not st.is_real_mode then return {} end
    local frame = M.get_frame(st)
    local box = resolve_box(box_or_name, frame)
    if box == nil then return {} end
    local q = { box = box }
    if type(opts) == "table" then
      for k, v in pairs(opts) do q[k] = v end
    end
    local ok, lines = pcall(om.vision.ocr, frame, q)
    if ok and type(lines) == "table" then return lines end
    return {}
  end

  local function is_mouse_forte_full(_char_obj)
    if not st.is_real_mode then return false end
    local hit = find_one(Labels.mouse_forte, {
      threshold = 0.6,
      preprocess = pre.BINARIZE_244,
      h_variance = 0.05,
      v_variance = 0.05,
    })
    return hit ~= nil
  end

  local function is_e_forte_full(_char_obj)
    if not st.is_real_mode then return false end
    local hit = find_one(Labels.e_forte, {
      threshold = 0.6,
      preprocess = pre.BINARIZE_220,
      h_variance = 0.05,
      v_variance = 0.05,
    })
    return hit ~= nil
  end

  local function check_outro(char_obj)
    if not char_obj or not char_obj.has_intro then return "null" end
    local best_t = -1
    local outro = "null"
    for _, c in ipairs(st.chars) do
      if c and c ~= char_obj and (c.last_switch_time or -1) > best_t then
        best_t = c.last_switch_time
        outro = c.canonical_template or ("char_" .. tostring(c.id))
      end
    end
    return outro
  end

  local function flying(_char_obj)
    if not st.is_real_mode then return false end
    local box = resolve_box("edge_levitator")
    if box == nil then return false end
    return color_percent(box, char_db.TEXT_WHITE_COLOR) < 0.1
  end

  local in_custom_f_break = false
  local function f_break(char_obj, check_f_on_switch, force)
    if force then
      press(keys.interact, 50)
    end
    if check_f_on_switch and not char_logic.should_check_f_on_switch(char_obj) then
      return false
    end
    if not in_custom_f_break then
      in_custom_f_break = true
      local ok_fb, custom_fb = pcall(char_logic.f_break, char_obj, st.ctx_ref, check_f_on_switch, force)
      in_custom_f_break = false
      if ok_fb and custom_fb ~= nil then
        return custom_fb == true
      elseif not ok_fb then
        error(custom_fb)
      end
    end
    if not st.is_real_mode then return false end
    return combat_check.f_break(st.check_state, keys.interact, M.get_frame(st))
  end

  local function has_long_action()
    if not st.is_real_mode then return true end
    local frame = M.get_frame(st)
    return ui.has_target_enemy_long(frame)
  end

  local function has_char(id_or_tpl)
    local norm = normalize_char_key(id_or_tpl)
    for _, c in ipairs(st.chars) do
      if c and (normalize_char_key(c.id) == norm
        or normalize_char_key(c.canonical_template or "") == norm
        or normalize_char_key(c.name) == norm) then
        return true
      end
    end
    return false
  end

  local ctx = {
    keys = keys,
    is_real_mode = st.is_real_mode,
    is_open_world = st.is_open_world,
    is_open_world_auto_combat = function() return st.is_open_world end,
    now = st.now_fn,
    elapsed_freeze = function(start_t, intro_freeze)
      return M.time_elapsed_accounting_for_freeze(st, start_t, intro_freeze)
    end,
    add_freeze_duration = function(start_t, duration, freeze_time)
      return M.add_freeze_duration(st, start_t, duration, freeze_time)
    end,
    press = press,
    click = click,
    mouse_down = function(btn)
      M.invalidate_frame(st)
      return om.input.mouse_down(0.5, 0.5, { button = btn or "left" })
    end,
    mouse_up = function(btn)
      M.invalidate_frame(st)
      return om.input.mouse_up(0.5, 0.5, { button = btn or "left" })
    end,
    key_down = function(k)
      M.invalidate_frame(st)
      return om.input.key_down(tostring(k))
    end,
    key_up = function(k)
      M.invalidate_frame(st)
      return om.input.key_up(tostring(k))
    end,
    task_name = function() return st.task_name or "" end,
    set_skip_combat_check = function(val)
      st.skip_combat_check = val == true
      if st.check_state ~= nil then
        st.check_state.skip_combat_check = st.skip_combat_check
      end
    end,
    click_right = function(interval_sec) return click(interval_sec, { button = "right" }) end,
    normal_attack = function(_char_obj) return click(0) end,
    normal_attack_until_can_switch = function(char_obj)
      click(0)
      local lp = (char_obj and char_obj.last_perform) or st.now_fn()
      while M.time_elapsed_accounting_for_freeze(st, lp, false) < 1.1 do
        if is_done() then return false end
        click(0.1)
      end
      return not is_done()
    end,
    click_attack = click_attack,
    hold_attack = hold_attack,
    hold_skill = hold_skill,
    hold_resonance = function(_char_obj, duration_sec, cond_fn)
      return hold_key_sec(keys.skill, duration_sec or 0.65, cond_fn)
    end,
    hold_liberation = function(_char_obj, duration_sec, cond_fn)
      if not st.use_liberation then return false end
      return hold_key_sec(keys.liberation, duration_sec or 0.8, cond_fn)
    end,
    hold_key = hold_key_sec,
    continues_right_click = continues_right_click,
    continues_click = continues_click,
    continues_click_until = continues_click_until,
    wait_until = wait_until,
    cast_echo = function() return click_echo(nil, { time_out = 0 }) end,
    cast_liberation = function() return click_liberation(nil) end,
    cast_skill = function() return click_resonance(nil, { send_click = true }) end,
    dodge = function() return press(keys.dodge, 120) end,
    jump = function(after_sleep_sec)
      local down_ms = (after_sleep_sec ~= nil) and 10 or 100
      local ok_j = press(keys.jump, down_ms)
      if after_sleep_sec ~= nil and after_sleep_sec > 0 then
        sleep(math.floor(after_sleep_sec * 1000))
      end
      return ok_j
    end,
    sleep = sleep,
    is_done = is_done,
    -- 参考 OK-WW BaseChar 原语
    box_highlighted = box_highlighted,
    color_percent = color_percent,
    ring_coverage = ring_coverage,
    pixel_rgb = pixel_rgb,
    find_one = find_one,
    find_features = find_features,
    gray_stats = function(box_or_name)
      if not st.is_real_mode then return nil end
      local frame = M.get_frame(st)
      local box = resolve_box(box_or_name, frame)
      if box == nil then return nil end
      local ok, stats = pcall(om.vision.gray_stats, frame, box)
      if ok and type(stats) == "table" then return stats end
      return nil
    end,
    has_lavitator = function()
      return st.check_state ~= nil and st.check_state.has_lavitator == true
    end,
    ocr_box = ocr_box,
    current_resonance = function() return current_white("box_resonance") end,
    current_echo = function() return current_white("box_echo") end,
    current_liberation = function() return current_white("box_liberation") end,
    is_in_team = is_in_team,
    wait_in_team = wait_in_team,
    in_liberation = function() return st.in_liberation end,
    set_in_liberation = function(val)
      st.in_liberation = val == true
      combat_check.set_in_liberation(st.check_state, st.in_liberation)
    end,
    use_tool_box = function()
      local s = base.read_settings()
      return press(s.tool_key, 40)
    end,
    color_percent_ring = function(box_or_name, color_range, inner_ratio, outer_ratio)
      if not st.is_real_mode then return 0 end
      local frame = M.get_frame(st)
      local box = resolve_box(box_or_name, frame)
      if box == nil then return 0 end
      local ok, ratio = pcall(om.vision.color_percent, frame, box, color_range, {
        inner_ratio = inner_ratio or 0.35,
        outer_ratio = outer_ratio or 0.45,
      })
      if ok and type(ratio) == "number" then return ratio end
      return 0
    end,
    color_projection = function(box_or_name, color_spec, axis)
      if not st.is_real_mode then return {} end
      local frame = M.get_frame(st)
      local box = resolve_box(box_or_name, frame)
      if box == nil then return {} end
      local ok, arr = pcall(om.vision.color_projection, frame, box, color_spec, axis or "x")
      if ok and type(arr) == "table" then return arr end
      return {}
    end,
    dft_peak_count = function(box_or_name, color_spec, min_freq, max_freq, min_amp)
      if not st.is_real_mode then return 0, 0 end
      local frame = M.get_frame(st)
      local box = resolve_box(box_or_name, frame)
      if box == nil then return 0, 0 end
      local ok, prof = pcall(om.vision.color_projection, frame, box, color_spec, "x")
      if not ok or type(prof) ~= "table" or #prof < 8 then return 0, 0 end
      local n = #prof
      local mean = 0
      for i = 1, n do mean = mean + prof[i] end
      mean = mean / n
      local best_k, best_amp = 0, 0
      local k_lo = math.max(1, min_freq or 1)
      local k_hi = math.min(math.floor(n / 2), max_freq or math.floor(n / 2))
      for k = k_lo, k_hi do
        local re, im = 0, 0
        for t = 0, n - 1 do
          local ang = -2 * math.pi * k * t / n
          local x = prof[t + 1] - mean
          re = re + x * math.cos(ang)
          im = im + x * math.sin(ang)
        end
        local amp = math.sqrt(re * re + im * im)
        if amp > best_amp then
          best_amp = amp
          best_k = k
        end
      end
      if min_amp and best_amp < min_amp then
        return 0, best_amp
      end
      return best_k, best_amp
    end,
    has_cd = has_cd,
    get_cd = function(char_obj, box_name)
      if not st.is_real_mode then return 0 end
      local frame = M.get_frame(st)
      return M.get_cd(st, frame, box_name, char_obj and char_obj.index or 1)
    end,
    shorekeeper_auto_dodge = function(condition_fn)
      if type(condition_fn) ~= "function" then return false end
      local sk = nil
      for _, c in ipairs(st.chars) do
        if c and c.id == "shorekeeper" then
          sk = c
          break
        end
      end
      if sk == nil then return false end
      local outro_t = sk.outrotime or -1
      local cnt = sk.dodge_count or 0
      if outro_t < 0 or cnt <= 0 or M.time_elapsed_accounting_for_freeze(st, outro_t, false) >= 30 then
        return false
      end
      local clicked = false
      local t0 = st.now_fn()
      while (st.now_fn() - t0) < 1.5 do
        if is_done() or not condition_fn() then break end
        continues_right_click(sk, 0.05)
        sleep(50)
        clicked = true
      end
      if clicked then
        sk.dodge_count = math.max(0, cnt - 1)
      end
      return clicked
    end,
    available = available,
    resonance_available = resonance_available,
    echo_available = echo_available,
    liberation_available = liberation_available,
    get_current_con = get_current_con,
    is_con_full = is_con_full,
    is_forte_full = is_forte_full,
    is_mouse_forte_full = is_mouse_forte_full,
    is_e_forte_full = is_e_forte_full,
    has_buff = function(char_obj) return has_buff(st, char_obj) end,
    has_all_buff = function(char_obj)
      if not char_obj or not char_obj.has_intro then return false end
      local others = 0
      for _, c in ipairs(st.chars) do
        if c and c ~= char_obj then
          others = others + 1
          if c.buff_time <= 0 or not has_buff(st, c) then return false end
        end
      end
      return others == 2
    end,
    check_outro = check_outro,
    is_first_engage = function(char_obj)
      if not char_obj then return false end
      local d = (char_obj.last_perform or 0) - (st.combat_start or 0)
      return d >= 0 and d < 0.4
    end,
    flying = flying,
    f_break = f_break,
    has_long_action = has_long_action,
    has_long_action2 = function()
      local b = resolve_box(Labels.target_box_long2)
      if b == nil then return false end
      local frame = M.get_frame(st)
      local has_name = combat_check.get_target_names(frame)
      return find_one(has_name, { box = b, threshold = 0.6 }) ~= nil
    end,
    has_short_action = function()
      local b = resolve_box(Labels.target_box_short)
      if b == nil then return false end
      local frame = M.get_frame(st)
      local has_name = combat_check.get_target_names(frame)
      return find_one(has_name, { box = b, threshold = 0.6 }) ~= nil
    end,
    chars = function() return st.chars end,
    get_current_char = function()
      for _, c in ipairs(st.chars) do
        if c and c.is_current_char then return c end
      end
      return st.chars[1]
    end,
    has_char = has_char,
    char_config = function(_char_obj) return read_char_config() end,
    cycle_start = function(char_obj)
      if char_obj then char_obj.cycle_start_time = st.now_fn() end
    end,
    cycle_sleep = function(char_obj, duration_sec)
      local dur = tonumber(duration_sec) or 0.1
      local start_t = (char_obj and char_obj.cycle_start_time) or st.now_fn()
      local remain = dur - (st.now_fn() - start_t)
      f_break(char_obj, false, false)
      if remain > 0 then sleep(math.floor(remain * 1000)) end
    end,
    send_resonance_key = send_resonance_key,
    send_echo_key = send_echo_key,
    send_liberation_key = send_liberation_key,
    click_resonance = click_resonance,
    click_echo = click_echo,
    click_liberation = click_liberation,
    heavy_attack = heavy_attack,
    heavy_click_forte = heavy_click_forte,
    continues_normal_attack = continues_normal_attack,
    wait_intro = wait_intro,
    wait_down = function(char_obj, click_opt)
      if not st.is_real_mode then return true end
      local is_click = click_opt ~= false
      local freeze = (char_obj and tonumber(char_obj.intro_motion_freeze_duration)) or 0.9
      if not flying(char_obj) then
        if char_obj and char_obj.has_intro then
          if is_click then
            return continues_normal_attack(char_obj, freeze)
          end
          return sleep(math.floor(freeze * 1000))
        end
        return true
      end
      local t0 = st.now_fn()
      while (st.now_fn() - t0) < 2.5 do
        if is_done() then return false end
        if not flying(char_obj) then
          return true
        end
        if is_click then click(0.2) else sleep(200) end
      end
      return true
    end,
    need_fast_perform = need_fast_perform,
    switch_next_char = switch_next_char,
    switch_other_char = switch_other_char,
  }
  st.ctx_ref = ctx
  return ctx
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

function M.parse_custom_axis(axis_text)
  if type(axis_text) ~= "string" then
    return nil, "战斗轴文本为空"
  end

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
      segments[#segments + 1] = { slot = slot, actions = actions }
    end
  end
  if #segments == 0 then
    return nil, "未解析到任何有效战斗轴段落"
  end
  return segments, nil
end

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
            local profile = char_db.get_by_id(char_key)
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

--- 通用战斗主循环（实机自动启用 OK-WW 状态机 + 头像识别 + 协奏环 + CD OCR + 优先度切人）。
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

  local st = M.new_state(cfg, {
    task_name = opts.task_name,
    stateful = opts.stateful,
    is_open_world = opts.is_open_world,
    use_liberation = opts.use_liberation,
  })
  local start_clock = mono_sec()
  local deadline = start_clock + (max_duration_ms / 1000)
  local last_check_at = -1
  local finished_reason = nil
  local last_sig = nil
  local static_streak = 0
  local no_target_since = nil
  local no_combat_signal_since = nil
  local last_relock_at = start_clock
  local last_settle_ocr_at = -1
  local empty_lines = {}
  local no_target_grace_sec = (opts.no_target_grace_sec ~= nil) and tonumber(opts.no_target_grace_sec) or 6.0
  local no_combat_signal_grace_sec = (opts.no_combat_signal_grace_sec ~= nil) and tonumber(opts.no_combat_signal_grace_sec) or 3.5

  local function handle_no_target_state(frame, lines, now, initial_check)
    if auto_lock and not initial_check and (now - last_relock_at) >= 1.2 then
      last_relock_at = now
      om.task.log("info", "战斗中未锁敌（no_target），发送中键尝试重新锁敌")
      M.invalidate_frame(st)
      om.input.click(0.5, 0.5, { button = "middle" })
    end
    if initial_check
      or (frame ~= nil and ui.has_challenge_p(frame))
      or (keep_fighting_when ~= nil and keep_fighting_when(frame, lines))
    then
      no_target_since = nil
      return false
    end
    if no_target_since == nil then
      no_target_since = now
      om.task.log("info", string.format("检测到脱战图标（no_target），进入 %.1fs 宽限计时", no_target_grace_sec))
    end
    if (now - no_target_since) >= no_target_grace_sec then
      finished_reason = "no_target"
      return true
    end
    return false
  end

  local function poll_stop_state(force, initial_check)
    if finished_reason ~= nil then
      return true
    end
    if om.task.is_cancelled() then
      finished_reason = "cancelled"
      return true
    end
    local now = mono_sec()
    if now >= deadline then
      finished_reason = "timeout"
      return true
    end
    if not force and last_check_at >= 0 and (now - last_check_at) < check_interval_sec then
      return false
    end
    last_check_at = now

    -- 实机零全屏 OCR 极速通道（右侧队标在场时只走纯模板判定，不跑全屏 OCR 阻塞连招）。
    if st.is_real_mode and idle_frames_limit == 0 then
      local frame, _frame_guard <close> = M.pin_frame(st, 0.025)
      if stop_when ~= nil then
        local hit, custom_reason = stop_when(frame, empty_lines)
        if hit then
          finished_reason = type(custom_reason) == "string" and custom_reason ~= "" and custom_reason or "stop_when"
          return true
        end
      end

      local in_team_hud = ui.is_in_team(frame)
      if not in_team_hud and ui.has_revive_popup(frame) then
        om.task.log("info", "战斗结束判定触发：char_dead（复苏弹窗模板命中）")
        finished_reason = "char_dead"
        return true
      end

      if in_team_hud then
        no_combat_signal_since = nil
        local active_char = st.ctx_ref and st.ctx_ref.get_current_char and st.ctx_ref.get_current_char() or nil
        if st.skip_combat_check or (active_char ~= nil and char_logic.skip_combat_check(active_char, st.ctx_ref)) then
          no_target_since = nil
          return false
        end
        if ui.has_locked_target(frame) or ui.has_target_enemy_long(frame) then
          no_target_since = nil
          return false
        end
        if ui.has_no_target(frame) then
          return handle_no_target_state(frame, empty_lines, now, initial_check)
        end
        no_target_since = nil
        return false
      end

      -- 右侧队标消失：若处于大招特写动画期不以 no_combat_signal/no_target 误断，但仍以 >=1.0s 低频检测结算或 stop_when；
      if st.in_liberation then
        no_combat_signal_since = nil
        if last_settle_ocr_at >= 0 and (now - last_settle_ocr_at) < 1.0 then
          return false
        end
        last_settle_ocr_at = now
        local lines = ui.ocr_lines(frame)
        if stop_when ~= nil then
          local hit, custom_reason = stop_when(frame, lines)
          if hit then
            finished_reason = type(custom_reason) == "string" and custom_reason ~= "" and custom_reason or "stop_when"
            return true
          end
        end
        local fighting, reason = M.in_combat(frame, lines)
        if not fighting and reason ~= "no_combat_signal" and reason ~= "no_target" then
          om.task.log("info", "大招演出期间检测到战斗结束信号：" .. tostring(reason))
          finished_reason = reason
          return true
        end
        return false
      end
      if not initial_check and last_settle_ocr_at >= 0 and (now - last_settle_ocr_at) < 1.0 then
        return false
      end
      last_settle_ocr_at = now
      local lines = ui.ocr_lines(frame)
      if stop_when ~= nil then
        local hit, custom_reason = stop_when(frame, lines)
        if hit then
          finished_reason = type(custom_reason) == "string" and custom_reason ~= "" and custom_reason or "stop_when"
          return true
        end
      end
      local fighting, reason = M.in_combat(frame, lines)
      if fighting or reason == "no_target" then
        no_combat_signal_since = nil
        return false
      end
      -- 单帧无队标/无信号可能是切人、受击、大招起手或特效遮挡，需持续无信号达到宽限期才判脱战结束。
      if reason == "no_combat_signal" then
        if no_combat_signal_since == nil then
          no_combat_signal_since = now
          om.task.log("debug", string.format("暂未检测到队标或战斗信号，进入 %.1fs 宽限计时", no_combat_signal_grace_sec))
          return false
        end
        if initial_check or (now - no_combat_signal_since) < no_combat_signal_grace_sec then
          return false
        end
      end
      om.task.log("info", "战斗结束判定触发：" .. tostring(reason))
      finished_reason = reason
      return true
    end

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
        return handle_no_target_state(frame, lines, now, initial_check)
      end
      om.task.log("info", "战斗结束判定触发：" .. tostring(reason))
      finished_reason = reason
      return true
    else
      no_target_since = nil
    end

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
  end, st)

  if poll_stop_state(true, true) then
    return {
      finished = finished_reason ~= "timeout" and finished_reason ~= "cancelled",
      reason = finished_reason,
      elapsed_ms = math.floor((mono_sec() - start_clock) * 1000),
    }
  end

  -- 实机自动识别 1/2/3 号位角色头像
  if st.is_real_mode then
    local init_frame <close> = om.window.capture()
    local loaded, any_tpl_hit = M.load_chars(st, init_frame, team)
    local names = {}
    for i = 1, #loaded do
      names[#names + 1] = string.format("%s(%.2f)", loaded[i].name, loaded[i].confidence or 0)
    end
    om.task.watch("team_detected", table.concat(names, " / "), "识别队伍")
    om.task.log("info", (any_tpl_hit and "头像模板识别队伍：" or "回退预设队伍：") .. table.concat(names, ", "))
  else
    M.load_chars(st, nil, team)
  end

  if auto_lock then
    om.input.lock_target()
    om.input.click(0.5, 0.5, { button = "middle" })
    ctx.sleep(120)
  end

  if st.is_real_mode and opts.switch_healer ~= false and settings.switchHealer ~= false then
    M.switch_healer(st, ctx)
  end

  local switch_keys = { ctx.keys.switch1, ctx.keys.switch2, ctx.keys.switch3 }
  local round = 0

  while not poll_stop_state(true, false) do
    om.task.check_cancelled()
    round = round + 1
    om.task.watch("combat_round", round, "战斗轮次")

    if mode == "custom" and compiled_axis ~= nil then
      for idx = 1, #compiled_axis do
        if poll_stop_state(true, false) then
          break
        end
        local seg = compiled_axis[idx]
        om.task.progress(string.format("自定义轴：槽位 %d（第 %d 轮）", seg.slot, round))
        ctx.press(switch_keys[seg.slot], 220)
        if not execute_axis_actions(ctx, seg.actions) then
          break
        end
      end
    elseif st.is_real_mode then
      -- 参考 OK-WW combat_once：每轮调度当前场上角色执行完整状态机（内部根据协奏/优先级自动切人）
      local cur_char = st.chars[1]
      for _, c in ipairs(st.chars) do
        if c and c.is_current_char then
          cur_char = c
          break
        end
      end
      if cur_char == nil then
        break
      end
      local override_actions = char_overrides[normalize_char_key(cur_char.id)]
        or char_overrides[normalize_char_key(cur_char.name)]
      om.task.progress(string.format("角色状态机：%d 号位 %s（第 %d 轮）", cur_char.index, cur_char.name, round))
      if override_actions ~= nil then
        if not execute_axis_actions(ctx, override_actions) then
          break
        end
        ctx.switch_next_char(cur_char)
      else
        cur_char.last_perform = st.now_fn()
        st.throw_on_stop = true
        local ok_perf, perf_err = pcall(char_logic.perform, cur_char, ctx)
        st.throw_on_stop = false
        if not ok_perf then
          if tostring(perf_err):find(COMBAT_STOP_SENTINEL, 1, true) ~= nil then
            break
          end
          M.invalidate_frame(st)
          error(perf_err)
        end
      end
    else
      -- 非实时模拟模式：按 1→2→3 槽位统一经由 char_logic.perform 执行（已移除旧 chars.lua 双轨表）。
      for slot = 1, 3 do
        if poll_stop_state(true, false) then
          break
        end
        local char_id = team[slot]
        local meta = char_db.get_by_id(char_id)
        local label = (meta and meta.name) or char_id
        local override_actions = (meta and char_overrides[normalize_char_key(meta.id)])
          or char_overrides[normalize_char_key(char_id)]
        om.task.progress(string.format("轮换输出：%d 号位 %s（第 %d 轮）", slot, label, round))
        ctx.press(switch_keys[slot], 240)
        if override_actions ~= nil then
          if not execute_axis_actions(ctx, override_actions) then
            break
          end
        else
          local sim_char = make_char_obj(slot, char_id, meta, 1.0)
          char_logic.perform(sim_char, ctx)
        end
      end
    end
  end

  if st.is_real_mode then
    for _, c in ipairs(st.chars) do
      if c and c.is_current_char then
        char_logic.on_combat_end(c, ctx, st.chars)
        break
      end
    end
    -- 战后切回治疗位并重置全队角色状态（参考 OK-WW BaseCombatTask.combat_end / switch_healer）
    if opts.switch_healer ~= false then
      M.switch_healer(st, ctx)
    end
    for _, c in ipairs(st.chars) do
      if c then
        char_logic.reset_char(c)
      end
    end
  end
  M.invalidate_frame(st)

  local elapsed_ms = math.floor((mono_sec() - start_clock) * 1000)
  if finished_reason == "cancelled" then
    om.task.check_cancelled()
  end

  if finished_reason == "timeout" then
    return { finished = false, reason = "timeout", elapsed_ms = elapsed_ms }
  end

  return { finished = true, reason = finished_reason or "done", elapsed_ms = elapsed_ms }
end

--- 切至队内可用的治疗位（参考 OK-WW BaseCombatTask.switch_healer）。
function M.switch_healer(state, ctx)
  if type(state) ~= "table" or type(state.chars) ~= "table" or #state.chars < 2 then
    return false
  end
  local cur = nil
  local healer = nil
  for _, c in ipairs(state.chars) do
    if c and c.is_current_char then cur = c end
    if c and c.is_healer and healer == nil then healer = c end
  end
  if healer == nil or cur == healer then
    return false
  end
  local pri = char_logic.switch_priority(healer, ctx, cur, false, false)
  if pri <= P.NO then
    return false
  end
  local switch_keys = { ctx.keys.switch1, ctx.keys.switch2, ctx.keys.switch3 }
  local key = switch_keys[healer.index] or tostring(healer.index)
  om.task.log("info", string.format("切换治疗位：%s(%d)", tostring(healer.name), healer.index))
  if not ctx.is_real_mode then
    ctx.press(key, 150)
    for _, c in ipairs(state.chars) do
      if c then c.is_current_char = (c == healer) end
    end
    return true
  end
  local start_t = state.now_fn()
  while (state.now_fn() - start_t) < 2.5 do
    if ctx.is_done() then return false end
    ctx.press(key, 120)
    local in_team, cur_slot = ctx.is_in_team()
    if in_team and cur_slot == healer.index then
      for _, c in ipairs(state.chars) do
        if c then c.is_current_char = (c == healer) end
      end
      return true
    end
    ctx.sleep(60)
  end
  return false
end

--- 创建常驻自动战斗持久化会话（整场战斗保留 CD/Buff/冻结/治疗锁定状态，参考 OK-WW AutoCombatTask）。
function M.create_session(opts)
  opts = type(opts) == "table" and opts or {}
  local cfg = base.read_settings()
  local preset = M.resolve_team_preset(opts.team_preset)
  local team = resolve_team(opts.team, preset)
  local st = M.new_state(cfg, {
    is_open_world = opts.is_open_world ~= false,
    use_liberation = opts.use_liberation ~= false,
  })
  local deadline = 0
  local ctx = M.build_context(cfg, function()
    return om.task.is_cancelled() or (deadline > 0 and mono_sec() >= deadline)
  end, st)
  if st.is_real_mode then
    local f <close> = om.window.capture()
    M.load_chars(st, f, team)
  else
    M.load_chars(st, nil, team)
  end
  if opts.auto_lock ~= false then
    pcall(om.input.lock_target)
    pcall(om.input.click, 0.5, 0.5, { button = "middle" })
  end
  return {
    state = st,
    ctx = ctx,
    team = team,
    set_deadline = function(d) deadline = d end,
    round = 0,
  }
end

--- 在持久化战斗会话中执行不超过 max_ms 的一拍状态机（供 resident.lua 调用）。
function M.step_tick(session, max_ms)
  if type(session) ~= "table" or session.state == nil or session.ctx == nil then
    return false
  end
  local limit_sec = math.max(0.4, (tonumber(max_ms) or 2000) / 1000.0)
  session.set_deadline(mono_sec() + limit_sec)
  session.round = (session.round or 0) + 1
  local st = session.state
  local cur_char = st.chars[1]
  for _, c in ipairs(st.chars) do
    if c and c.is_current_char then
      cur_char = c
      break
    end
  end
  if cur_char == nil then
    return false
  end
  cur_char.last_perform = st.now_fn()
  st.throw_on_stop = true
  local ok_perf, perf_err = pcall(char_logic.perform, cur_char, session.ctx)
  st.throw_on_stop = false
  M.invalidate_frame(st)
  if not ok_perf and tostring(perf_err):find(COMBAT_STOP_SENTINEL, 1, true) == nil then
    error(perf_err)
  end
  return not om.task.is_cancelled()
end

--- 结束常驻战斗会话：执行当前角色 on_combat_end 并重置全队角色状态。
function M.end_session(session)
  if type(session) ~= "table" or session.state == nil then
    return
  end
  local st = session.state
  st.throw_on_stop = false
  if session.ctx ~= nil then
    session.set_deadline(mono_sec() + 3.0)
    for _, c in ipairs(st.chars) do
      if c and c.is_current_char then
        pcall(char_logic.on_combat_end, c, session.ctx, st.chars)
        break
      end
    end
  end
  for _, c in ipairs(st.chars) do
    if c then
      pcall(char_logic.reset_char, c)
    end
  end
  M.invalidate_frame(st)
end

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

    return M.run_fight({
      max_duration_ms = max_duration_sec * 1000,
      team_preset = team_preset,
      team = team,
      mode = mode,
      custom_axis = params.customAxis,
      auto_lock = auto_lock,
      idle_frames_limit = params.idleFramesLimit,
    })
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
    return { success = true, message = msg }
  end
  local msg = string.format("自动战斗超时（原因：%s，耗时 %.1fs）", tostring(result.reason), elapsed_sec)
  om.task.step_end(step_id, "failed", msg)
  return { success = false, retryable = false, message = msg }
end

return M
