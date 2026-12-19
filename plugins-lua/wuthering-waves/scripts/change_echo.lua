-- 鸣潮批量修改声骸主属性（1:1 移植自 OK-WW ChangeEchoTask.py，修复 Bug #5 未初始化失败计数）。

local base = require("base")
local ui = require("ui")

local M = {}

local function mono_sec()
  return om.task.monotonic_ms() / 1000.0
end

M.MAIN_STAT_OPTIONS = {
  "攻击",
  "暴击伤害",
  "暴击",
  "生命",
  "防御",
  "共鸣效率",
  "冷凝伤害加成",
  "热熔伤害加成",
  "导电伤害加成",
  "气动伤害加成",
  "衍射伤害加成",
  "湮灭伤害加成",
}

local TEXT_FIXES = {
  { from = "凝夜自霜", to = "凝夜白霜" },
  { from = "主属性灭伤害加成", to = "主属性湮灭伤害加成" },
  { from = "灭伤害加成", to = "主属性湮灭伤害加成" },
  { from = "主属性行射伤害加成", to = "主属性衍射伤害加成" },
}

local function apply_text_fixes(text)
  local s = tostring(text or "")
  for _, rule in ipairs(TEXT_FIXES) do
    s = s:gsub(rule.from, rule.to)
  end
  return s
end

local function find_echo_enhance(frame)
  local lines = om.vision.ocr(frame, { box = { x = 0.82, y = 0.86, w = 0.15, h = 0.10 } })
  return ui.find_text(lines, { "培养" }, false)
end

local function is_0_level(frame)
  local lines = om.vision.ocr(frame, { box = { x = 0.66, y = 0.48, w = 0.11, h = 0.08 } })
  return ui.has_any_text(lines, { "声骸技能" }, false)
end

local function esc_to_bag()
  local start = mono_sec()
  while (mono_sec() - start) < 5.0 do
    om.task.check_cancelled()
    local f <close> = om.window.capture()
    if find_echo_enhance(f) ~= nil then
      om.task.sleep(100)
      return true
    end
    om.input.key_press("ESC")
    om.task.sleep(1000)
  end
  return false
end

function M.run_change_echo(step_id, params)
  params = type(params) == "table" and params or {}
  local target_main = type(params.targetMainStat) == "string" and params.targetMainStat or "攻击"
  -- 修复 OK-WW Bug #5：同时显式初始化成功与失败计数，避免 nil + number 崩溃。
  local success_count = 0
  local fail_count = 0

  om.task.step_begin(step_id, "批量修改声骸主属性")
  local ok, result = pcall(function()
    local ready = om.window.ensure_ready()
    base.require_input_ready(ready)
    om.task.watch("change_success", success_count, "成功声骸数量")
    om.task.watch("change_failed", fail_count, "失败声骸数量")

    while true do
      om.task.check_cancelled()
      local f0 <close> = om.window.capture()
      local enhance = find_echo_enhance(f0)
      if enhance == nil then
        error("请先打开背包声骸页并筛选需要修改的 0 级声骸后再启动")
      end
      if not is_0_level(f0) then
        local total = success_count + fail_count
        local msg = string.format("没有更多待修改 0 级声骸（处理=%d，成功=%d，失败=%d）", total, success_count, fail_count)
        om.notify("info", "修改声骸主属性", msg)
        return msg
      end

      local enter_start = mono_sec()
      while (mono_sec() - enter_start) < 5.0 do
        if enhance ~= nil then
          om.input.click_box(enhance)
          om.task.sleep(500)
        end
        local ef <close> = om.window.capture()
        enhance = find_echo_enhance(ef)
        if enhance == nil then break end
      end

      local ok_enh = om.task.wait_until(function()
        local f <close> = om.window.capture()
        return ui.has_any_text(om.vision.ocr(f), { "声骸强化" }, false)
      end, { timeout_ms = 5000, interval_ms = 200, stable_frames = 1 })
      if not ok_enh then
        error("未能进入声骸强化界面")
      end
      om.task.sleep(500)

      local cur_f <close> = om.window.capture()
      local current_main = om.vision.ocr(cur_f, { box = { x = 0.09, y = 0.20, w = 0.06, h = 0.06 } })
      if type(current_main) ~= "table" or #current_main == 0 then
        error("未能识别当前声骸主属性")
      end
      if apply_text_fixes(current_main[1].text):find(target_main, 1, true) then
        error("当前声骸主属性已与目标属性一致，请检查背包筛选条件")
      end

      om.input.click(0.04, 0.41)
      local ok_main = om.task.wait_until(function()
        local f <close> = om.window.capture()
        return ui.has_any_text(om.vision.ocr(f), { "主音属性" }, false)
      end, { timeout_ms = 5000, interval_ms = 200, stable_frames = 1 })
      if not ok_main then
        error("未能打开主音属性重构页")
      end
      om.task.sleep(800)
      om.input.click(0.52, 0.71)

      local ok_t, target_btn = om.task.wait_until(function()
        local f <close> = om.window.capture()
        for _, ln in ipairs(om.vision.ocr(f) or {}) do
          local fixed = apply_text_fixes(ln.text)
          if fixed:find(target_main, 1, true) then
            return ln
          end
        end
        return false
      end, { timeout_ms = 5000, interval_ms = 200, stable_frames = 1 })
      if not ok_t or type(target_btn) ~= "table" then
        error("未能定位目标主属性：" .. target_main)
      end
      om.task.sleep(100)
      om.input.click_box(target_btn)
      om.task.sleep(500)

      local ok_cf, cf_btn = om.task.wait_until(function()
        local f <close> = om.window.capture()
        return ui.find_text(om.vision.ocr(f), { "确认" }, true) or false
      end, { timeout_ms = 5000, interval_ms = 200, stable_frames = 1 })
      if not ok_cf or type(cf_btn) ~= "table" then
        error("未能找到属性选择确认按钮")
      end
      om.input.click_box(cf_btn)
      om.task.sleep(2000)

      local ok_rc, rc_btn = om.task.wait_until(function()
        local f <close> = om.window.capture()
        local lines = om.vision.ocr(f, { box = { x = 0.37, y = 0.82, w = 0.27, h = 0.17 } })
        return ui.find_text(lines, { "数据重构" }, false) or false
      end, { timeout_ms = 5000, interval_ms = 200, stable_frames = 1 })
      if not ok_rc or type(rc_btn) ~= "table" then
        error("未能找到「数据重构」按钮")
      end
      om.input.click_box(rc_btn)
      om.task.sleep(500)

      local ok_got = om.task.wait_until(function()
        local f <close> = om.window.capture()
        return ui.has_any_text(om.vision.ocr(f), { "获得声骸" }, false)
      end, { timeout_ms = 8000, interval_ms = 250, stable_frames = 1 })
      if not ok_got then
        fail_count = fail_count + 1
        om.task.watch("change_failed", fail_count, "失败声骸数量")
        error("已点击数据重构但未能核实「获得声骸」回执，为防重复消耗已停止")
      end

      esc_to_bag()
      success_count = success_count + 1
      om.task.watch("change_success", success_count, "成功声骸数量")
    end
  end)

  if not ok then
    if om.error_kind(result) == "cancelled" then
      om.task.step_end(step_id, "cancelled", "任务已取消")
      error(result)
    end
    om.task.step_end(step_id, "failed", tostring(result))
    error(result)
  end

  om.task.step_end(step_id, "success", tostring(result))
  return { success = true, message = tostring(result) }
end

return M
