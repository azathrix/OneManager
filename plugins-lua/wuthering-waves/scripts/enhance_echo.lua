-- 鸣潮批量强化声骸（1:1 移植自 OK-WW EnhanceEchoTask.py，修复 Bug #6 多词条组失败原因归因）。

local base = require("base")
local Labels = require("labels")
local ui = require("ui")

local M = {}

local function mono_sec()
  return om.task.monotonic_ms() / 1000.0
end

M.ALL_SUBSTATS = {
  "暴击伤害",
  "暴击",
  "攻击百分比",
  "生命百分比",
  "防御百分比",
  "攻击",
  "生命",
  "防御",
  "共鸣效率",
  "普攻伤害加成",
  "重击伤害加成",
  "共鸣解放伤害加成",
  "共鸣技能伤害加成",
}

local function parse_number(text)
  if type(text) ~= "string" then return 0.0 end
  local cleaned = text:gsub("％", "%%")
  local num = cleaned:match("([%d%.]+)")
  return tonumber(num) or 0.0
end

local function normalize_substat_name(raw, val_text)
  local p = tostring(raw or "")
  local is_pct = (val_text:find("%%", 1, false) ~= nil) or (val_text:find("％", 1, true) ~= nil)
  if p:find("暴击伤害", 1, true) then return "暴击伤害" end
  if p:find("暴击", 1, true) then return "暴击" end
  if p:find("攻击", 1, true) then return "攻击" .. (is_pct and "百分比" or "") end
  if p:find("生命", 1, true) then return "生命" .. (is_pct and "百分比" or "") end
  if p:find("防御", 1, true) then return "防御" .. (is_pct and "百分比" or "") end
  if p:find("效率", 1, true) then return "共鸣效率" end
  if p:find("普攻", 1, true) then return "普攻伤害加成" end
  if p:find("重击", 1, true) then return "重击伤害加成" end
  if p:find("解放", 1, true) then return "共鸣解放伤害加成" end
  if p:find("技能", 1, true) then return "共鸣技能伤害加成" end
  return p
end

local function set_of(list)
  local s = {}
  for _, v in ipairs(list or {}) do
    s[v] = true
  end
  return s
end

--- 纯函数：评估单个有效词条组失败原因；通过返回 nil, nil。
local function stat_group_failure(paired_stats, valid_stats_list, rules, recheck_first)
  local valid_set = set_of(valid_stats_list)
  local invalid_count = 0
  local total_count = #paired_stats
  local crit_rate_val = 0.0
  local crit_dmg_val = 0.0
  local has_crit_rate = false
  local has_crit_dmg = false
  local checked_first_crit = false
  local has_encountered_crit = false

  local must_double_crit = rules.mustHaveDoubleCrit ~= false
  local all_valid_before_crit = rules.allValidBeforeCrit ~= false
  local double_crit_min = tonumber(rules.doubleCritMin) or 13.8
  local first_crit_min = tonumber(rules.firstCritMin) or 6.9
  local min_valid_count = tonumber(rules.minValidCount) or 3
  local first_must_be_valid = rules.firstMustBeValid ~= false

  for index, pair in ipairs(paired_stats) do
    local p = normalize_substat_name(pair.name, pair.value)
    local v = parse_number(pair.value)
    local is_valid_prop = true
    local is_crit_stat = (p == "暴击" or p == "暴击伤害")

    if all_valid_before_crit and valid_set["暴击"] and valid_set["暴击伤害"] and not has_encountered_crit then
      if not is_crit_stat then
        if not valid_set[p] then
          return "双爆前含无效_" .. p, string.format("双爆出现前含无效词条 %s，丢弃", p)
        end
      else
        has_encountered_crit = true
      end
    end

    if is_valid_prop and not valid_set[p] then
      is_valid_prop = false
    end

    if p == "暴击" then
      has_crit_rate = true
      crit_rate_val = crit_rate_val + v
      if valid_set["暴击"] and not checked_first_crit then
        checked_first_crit = true
        if v < first_crit_min then
          return string.format("首条暴击不足_%.1f", v), string.format("首条暴击 %.1f < %.1f，丢弃", v, first_crit_min)
        end
      end
    elseif p == "暴击伤害" then
      has_crit_dmg = true
      crit_dmg_val = crit_dmg_val + v
      if valid_set["暴击伤害"] and not checked_first_crit then
        checked_first_crit = true
        if (v / 2.0) < first_crit_min then
          return string.format("首条爆伤不足_%.1f", v), string.format("首条爆伤 %.1f/2 < %.1f，丢弃", v, first_crit_min)
        end
      end
    end

    if not is_valid_prop then
      if recheck_first and index == 1 and first_must_be_valid then
        return "首条无效", "第一条副词条无效，丢弃"
      end
      invalid_count = invalid_count + 1
    end
  end

  if must_double_crit then
    local missing_crit = (has_crit_rate and 0 or 1) + (has_crit_dmg and 0 or 1)
    local remaining_slots = 5 - total_count
    if remaining_slots < missing_crit then
      return string.format("无法凑齐双爆_缺%d", missing_crit),
        string.format("无法凑齐双爆（缺 %d，剩 %d 孔位），丢弃", missing_crit, remaining_slots)
    end
  end

  if has_crit_rate and has_crit_dmg then
    local total_score = crit_rate_val + (crit_dmg_val / 2.0)
    if total_score < double_crit_min then
      return string.format("双爆总计不足_%.1f", total_score),
        string.format("双爆总分 %.1f < %.1f，丢弃", total_score, double_crit_min)
    end
  end

  if total_count == 1 and first_must_be_valid and invalid_count == 1 then
    return "首条无效", "第一条副词条无效，丢弃"
  end

  local valid_count = total_count - invalid_count
  local remaining_slots = 5 - total_count
  if (valid_count + remaining_slots) < min_valid_count then
    return string.format("有效词条不足_上限%d", valid_count + remaining_slots),
      string.format("有效词条上限 %d < %d，丢弃", valid_count + remaining_slots, min_valid_count)
  end

  return nil, nil
end

--- 检查声骸副词条是否满足主组或备选组规则（修复 OK-WW Bug #6：显式记录并合并各组失败原因）。
function M.check_echo_stats(properties, values, rules)
  rules = type(rules) == "table" and rules or {}
  local alternate = type(rules.alternateSubstats) == "table" and rules.alternateSubstats or {}
  local use_alt = #alternate > 0
  local props = {}
  for _, p in ipairs(properties or {}) do props[#props + 1] = p end
  if use_alt then
    table.sort(props, function(a, b) return (a.y or 0) < (b.y or 0) end)
  end

  local unmatched = {}
  for _, v in ipairs(values or {}) do unmatched[#unmatched + 1] = v end
  local paired = {}
  for _, prop in ipairs(props) do
    local best_idx, best_dy = nil, 1e9
    for idx, v in ipairs(unmatched) do
      local dy = math.abs((prop.y or 0) - (v.y or 0))
      if dy < best_dy then
        best_dy = dy
        best_idx = idx
      end
    end
    local val_text = "0"
    if best_idx ~= nil then
      val_text = tostring(unmatched[best_idx].text or "0")
      table.remove(unmatched, best_idx)
    end
    paired[#paired + 1] = { name = tostring(prop.text or ""), value = val_text }
  end

  local groups = { rules.validSubstats or { "暴击", "暴击伤害", "攻击百分比" } }
  if use_alt then
    groups[#groups + 1] = alternate
  end

  local reasons = {}
  local messages = {}
  for idx, group in ipairs(groups) do
    local code, msg = stat_group_failure(paired, group, rules, use_alt)
    if code == nil then
      return true, nil, nil
    end
    reasons[#reasons + 1] = (idx == 1 and "" or "备选:") .. code
    messages[#messages + 1] = (idx == 1 and "主组:" or "备选组:") .. msg
  end
  return false, table.concat(reasons, "|"), table.concat(messages, "；")
end

local function find_echo_enhance(frame)
  local lines = om.vision.ocr(frame, { box = { x = 0.82, y = 0.86, w = 0.15, h = 0.10 } })
  return ui.find_text(lines, { "培养" }, false)
end

local function is_0_level(frame)
  local lines = om.vision.ocr(frame, { box = { x = 0.65, y = 0.35, w = 0.35, h = 0.22 } })
  return ui.has_any_text(lines, { "声骸技能", "聲骸技能" }, false)
end

local function select_0_level_echo()
  om.input.click(0.13, 0.21)
  om.task.sleep(500)
  local f1 <close> = om.window.capture()
  if is_0_level(f1) then return true end
  for _ = 1, 2 do
    om.input.click(0.35, 0.917)
    om.task.sleep(500)
  end
  om.input.click(0.13, 0.21)
  om.task.sleep(500)
  local f2 <close> = om.window.capture()
  return is_0_level(f2)
end

local function wait_back_to_bag()
  local start = mono_sec()
  while (mono_sec() - start) < 10.0 do
    om.task.check_cancelled()
    local f <close> = om.window.capture()
    if find_echo_enhance(f) ~= nil then
      om.task.sleep(100)
      return true
    end
    om.input.key_press("ESC")
    om.task.sleep(200)
  end
  return false
end

local function union_box(feat_a, feat_b)
  local a = om.asset.feature(feat_a).box
  local b = om.asset.feature(feat_b).box
  local x1 = math.min(a.x, b.x)
  local y1 = math.min(a.y, b.y)
  local x2 = math.max(a.x + a.w, b.x + b.w)
  local y2 = math.max(a.y + a.h, b.y + b.h)
  local pad_x = (x2 - x1) * 0.025
  local pad_y = (y2 - y1) * 0.025
  return {
    x = math.max(0.0, x1 - pad_x),
    y = math.max(0.0, y1 - pad_y),
    w = math.min(1.0 - math.max(0.0, x1 - pad_x), (x2 - x1) + pad_x * 2),
    h = math.min(1.0 - math.max(0.0, y1 - pad_y), (y2 - y1) + pad_y * 2),
  }
end

local function toggle_state_and_esc(done_tpl, pending_tpl, key, fail_msg)
  local box = union_box(done_tpl, pending_tpl)
  local start = mono_sec()
  local ok_state = false
  while (mono_sec() - start) < 5.0 do
    om.task.check_cancelled()
    local f <close> = om.window.capture()
    local ok_m, hits = pcall(om.vision.find_template, f, { done_tpl, pending_tpl }, {
      box = box,
      threshold = 0.7,
      max_results = 1,
    })
    if not ok_m or type(hits) ~= "table" or #hits == 0 then
      error(fail_msg)
    end
    if hits[1].name == pending_tpl then
      om.input.key_press(key)
      om.task.sleep(1000)
    else
      ok_state = true
      break
    end
  end
  if not ok_state then
    error(fail_msg)
  end
end

function M.run_enhance_echo(step_id, params)
  params = type(params) == "table" and params or {}
  local pause_after_success = params.pauseAfterSuccess ~= false
  local success_count = 0
  local fail_count = 0

  om.task.step_begin(step_id, "批量强化并调谐声骸")
  local ok, err = pcall(function()
    local ready = om.window.ensure_ready()
    base.require_input_ready(ready)
    om.task.watch("enhance_success", 0, "强化成功")
    om.task.watch("enhance_failed", 0, "强化丢弃")

    while true do
      om.task.check_cancelled()
      local f0 <close> = om.window.capture()
      local enhance = find_echo_enhance(f0)
      if enhance == nil then
        error("请先打开背包声骸页并筛选好待强化声骸后再启动本任务")
      end
      if not select_0_level_echo() then
        local msg = string.format("没有更多可强化 0 级声骸（成功=%d，丢弃=%d）", success_count, fail_count)
        om.notify("info", "批量强化声骸", msg)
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

      while true do
        om.task.check_cancelled()
        local mat_start = mono_sec()
        local have_add_mat = false
        while (mono_sec() - mat_start) < 5.0 do
          local mf <close> = om.window.capture()
          local lines = om.vision.ocr(mf, { box = { x = 0.09, y = 0.60, w = 0.29, h = 0.26 } })
          local add_mat = ui.find_text(lines, { "阶段放入", "階段放入" }, false)
          if add_mat ~= nil then
            have_add_mat = true
            om.input.click_box(add_mat)
            om.task.sleep(300)
          elseif have_add_mat then
            break
          end
        end
        if not have_add_mat then
          error("请在声骸强化设置中开启「阶段放入」")
        end

        local ok_tune, tune_btn = om.task.wait_until(function()
          local tf <close> = om.window.capture()
          local lines = om.vision.ocr(tf, { box = { x = 0.10, y = 0.88, w = 0.19, h = 0.08 } })
          return ui.find_text(lines, { "强化并调谐", "強化並調諧" }, false) or false
        end, { timeout_ms = 5000, interval_ms = 150, stable_frames = 1 })
        if not ok_tune or type(tune_btn) ~= "table" then
          error("未找到「强化并调谐」，请在强化设置中开启同步调谐")
        end
        om.input.click_box(tune_btn)
        om.task.sleep(1500)

        while true do
          local ok_h, handle = om.task.wait_until(function()
            local hf <close> = om.window.capture()
            local lines = om.vision.ocr(hf, { box = { x = 0.24, y = 0.18, w = 0.51, h = 0.80 } })
            local hit = ui.find_text(lines, { "不再提示", "调谐成功", "調諧成功", "点击任意位置", "點擊任意位置" }, false)
            return hit or false
          end, { timeout_ms = 2000, interval_ms = 150, stable_frames = 1 })
          if not ok_h or type(handle) ~= "table" then break end
          local txt = ui.compact(handle.text)
          if txt:find("不再提示", 1, true) then
            ui.click_skip_dialog_confirm()
          elseif txt:find("点击任", 1, true) or txt:find("點擊任", 1, true) or txt:find("调谐成功", 1, true) or txt:find("調諧成功", 1, true) then
            om.input.click_box(handle)
            om.task.sleep(1000)
          else
            om.task.sleep(500)
          end
        end

        om.task.sleep(100)
        local sf <close> = om.window.capture()
        local texts = om.vision.ocr(sf, { box = { x = 0.09, y = 0.30, w = 0.31, h = 0.23 } })
        local props, vals = {}, {}
        for _, line in ipairs(texts or {}) do
          local c = ui.compact(line.text)
          if c:match("^[%d%.%%％]+$") then
            vals[#vals + 1] = line
          elseif not c:find("辅音", 1, true) and #c >= 4 then
            props[#props + 1] = line
          end
        end

        local passed, reason_code, reason_msg = M.check_echo_stats(props, vals, params)
        if not passed then
          fail_count = fail_count + 1
          om.task.watch("enhance_failed", fail_count, "强化丢弃")
          om.task.log("info", string.format("丢弃声骸（%s）：%s", tostring(reason_code), tostring(reason_msg)))
          toggle_state_and_esc(Labels.echo_dropped, Labels.echo_not_dropped, "Z", "无法确认声骸弃置状态或弃置失败")
          wait_back_to_bag()
          break
        end

        if #props >= 5 then
          success_count = success_count + 1
          om.task.watch("enhance_success", success_count, "强化成功")
          toggle_state_and_esc(Labels.echo_locked, Labels.echo_not_locked, "C", "无法确认声骸锁定状态或锁定失败")
          om.task.log("info", "声骸强化合格并已锁定")
          if pause_after_success then
            om.notify("info", "批量强化声骸", "已强化出合格声骸并锁定，任务已暂停等待查看")
            om.task.pause()
          end
          wait_back_to_bag()
          break
        end
      end
    end
  end)

  if not ok then
    if om.error_kind(err) == "cancelled" then
      om.task.step_end(step_id, "cancelled", "任务已取消")
      error(err)
    end
    om.task.step_end(step_id, "failed", tostring(err))
    error(err)
  end

  om.task.step_end(step_id, "success", tostring(err))
  return { success = true, message = tostring(err) }
end

return M
