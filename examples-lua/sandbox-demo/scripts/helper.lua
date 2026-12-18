-- 通用示例插件辅助模块（同时用于验证受控 require("helper") 加载）。

local M = {}

function M.clamp_int(value, fallback, min_val)
  local n = tonumber(value)
  if n == nil then
    n = fallback
  end
  n = math.floor(n)
  if min_val ~= nil and n < min_val then
    n = min_val
  end
  return n
end

function M.format_step_progress(label, index, total)
  return string.format("%s：%d / %d", label, index, total)
end

-- 将 config 统一规范化为有序任务项列表：{ { id = ..., taskId = ..., params = ... }, ... }
-- 兼容宿主 adapt_lua_config 注入的 taskRows，以及直接传入的 tasks 字符串数组 + options。
function M.normalize_tasks(task_id, config)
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

  if type(task_id) == "string" and task_id ~= "" then
    items[#items + 1] = {
      id = task_id,
      taskId = task_id,
      params = config,
    }
  end
  return items
end

return M
