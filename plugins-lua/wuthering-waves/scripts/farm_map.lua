-- 鸣潮大地图星标路线锄地（1:1 移植自 OK-WW FarmMapTask.py / BigMap）。

local base = require("base")
local Labels = require("labels")
local ui = require("ui")

local M = {}

local function mono_sec()
  return om.task.monotonic_ms() / 1000.0
end

local STUCK_KEYS = {
  { "SPACE", 20 },
  { "A", 2000 },
  { "D", 2000 },
  { "T", 20 },
}

local function box_center(b)
  return (b.x or 0) + (b.w or 0) * 0.5, (b.y or 0) + (b.h or 0) * 0.5
end

local function center_distance(a, b)
  local ax, ay = box_center(a)
  local bx, by = box_center(b)
  local dx = ax - bx
  local dy = ay - by
  return math.sqrt(dx * dx + dy * dy)
end

local function scale_box(b, factor)
  local cx, cy = box_center(b)
  local nw = b.w * factor
  local nh = b.h * factor
  local x = math.max(0.0, math.min(1.0, cx - nw * 0.5))
  local y = math.max(0.0, math.min(1.0, cy - nh * 0.5))
  return {
    x = x,
    y = y,
    w = math.max(0.001, math.min(1.0 - x, nw)),
    h = math.max(0.001, math.min(1.0 - y, nh)),
  }
end

--- 1:1 对应 OK-WW sort_stars 最近邻启发式排序（公开供离线测试验证）。
function M.sort_stars(points, start_point, max_distance)
  local unvisited = {}
  for _, p in ipairs(points or {}) do
    unvisited[#unvisited + 1] = p
  end
  local result = {}
  local cur = start_point
  max_distance = tonumber(max_distance) or 0
  while #unvisited > 0 do
    local best_idx, best_d = nil, 1e9
    for idx, p in ipairs(unvisited) do
      local d = center_distance(cur, p)
      if (max_distance == 0 or d <= max_distance) and d < best_d then
        best_d = d
        best_idx = idx
      end
    end
    if best_idx == nil then break end
    local next_pt = table.remove(unvisited, best_idx)
    result[#result + 1] = next_pt
    cur = next_pt
  end
  return result
end

local function load_combat()
  local ok, mod = pcall(require, "combat")
  if ok and type(mod) == "table" and type(mod.run_fight) == "function" then
    return mod
  end
  return nil
end

function M.run_farm_map(step_id, params)
  params = type(params) == "table" and params or {}
  local cfg = base.read_settings()
  local max_stars = base.clamp_int(params.maxStars, 200, 1, 500)
  local big_map_frame = nil

  om.task.step_begin(step_id, "星标路线大世界锄地")
  local ok, result = pcall(function()
    local ready = om.window.ensure_ready()
    base.require_input_ready(ready)
    local combat = load_combat()
    if combat == nil then
      error("战斗模块 combat.lua 不可用，无法执行星标路线锄地")
    end

    -- 1. 在大地图界面加载钻石起点与星标（对齐 BigMap.load_stars）
    om.input.click(0.94, 556 / 1080)
    om.task.sleep(1000)
    local cap <close> = om.window.capture()
    big_map_frame = cap:clone()

    local full = { x = 0.0, y = 0.0, w = 1.0, h = 1.0 }
    local ok_d, d_hits = pcall(om.vision.find_template, big_map_frame, Labels.big_map_diamond, {
      box = full,
      threshold = 0.7,
      max_results = 1,
    })
    if not ok_d or type(d_hits) ~= "table" or #d_hits == 0 then
      error("请先打开大地图并放置钻石标记（big_map_diamond）作为起点")
    end
    local diamond = d_hits[1]

    local ok_s, s_hits = pcall(om.vision.find_template, big_map_frame, Labels.big_map_star, {
      box = full,
      threshold = 0.7,
      max_results = 200,
    })
    local stars = M.sort_stars(ok_s and s_hits or {}, diamond, 0.2)
    table.insert(stars, 1, diamond)
    if #stars <= 2 then
      error("大地图路径至少需要 1 个钻石起点 + 2 个星标标记")
    end

    local minimap_box = ui.hud_box(Labels.box_minimap, big_map_frame) or om.asset.box(Labels.box_minimap)
    local my_box = scale_box(diamond, (minimap_box.w / math.max(0.001, diamond.w)) * 2.0)
    om.task.watch("map_stars", #stars, "剩余星标")
    om.task.log("info", string.format("已加载 %d 个星标点（含起点钻石）", #stars))

    om.input.key_press(cfg.back_key)
    om.task.wait_until(function()
      return base.in_team_and_world(ui.capture_and_inspect())
    end, { timeout_ms = 15000, interval_ms = 250, stable_frames = 2 })

    local function find_my_location(live_frame)
      local live_mini = ui.hud_box(Labels.box_minimap, live_frame) or minimap_box
      local ok_m, hits = pcall(om.vision.match_crop_in, big_map_frame, live_frame, live_mini, my_box, {
        threshold = 0.05,
        max_results = 1,
        circle_hole_ratio = 4.4,
      })
      if not ok_m or type(hits) ~= "table" or #hits == 0 then
        error("无法在大地图上定位当前小地图坐标（match_crop_in）")
      end
      my_box = scale_box(hits[1], 1.3)
      return hits[1]
    end

    local current_dir = nil
    local last_dist = -1
    local stuck_idx = 0
    local too_far = 0
    local reached = 0
    local dropped_total = 0

    local ok_loop, err_loop = pcall(function()
      while #stars > 0 and reached < max_stars do
        om.task.check_cancelled()
        om.input.click(0.5, 0.5, { button = "middle" })
        om.task.sleep(200)

        local lf <close> = om.window.capture()
        if combat.in_combat(lf) then
          if current_dir ~= nil then
            om.input.key_up(current_dir)
            current_dir = nil
          end
          om.task.sleep(2000)
          local t0 = mono_sec()
          combat.run_fight({ max_duration_ms = 120000, is_open_world = true })
          local duration = mono_sec() - t0
          for _ = 1, 5 do
            local picked, has_more = base.yolo_find_echo({
              use_color = false,
              turn = duration > 15.0,
              cfg = cfg,
            })
            if picked then dropped_total = dropped_total + 1 end
            om.task.sleep(500)
            if not picked or not has_more then break end
          end
        end

        local cur_f <close> = om.window.capture()
        local my_loc = find_my_location(cur_f)
        stars = M.sort_stars(stars, my_loc, 0)
        local target = stars[1]
        if target == nil then break end
        local dist = center_distance(my_loc, target)
        if dist <= 0.03 then
          table.remove(stars, 1)
          reached = reached + 1
          om.task.watch("map_stars", #stars, "剩余星标")
          om.task.log("info", string.format("已到达星标，剩余 %d 个", #stars))
        elseif dist >= 0.40 then
          too_far = too_far + 1
          if too_far >= 3 then
            error("距下一个星标过远，停止大地图锄地")
          end
        elseif math.abs(dist - last_dist) < 1e-4 then
          local sk = STUCK_KEYS[(stuck_idx % #STUCK_KEYS) + 1]
          stuck_idx = stuck_idx + 1
          om.input.hold_key(sk[1], sk[2])
          om.task.sleep(500)
        else
          last_dist = dist
          local mx, my = box_center(my_loc)
          local tx, ty = box_center(target)
          local deg = math.deg(math.atan(ty - my, tx - mx))
          if deg < 0 then deg = deg + 360 end
          local my_angle = base.rotate_arrow_and_find(cur_f)
          local turn = base.get_angle_between(my_angle, deg)
          local next_dir = "W"
          if turn > 45 then next_dir = "D"
          elseif turn < -45 then next_dir = "A" end
          if next_dir ~= current_dir then
            if current_dir ~= nil then om.input.key_up(current_dir) end
            current_dir = next_dir
            om.input.key_down(current_dir)
          end
          om.task.sleep(10)
        end
      end
    end)

    if current_dir ~= nil then
      pcall(om.input.key_up, current_dir)
    end
    if not ok_loop then error(err_loop) end
    return string.format("星标路线锄地完成：到达 %d 点，吸收声骸 %d 个", reached, dropped_total)
  end)

  if big_map_frame ~= nil then
    pcall(function() big_map_frame:close() end)
  end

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
