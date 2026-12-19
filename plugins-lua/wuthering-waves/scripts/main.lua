-- 鸣潮 Lua 自动化插件入口脚本（对齐 OK-WW d555ad0）。

local daily = require("daily")
local benefits = require("benefits")
local combat = require("combat")
local farm = require("farm")
local echo = require("echo")
local enhance_echo = require("enhance_echo")
local change_echo = require("change_echo")
local five_to_one = require("five_to_one")
local farm_map = require("farm_map")
local diagnosis = require("diagnosis")
local weekly = require("weekly")
local resident = require("resident")

local handlers = {
  ["auto-login"] = daily.run_auto_login,
  ["check-window"] = daily.run_check_window,
  ["claim-daily"] = daily.run_claim_daily,
  ["return-world"] = daily.run_return_world,
  ["claim-mail"] = benefits.run_claim_mail,
  ["claim-radio"] = benefits.run_claim_radio,
  ["skip-dialog"] = benefits.run_skip_dialog,
  ["combat"] = combat.run_combat_task,
  ["farm-simulation"] = farm.run_farm_simulation,
  ["farm-forgery"] = farm.run_farm_forgery,
  ["farm-tacet"] = farm.run_farm_tacet,
  ["cultivation"] = farm.run_cultivation,
  ["farm-nightmare"] = echo.run_farm_nightmare,
  ["farm-4c"] = echo.run_farm_4c,
  ["merge-echo"] = echo.run_merge_echo,
  ["enhance-echo"] = enhance_echo.run_enhance_echo,
  ["change-echo"] = change_echo.run_change_echo,
  ["five-to-one"] = five_to_one.run_five_to_one,
  ["farm-map"] = farm_map.run_farm_map,
  ["diagnosis"] = diagnosis.run_diagnosis,
  ["weekly-garden"] = weekly.run_weekly_garden,
  ["weekly-wastes"] = weekly.run_weekly_wastes,
  ["resident-assist"] = resident.run_resident,
}

-- 将配置统一规范化为有序任务列表，兼容宿主注入的 taskRows 与直接传入的 tasks + options。
local function normalize_tasks(task_id, config)
  local items = {}
  if type(config) ~= "table" then
    return items
  end

  if type(config.taskRows) == "table" and #config.taskRows > 0 then
    for i, row in ipairs(config.taskRows) do
      if type(row) == "table" and row.enabled ~= false and type(row.taskId) == "string" then
        items[#items + 1] = {
          id = (type(row.id) == "string" and row.id ~= "") and row.id or (row.taskId .. "-" .. tostring(i)),
          taskId = row.taskId,
          params = type(row.params) == "table" and row.params or {},
        }
      end
    end
    return items
  end

  if type(config.tasks) == "table" and #config.tasks > 0 then
    local options = type(config.options) == "table" and config.options or {}
    for i, entry in ipairs(config.tasks) do
      if type(entry) == "string" then
        local params = type(options[entry]) == "table" and options[entry] or {}
        items[#items + 1] = {
          id = entry .. "-" .. tostring(i),
          taskId = entry,
          params = params,
        }
      elseif type(entry) == "table" and entry.enabled ~= false and type(entry.taskId) == "string" then
        items[#items + 1] = {
          id = (type(entry.id) == "string" and entry.id ~= "") and entry.id or (entry.taskId .. "-" .. tostring(i)),
          taskId = entry.taskId,
          params = type(entry.params) == "table" and entry.params or {},
        }
      end
    end
    return items
  end

  if type(task_id) == "string" and task_id ~= "" and handlers[task_id] then
    items[#items + 1] = {
      id = task_id,
      taskId = task_id,
      params = config,
    }
  end
  return items
end

local function run(task_id, config)
  local cfg = type(config) == "table" and config or (om.task.config() or {})
  if handlers[task_id] then
    om.task.log("info", "开始执行单项任务：" .. tostring(task_id))
    local ok, res = pcall(handlers[task_id], task_id, cfg)
    if not ok then
      if om.error_kind(res) ~= "cancelled" then
        om.task.log("error", "任务异常中止（" .. tostring(task_id) .. "）：" .. tostring(res))
      end
      error(res)
    end
    om.task.log("info", "单项任务结束（" .. tostring(task_id) .. "）：" .. tostring(type(res) == "table" and res.message or "完成"))
    return res
  end

  local items = normalize_tasks(task_id, cfg)
  if #items == 0 then
    error("任务表中没有可执行的鸣潮任务")
  end

  local summaries = {}
  for idx, item in ipairs(items) do
    om.task.check_cancelled()
    local fn = handlers[item.taskId]
    if not fn then
      error("未知鸣潮任务：" .. tostring(item.taskId))
    end
    om.task.log("info", string.format("开始第 %d/%d 项任务：%s", idx, #items, tostring(item.taskId)))
    local ok, res = pcall(fn, item.id, item.params)
    if not ok then
      if om.error_kind(res) ~= "cancelled" then
        om.task.log("error", string.format("第 %d/%d 项任务报错（%s）：%s", idx, #items, tostring(item.taskId), tostring(res)))
      end
      error(res)
    end
    if type(res) == "table" and res.success == false then
      om.task.log("warn", string.format("第 %d/%d 项任务未通过（%s）：%s", idx, #items, tostring(item.taskId), tostring(res.message or "")))
      return res
    end
    if type(res) == "table" and type(res.message) == "string" and res.message ~= "" then
      om.task.log("info", string.format("第 %d/%d 项完成（%s）：%s", idx, #items, tostring(item.taskId), res.message))
      summaries[#summaries + 1] = res.message
    end
  end

  return {
    success = true,
    message = table.concat(summaries, "；"),
  }
end

-- 最小只读 JSON 解析器，供启动参数钩子解析启动器配置（畸形输入返回 nil）。
local function decode_json(text)
  if type(text) ~= "string" or text == "" then
    return nil
  end
  local len = #text
  local pos = 1

  local function skip_ws()
    while pos <= len do
      local b = string.byte(text, pos)
      if b == 32 or b == 9 or b == 10 or b == 13 then
        pos = pos + 1
      else
        break
      end
    end
  end

  local parse_value

  local function parse_string()
    pos = pos + 1 -- skip opening '"'
    local parts = {}
    while pos <= len do
      local b = string.byte(text, pos)
      if b == 34 then -- '"'
        pos = pos + 1
        return table.concat(parts)
      elseif b == 92 then -- '\\'
        pos = pos + 1
        if pos > len then
          error("unterminated escape")
        end
        local esc = string.sub(text, pos, pos)
        pos = pos + 1
        if esc == '"' or esc == "\\" or esc == "/" then
          parts[#parts + 1] = esc
        elseif esc == "b" then
          parts[#parts + 1] = "\b"
        elseif esc == "f" then
          parts[#parts + 1] = "\f"
        elseif esc == "n" then
          parts[#parts + 1] = "\n"
        elseif esc == "r" then
          parts[#parts + 1] = "\r"
        elseif esc == "t" then
          parts[#parts + 1] = "\t"
        elseif esc == "u" then
          local hex = string.sub(text, pos, pos + 3)
          if #hex ~= 4 or not hex:match("^[0-9a-fA-F]+$") then
            error("invalid unicode escape")
          end
          pos = pos + 4
          local cp = tonumber(hex, 16)
          if cp >= 0xD800 and cp <= 0xDBFF and string.sub(text, pos, pos + 1) == "\\u" then
            local low_hex = string.sub(text, pos + 2, pos + 5)
            local low = tonumber(low_hex, 16)
            if low and low >= 0xDC00 and low <= 0xDFFF then
              pos = pos + 6
              cp = 0x10000 + ((cp - 0xD800) * 0x400) + (low - 0xDC00)
            end
          end
          parts[#parts + 1] = utf8.char(cp)
        else
          error("invalid escape")
        end
      elseif b < 32 then
        error("unescaped control char")
      else
        local start = pos
        while pos <= len do
          local nb = string.byte(text, pos)
          if nb == 34 or nb == 92 or nb < 32 then
            break
          end
          pos = pos + 1
        end
        parts[#parts + 1] = string.sub(text, start, pos - 1)
      end
    end
    error("unterminated string")
  end

  local function parse_number()
    local start = pos
    local s = string.match(text, "^%-?%d+%.?%d*[eE]?[%+%-]?%d*", pos)
    if not s or #s == 0 then
      error("invalid number")
    end
    local n = tonumber(s)
    if n == nil then
      error("invalid number")
    end
    pos = start + #s
    return n
  end

  local function parse_array(depth)
    pos = pos + 1 -- skip '['
    local arr = {}
    skip_ws()
    if pos <= len and string.byte(text, pos) == 93 then -- ']'
      pos = pos + 1
      return arr
    end
    local idx = 1
    while true do
      arr[idx] = parse_value(depth + 1)
      idx = idx + 1
      skip_ws()
      local b = string.byte(text, pos)
      if b == 93 then -- ']'
        pos = pos + 1
        return arr
      elseif b == 44 then -- ','
        pos = pos + 1
      else
        error("expected ',' or ']'")
      end
    end
  end

  local function parse_object(depth)
    pos = pos + 1 -- skip '{'
    local obj = {}
    skip_ws()
    if pos <= len and string.byte(text, pos) == 125 then -- '}'
      pos = pos + 1
      return obj
    end
    while true do
      skip_ws()
      if pos > len or string.byte(text, pos) ~= 34 then
        error("expected string key")
      end
      local key = parse_string()
      skip_ws()
      if pos > len or string.byte(text, pos) ~= 58 then -- ':'
        error("expected ':'")
      end
      pos = pos + 1
      obj[key] = parse_value(depth + 1)
      skip_ws()
      local b = string.byte(text, pos)
      if b == 125 then -- '}'
        pos = pos + 1
        return obj
      elseif b == 44 then -- ','
        pos = pos + 1
      else
        error("expected ',' or '}'")
      end
    end
  end

  parse_value = function(depth)
    if depth > 64 then
      error("max depth exceeded")
    end
    skip_ws()
    if pos > len then
      error("unexpected end")
    end
    local b = string.byte(text, pos)
    if b == 34 then
      return parse_string()
    elseif b == 123 then
      return parse_object(depth)
    elseif b == 91 then
      return parse_array(depth)
    elseif b == 116 and string.sub(text, pos, pos + 3) == "true" then
      pos = pos + 4
      return true
    elseif b == 102 and string.sub(text, pos, pos + 4) == "false" then
      pos = pos + 5
      return false
    elseif b == 110 and string.sub(text, pos, pos + 3) == "null" then
      pos = pos + 4
      return nil
    elseif b == 45 or (b >= 48 and b <= 57) then
      return parse_number()
    else
      error("unexpected token")
    end
  end

  local ok, val = pcall(function()
    local v = parse_value(0)
    skip_ws()
    if pos <= len then
      error("trailing data")
    end
    return v
  end)
  if not ok then
    return nil
  end
  return val
end

local QUALITY_FLAG_WHITELIST = {
  sd = "-krqlv=sd",
  hd = "-krqlv=hd",
  uhd = "-krqlv=uhd",
}

local function quality_arg(name)
  if type(name) ~= "string" then
    return nil
  end
  return QUALITY_FLAG_WHITELIST[string.lower(name)]
end

-- 启动参数钩子：仅接受白名单内的资源包清晰度标记，避免把任意配置文本拼进命令行。
function resolve_launch_args(_install_dir, fs)
  if type(fs) ~= "table" then
    return {}
  end

  if type(fs.read_base64_xor) == "function" then
    local raw_state = fs.read_base64_xor("../kr_game_cache/platform_ui_state.bin", 0x63)
    local state = decode_json(raw_state)
    if type(state) == "table" then
      local active = state.activeGameScope
      if type(active) == "table" and active.gameIdentity == "Aki" then
        local arg = quality_arg(active.bundleName)
        if arg ~= nil then
          return { arg }
        end
      end
      local recent = state.recentGames
      if type(recent) == "table" and type(recent.Aki) == "table" then
        local arg = quality_arg(recent.Aki.bundleName)
        if arg ~= nil then
          return { arg }
        end
      end
    end
  end

  if type(fs.read_text) == "function" then
    local raw_manifest = fs.read_text("launcherDownloadConfig.json")
    local manifest = decode_json(raw_manifest)
    if type(manifest) == "table" and type(manifest.bundles) == "table" then
      -- 1:1 对齐 OK-WW game_launcher.py:44-51：仅当下载清单中唯一确定一个资源包时才采信。
      local seen = {}
      local count = 0
      local single = nil
      for name, _ in pairs(manifest.bundles) do
        local arg = quality_arg(name)
        if arg ~= nil and not seen[arg] then
          seen[arg] = true
          count = count + 1
          single = arg
        end
      end
      if count == 1 and single ~= nil then
        return { single }
      end
    end
  end

  -- 无法唯一确认资源包时明确告警并通知（对齐 OK-WW game_launcher.py:64-68），避免静默猜高画质启动报错。
  if type(om) == "table" and type(om.notify) == "function" then
    om.notify("warn", "启动参数检测", "未能读取唯一游戏资源包配置，已回退 -krqlv=hd 启动。")
  end
  return { "-krqlv=hd" }
end

return {
  run = run,
  resolve_launch_args = resolve_launch_args,
}
