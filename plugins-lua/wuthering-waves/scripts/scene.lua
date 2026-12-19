-- 1:1 移植自 OK-WW src/scene/WWScene.py（帧级懒缓存容器）。

local M = {}

local function new_scene()
  local self = {
    _in_team = nil,
    _echo_enhance_btn = nil,
    _in_combat = nil,
    cd_refreshed = false,
    abyss_start_seen_at = nil,
    abyss_f_disappeared_at = nil,
    abyss_start_marker_box = nil,
  }

  function self:reset_abyss_start()
    self.abyss_start_seen_at = nil
    self.abyss_f_disappeared_at = nil
    self.abyss_start_marker_box = nil
  end

  function self:reset()
    self._in_team = nil
    self._echo_enhance_btn = nil
    self._in_combat = nil
    self.cd_refreshed = false
  end

  function self:in_combat()
    return self._in_combat
  end

  function self:set_in_combat()
    self._in_combat = true
    return true
  end

  function self:set_not_in_combat()
    self._in_combat = false
    return false
  end

  function self:in_team(fn)
    if self._in_team == nil then
      self._in_team = { fn() }
    end
    return table.unpack(self._in_team)
  end

  function self:echo_enhance_btn(fn)
    if self._echo_enhance_btn == nil then
      self._echo_enhance_btn = fn()
    end
    return self._echo_enhance_btn
  end

  return self
end

M.new = new_scene
M.default = new_scene()

return M
