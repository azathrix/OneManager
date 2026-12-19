-- 鸣潮只读性能与战斗状态诊断（1:1 移植自 OK-WW DiagnosisTask.py）。

local base = require("base")
local combat = require("combat")
local ui = require("ui")

local M = {}

local function mono_sec()
  return om.task.monotonic_ms() / 1000.0
end

function M.run_diagnosis(step_id, params)
  params = type(params) == "table" and params or {}
  local max_frames = base.clamp_int(params.maxFrames, 10, 1, 10000)
  local cfg = base.read_settings()

  om.task.step_begin(step_id, "执行只读诊断采样")
  local ok, result = pcall(function()
    local ready = om.window.ensure_ready()
    local st = combat.new_state(cfg, { stateful = true })
    local capture_cost = 0.0
    local ocr_cost = 0.0
    local frames = 0
    local last_char = "None"
    local last_res = string.format("%dx%d", ready.width, ready.height)

    for _ = 1, max_frames do
      om.task.check_cancelled()
      local t0 = mono_sec()
      local frame <close> = om.window.capture()
      capture_cost = capture_cost + (mono_sec() - t0)
      frames = frames + 1
      last_res = string.format("%dx%d", frame.width, frame.height)

      local in_team, cur_slot = ui.is_in_team(frame)
      if not in_team then
        last_char = "None"
        om.task.watch("diag_char", "None", "当前角色")
      else
        local loaded = combat.load_chars(st, frame, nil)
        local ch = loaded[cur_slot or 1]
        if ch ~= nil then
          last_char = tostring(ch.id)
          local t1 = mono_sec()
          combat.refresh_cd(st, frame, cur_slot or 1)
          ocr_cost = ocr_cost + (mono_sec() - t1)

          local con = combat.measure_con_arc(st, frame, ch)
          om.task.watch("diag_char", last_char, "当前角色")
          om.task.watch("diag_res_cd", combat.get_cd(st, frame, "box_cd_resonance", cur_slot or 1), "共鸣技能 CD")
          om.task.watch("diag_echo_cd", combat.get_cd(st, frame, "box_cd_echo", cur_slot or 1), "声骸 CD")
          om.task.watch("diag_lib_cd", combat.get_cd(st, frame, "box_cd_liberation", cur_slot or 1), "共鸣解放 CD")
          om.task.watch("diag_concerto", con, "协奏进度")
        end
      end

      local fps = frames / math.max(capture_cost, 0.001)
      om.task.watch("diag_frames", frames, "采样帧数")
      om.task.watch("diag_fps", math.floor(fps * 100 + 0.5) / 100, "采集帧率")
      om.task.watch("diag_ocr_ms", math.floor((ocr_cost / frames) * 100000 + 0.5) / 100, "OCR 耗时(ms)")
      om.task.watch("diag_resolution", last_res, "游戏分辨率")
    end

    return string.format("诊断完成：%d 帧，分辨率 %s，当前角色 %s", frames, last_res, last_char)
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
