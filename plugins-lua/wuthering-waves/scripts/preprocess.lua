-- OK-WW 图像预处理规格与通用颜色区间常量（对齐 om-engine ImagePreprocess schema）。

local M = {}

-- 对齐 BaseWWTask.py:1395-1490
M.CONVERT_BW = {
  kind = "channelRangeBw",
  range = { { 244, 255 }, { 244, 255 }, { 244, 255 } },
  invert = false,
}

M.CONVERT_DIALOG_ICON = {
  kind = "channelRangeBw",
  range = { { 210, 255 }, { 210, 255 }, { 210, 255 } },
  invert = false,
}

-- 对齐 cv2.threshold(gray, threshold, 255, cv2.THRESH_BINARY)（严格 > threshold）
M.BINARIZE_244 = {
  kind = "binaryThreshold",
  threshold = 244,
  invert = false,
}

M.BINARIZE_220 = {
  kind = "binaryThreshold",
  threshold = 220,
  invert = false,
}

function M.binarize(threshold, invert)
  return {
    kind = "binaryThreshold",
    threshold = threshold or 244,
    invert = invert == true,
  }
end

-- 对齐 isolate_white_text_to_black: cv2.inRange(img, [0,0,0], [240,240,240]) -> 白底黑字
M.ISOLATE_WHITE_TEXT_TO_BLACK = {
  kind = "channelRangeBw",
  range = { { 0, 240 }, { 0, 240 }, { 0, 240 } },
  invert = false,
}

-- 对齐 isolate_dim_text_to_black: cv2.inRange(img, [0,0,0], [120,120,120]) -> 无上限白底黑字
M.ISOLATE_DIM_TEXT_TO_BLACK = {
  kind = "channelRangeBw",
  range = { { 0, 120 }, { 0, 120 }, { 0, 120 } },
  invert = false,
}

-- 对齐 isolate_gua_strokes: min(R,G,B) + 9x9 椭圆核 Top-Hat
M.ISOLATE_GUA_STROKES = {
  kind = "channelMinTophat",
  kernel_size = 9,
  invert = false,
}

-- 通用颜色阈值表（RGB 闭区间，对齐 OK-WW src/__init__.py / BaseWWTask.py / CombatCheck.py）
M.F_WHITE_COLOR = { r = { 235, 255 }, g = { 235, 255 }, b = { 235, 255 } }
M.TEXT_WHITE_COLOR = { r = { 244, 255 }, g = { 244, 255 }, b = { 244, 255 } }
M.FORTE_WHITE_COLOR = { r = { 244, 255 }, g = { 246, 255 }, b = { 250, 255 } }
M.BOOK_BAR_COLOR = { r = { 190, 255 }, g = { 190, 255 }, b = { 190, 255 } }
M.ECHO_COLOR = { r = { 200, 255 }, g = { 150, 220 }, b = { 130, 170 } }
M.ENEMY_HEALTH_COLOR_RED = { r = { 174, 225 }, g = { 55, 85 }, b = { 55, 76 } }
M.BOSS_HEALTH_COLOR = { r = { 245, 255 }, g = { 30, 185 }, b = { 4, 75 } }
M.BOSS_WHITE_TEXT_COLOR = { r = { 200, 255 }, g = { 200, 255 }, b = { 200, 255 } }
M.BOSS_ORANGE_TEXT_COLOR = { r = { 218, 218 }, g = { 178, 178 }, b = { 68, 68 } }
M.BOSS_RED_TEXT_COLOR = { r = { 200, 230 }, g = { 70, 90 }, b = { 60, 80 } }
M.DIALOG_WHITE_COLOR = { r = { 230, 255 }, g = { 230, 255 }, b = { 230, 255 } }
M.DIALOG_BLACK_COLOR = { r = { 0, 15 }, g = { 0, 15 }, b = { 0, 15 } }
M.CLOUD_LOCK_GOLD_HSV = { h = { 15, 35 }, s = { 90, 255 }, v = { 150, 255 } }

return M
