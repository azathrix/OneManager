-- 通用示例 Lua 插件入口脚本（与任何游戏无关）。

local helper = require("helper")

local handlers = {}

handlers["demo-counter"] = function(step_id, params)
  local settings = om.task.settings() or {}
  local loops = helper.clamp_int(params.loops, 3, 1)
  local step_delay = helper.clamp_int(params.stepDelayMs, helper.clamp_int(settings.sampleIntervalMs, 150, 0), 0)
  local simulate_fail = params.simulateFail == true
  local verbose = settings.verboseLog ~= false

  local prev_runs = tonumber(om.storage.get("counter_runs")) or 0
  local run_index = prev_runs + 1
  om.storage.set("counter_runs", run_index)

  om.task.watch("loops_total", loops, "目标次数")
  om.task.watch("storage_runs", run_index, "累计运行")

  om.task.step(step_id, function()
    om.task.log("info", string.format("开始计数示例：共 %d 轮，间隔 %d ms", loops, step_delay))
    for i = 1, loops do
      om.task.check_cancelled()
      om.storage.set("last_count", i)
      om.task.watch("counter", i, "当前计数")
      local msg = helper.format_step_progress("计数进度", i, loops)
      om.task.progress(msg)
      if verbose then
        om.task.log("info", msg)
      end
      if step_delay > 0 then
        om.task.sleep(step_delay)
      end
    end
    if simulate_fail then
      om.task.log("error", "已开启模拟失败，主动终止计数示例")
      error("模拟计数任务失败")
    end
    om.task.log("info", string.format("计数示例完成：共 %d 轮（累计运行 %d 次）", loops, run_index))
  end)

  return {
    success = true,
    message = string.format("计数完成 %d/%d（累计运行 %d 次）", loops, loops, run_index),
  }
end

handlers["demo-input-guard"] = function(step_id, params)
  local settings = om.task.settings() or {}
  local key = (type(params.key) == "string" and params.key ~= "") and params.key
    or ((type(settings.actionKey) == "string" and settings.actionKey ~= "") and settings.actionKey or "E")
  local duration = helper.clamp_int(params.durationMs, 500, 50)

  om.task.step(step_id, function()
    local ready = om.window.ensure_ready()
    om.task.watch("capture_backend", ready.capture_backend, "采集后端")
    om.task.watch("input_backend", ready.input_backend, "输入后端")
    om.task.log("info", string.format("窗口就绪：%dx%d（%s / %s）", ready.width, ready.height, ready.capture_backend, ready.input_backend))

    local frame <close> = om.window.capture()
    om.task.watch("frame_size", string.format("%dx%d", frame.width, frame.height), "画面尺寸")
    om.task.log("info", string.format("开始长按按键 %s（%d ms）", key, duration))
    om.input.hold_key(key, duration)
    om.task.log("info", string.format("按键 %s 已安全释放", key))
  end)

  return {
    success = true,
    message = string.format("长按 %s（%d ms）并已安全释放", key, duration),
  }
end

handlers["demo-unknown-risk"] = function(step_id, params)
  local reason = (type(params.reason) == "string" and params.reason ~= "") and params.reason or "模拟不可逆步骤中断"
  om.task.step_begin(step_id, "执行风险标记")
  om.task.watch("risk_state", "unknown", "风险状态")
  om.task.log("warn", "触发不可逆风险标记：" .. reason)
  om.task.mark_unknown(reason)
  return {
    success = false,
    retryable = true,
    message = reason,
  }
end

handlers["demo-resident"] = function(step_id, params)
  local settings = om.task.settings() or {}
  local interval = helper.clamp_int(params.intervalMs, helper.clamp_int(settings.sampleIntervalMs, 200, 50), 50)
  local ticks = 0

  om.task.step(step_id, function()
    om.task.log("info", string.format("常驻监控示例已启动（刷新间隔 %d ms）", interval))
    while not om.task.is_cancelled() do
      ticks = ticks + 1
      om.task.watch("resident_ticks", ticks, "常驻心跳")
      om.task.log("info", string.format("常驻心跳 #%d", ticks))
      om.task.sleep(interval)
    end
  end)

  return {
    success = true,
    message = string.format("常驻监控已停止（共 %d 次心跳）", ticks),
  }
end

local function run(task_id, config)
  local cfg = type(config) == "table" and config or (om.task.config() or {})
  if handlers[task_id] then
    return handlers[task_id](task_id, cfg)
  end

  local items = helper.normalize_tasks(task_id, cfg)
  if #items == 0 then
    error("任务表中没有可执行的示例任务")
  end

  local summaries = {}
  for _, item in ipairs(items) do
    om.task.check_cancelled()
    local fn = handlers[item.taskId]
    if not fn then
      error("未知示例任务：" .. tostring(item.taskId))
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
