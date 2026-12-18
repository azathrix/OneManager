-- 鸣潮 Lua 自动化插件入口脚本（0.4.2 首版）。

local daily = require("daily")

local handlers = {
  ["check-window"] = daily.run_check_window,
  ["claim-daily"] = daily.run_claim_daily,
  ["return-world"] = daily.run_return_world,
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
    return handlers[task_id](task_id, cfg)
  end

  local items = normalize_tasks(task_id, cfg)
  if #items == 0 then
    error("任务表中没有可执行的鸣潮任务")
  end

  local summaries = {}
  for _, item in ipairs(items) do
    om.task.check_cancelled()
    local fn = handlers[item.taskId]
    if not fn then
      error("未知鸣潮任务：" .. tostring(item.taskId))
    end
    local res = fn(item.id, item.params)
    if type(res) == "table" and res.success == false then
      return res
    end
    if type(res) == "table" and type(res.message) == "string" and res.message ~= "" then
      summaries[#summaries + 1] = res.message
    end
  end

  return {
    success = true,
    message = table.concat(summaries, "；"),
  }
end

return {
  run = run,
}
