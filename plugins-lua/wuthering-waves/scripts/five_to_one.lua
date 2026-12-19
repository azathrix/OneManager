-- 鸣潮数据坞五合一（1:1 移植自 OK-WW FiveToOneTask.py：17 套装 × 13 主属性）。

local base = require("base")
local Labels = require("labels")
local ui = require("ui")

local M = {}

M.SETS = {
  "凝夜白霜",
  "熔山裂谷",
  "彻空冥雷",
  "啸谷长风",
  "浮星祛暗",
  "沉日劫明",
  "隐世回光",
  "轻云出月",
  "不绝余音",
  "凌冽决断之心",
  "此间永驻之光",
  "幽夜隐匿之帷",
  "高天共奏之曲",
  "无惧浪涛之勇",
  "流云逝尽之空",
  "愿戴荣光之旅",
  "奔狼燎原之焰",
}

M.MAIN_STATS = {
  "攻击力百分比",
  "生命值百分比",
  "防御力百分比",
  "暴击率",
  "暴击伤害",
  "共鸣效率",
  "冷凝伤害加成",
  "热熔伤害加成",
  "导电伤害加成",
  "气动伤害加成",
  "衍射伤害加成",
  "湮灭伤害加成",
  "治疗效果加成",
}

M.BLACK_LIST = { "主属性生命值", "主属性攻击力", "主属性防御力" }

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

local function all_stat_patterns()
  local pats = {}
  for _, st in ipairs(M.MAIN_STATS) do
    pats[#pats + 1] = "主属性" .. st
  end
  for _, blk in ipairs(M.BLACK_LIST) do
    pats[#pats + 1] = blk
  end
  return pats
end

--- 纯函数：计算单个套装在 step 1/2 时需要勾选融合的主属性（供离线回归测试）。
function M.plan_set_selection(choice_names, keeps, step)
  keeps = type(keeps) == "table" and keeps or {}
  local has_atk_pct = false
  for _, k in ipairs(keeps) do
    if k == "攻击力百分比" then
      has_atk_pct = true
      break
    end
  end
  if #keeps == #M.MAIN_STATS then
    return {}, "keep_all"
  end
  if step == 2 and not has_atk_pct then
    return {}, "skip_step2_no_atk"
  end
  local selected = {}
  for _, raw in ipairs(choice_names or {}) do
    local name = apply_text_fixes(raw)
    if step == 1 then
      local in_blacklist = false
      for _, blk in ipairs(M.BLACK_LIST) do
        if name:find(blk, 1, true) and not name:find("百分比", 1, true) then
          in_blacklist = true
          break
        end
      end
      if not in_blacklist then
        local in_keep = false
        for _, keep in ipairs(keeps) do
          if name:find(keep, 1, true) then
            in_keep = true
            break
          end
        end
        if not in_keep then
          selected[#selected + 1] = name
        end
      end
    elseif name:find("攻击力百分比", 1, true) then
      selected[#selected + 1] = name
      break
    end
  end
  return selected, "ok"
end

local function parse_keep_config(params)
  if type(params.keepConfig) == "table" then
    return params.keepConfig
  end
  local cfg = {}
  for _, set_name in ipairs(M.SETS) do
    if type(params[set_name]) == "table" then
      cfg[set_name] = params[set_name]
    else
      cfg[set_name] = {}
    end
  end
  return cfg
end

local function merge_set(name_box, set_name, keeps, step, state)
  if #keeps == #M.MAIN_STATS then
    om.task.log("info", set_name .. " 保留全部 13 种主属性，跳过")
    return 0
  end
  local has_atk_pct = false
  for _, k in ipairs(keeps) do
    if k == "攻击力百分比" then has_atk_pct = true; break end
  end
  if step == 2 and not has_atk_pct then
    return 0
  end

  om.input.click(0.04, 0.91)
  om.task.sleep(300)
  if step == 1 then
    om.input.click(0.62, 0.82)
    om.task.sleep(10)
  end
  om.input.click(0.20, 0.71) -- 1C
  om.task.sleep(10)
  om.input.click(0.47, 0.71) -- 3C
  om.task.sleep(10)
  if step == 1 then
    om.input.click(0.71, 0.71) -- 4C
    om.task.sleep(10)
    om.input.click(0.895, 0.55)
    om.task.sleep(500)
    local ok_s, s_btn = om.task.wait_until(function()
      local f <close> = om.window.capture()
      for _, ln in ipairs(om.vision.ocr(f, { box = name_box }) or {}) do
        if apply_text_fixes(ln.text):find(set_name, 1, true) then
          return ln
        end
      end
      return false
    end, { timeout_ms = 5000, interval_ms = 200, stable_frames = 1 })
    if not ok_s or type(s_btn) ~= "table" then
      error("未能定位套装：" .. set_name)
    end
    om.input.click_box(s_btn)
    om.task.sleep(200)
    local ok_chk = om.task.wait_until(function()
      local f <close> = om.window.capture()
      local ok_m, hits = pcall(om.vision.find_template, f, Labels.merge_echo_check, {
        box = name_box,
        max_results = 1,
      })
      return ok_m and type(hits) == "table" and #hits > 0
    end, { timeout_ms = 5000, interval_ms = 200, stable_frames = 1 })
    if not ok_chk then
      error("未能确认套装勾选标记（merge_echo_check）：" .. set_name)
    end
  end

  om.input.click(0.895, 0.74)
  om.task.sleep(500)
  local pats = all_stat_patterns()
  local cf <close> = om.window.capture()
  local raw_lines = om.vision.ocr(cf, { box = name_box }) or {}
  local choices = {}
  local names = {}
  for _, ln in ipairs(raw_lines) do
    local fixed = apply_text_fixes(ln.text)
    if ui.has_any_text({ { text = fixed } }, pats, false) then
      choices[#choices + 1] = { line = ln, name = fixed }
      names[#names + 1] = fixed
    end
  end
  if step == 1 and #choices ~= 16 then
    error(string.format("主属性列表识别数量异常（预期 16，实际 %d），停止以防误融合", #choices))
  end

  local picked_names = M.plan_set_selection(names, keeps, step)
  local picked_set = {}
  for _, n in ipairs(picked_names) do picked_set[n] = true end
  for _, item in ipairs(choices) do
    if picked_set[item.name] then
      om.input.click_box(item.line)
      om.task.sleep(10)
      picked_set[item.name] = nil
    end
  end

  om.input.click(0.81, 0.84)
  om.task.sleep(500)
  local merged = 0
  while true do
    om.task.check_cancelled()
    om.input.click(0.26, 0.91) -- 全选
    om.task.sleep(500)
    om.input.click(0.78, 0.90) -- 融合
    om.task.sleep(1000)
    if not state.claim_handled then
      local f1 <close> = om.window.capture()
      local br_lines = om.vision.ocr(f1, { box = { x = 0.50, y = 0.50, w = 0.50, h = 0.50 } })
      local confirm = ui.find_text(br_lines, { "确认" }, true)
      if confirm ~= nil then
        om.input.click(0.49, 0.55)
        om.task.sleep(100)
        om.input.click_box(confirm)
        om.task.sleep(500)
        state.claim_handled = true
      end
    end
    local f2 <close> = om.window.capture()
    local br2 = om.vision.ocr(f2, { box = { x = 0.50, y = 0.50, w = 0.50, h = 0.50 } })
    if ui.has_any_text(br2, { "批量融合" }, false) then
      om.input.click(0.26, 0.91)
      om.task.sleep(500)
      om.task.log("info", set_name .. " 可融合声骸不足 5 个，结束该步骤")
      break
    end
    local ok_got = om.task.wait_until(function()
      local f <close> = om.window.capture()
      local top = om.vision.ocr(f, { box = { x = 0.0, y = 0.0, w = 1.0, h = 0.35 } })
      return ui.has_any_text(top, { "获得声骸" }, false)
    end, { timeout_ms = 8000, interval_ms = 250, stable_frames = 1 })
    if not ok_got then
      error("五合一点击融合后未能核实「获得声骸」回执，已停止")
    end
    om.input.click(0.53, 0.05)
    om.task.sleep(500)
    om.input.click(0.68, 0.91)
    om.task.sleep(500)
    merged = merged + 1
  end
  return merged
end

function M.run_five_to_one(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local keep_cfg = parse_keep_config(params)
  local state = { claim_handled = false }
  local total_batches = 0

  om.task.step_begin(step_id, "数据坞五合一融合")
  local ok, err = pcall(function()
    local ready = om.window.ensure_ready()
    base.require_input_ready(ready)
    base.ensure_main({ esc = true }, cfg)
    om.task.sleep(100)
    om.input.key_press(cfg.back_key)
    om.task.sleep(1000)

    local ok_db, db_btn = om.task.wait_until(function()
      local f <close> = om.window.capture()
      local right = om.vision.ocr(f, { box = { x = 0.50, y = 0.0, w = 0.50, h = 1.0 } })
      return ui.find_text(right, { "数据坞" }, false) or false
    end, { timeout_ms = 5000, interval_ms = 200, stable_frames = 1 })
    if not ok_db or type(db_btn) ~= "table" then
      error("终端菜单未找到「数据坞」")
    end
    om.input.click_box(db_btn)

    local ok_top = om.task.wait_until(function()
      local f <close> = om.window.capture()
      local tl = om.vision.ocr(f, { box = { x = 0.0, y = 0.0, w = 0.40, h = 0.25 } })
      return ui.has_any_text(tl, { "数据坞" }, false)
    end, { timeout_ms = 5000, interval_ms = 200, stable_frames = 1 })
    if not ok_top then
      error("未能确认进入数据坞页面")
    end

    om.input.click(0.04, 0.56)
    om.task.sleep(500)
    local ok_bm, bm_btn = om.task.wait_until(function()
      local f <close> = om.window.capture()
      local br = om.vision.ocr(f, { box = { x = 0.50, y = 0.50, w = 0.50, h = 0.50 } })
      return ui.find_text(br, { "批量融合" }, false) or false
    end, { timeout_ms = 5000, interval_ms = 200, stable_frames = 1 })
    if not ok_bm or type(bm_btn) ~= "table" then
      error("未找到「批量融合」按钮")
    end
    om.input.click_box(bm_btn)
    om.task.sleep(1000)

    local name_box = { x = 0.11, y = 0.19, w = 0.76, h = 0.56 }
    for _, set_name in ipairs(M.SETS) do
      local keeps = keep_cfg[set_name] or {}
      total_batches = total_batches + merge_set(name_box, set_name, keeps, 1, state)
      total_batches = total_batches + merge_set(name_box, set_name, keeps, 2, state)
      om.task.watch("five_to_one_batches", total_batches, "五合一融合批数")
    end
    return string.format("数据坞五合一融合完成：共融合 %d 批", total_batches)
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
