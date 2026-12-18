<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import {
  Camera,
  Check,
  CircleAlert,
  Crop,
  Crosshair,
  FolderOpen,
  LoaderCircle,
  RefreshCw,
  RotateCcw,
  Save,
  ScanText,
  Search,
  Upload,
} from '@lucide/vue'
import type { OcrPreview } from './model'

interface WindowEntry {
  hwnd: number
  title: string
  processName: string
  width: number
  height: number
}

interface CaptureResult {
  width: number
  height: number
  pngBase64: string
  elapsedMs: number
}

interface NormRect {
  x: number
  y: number
  w: number
  h: number
}

interface MatchHit {
  x: number
  y: number
  w: number
  h: number
  score: number
}

interface MatchResult {
  hits: MatchHit[]
  elapsedMs: number
}

interface ExportResult {
  featuresPath: string
  templatePath?: string
}

const REF_WIDTH = 1920
const REF_HEIGHT = 1080

// 图像来源状态
const windows = ref<WindowEntry[]>([])
const loadingWindows = ref(false)
const selectedHwnd = ref<number | ''>('')
const captureBackend = ref<'wgc' | 'print_window'>('wgc')
const maskUid = ref(true)
const capturing = ref(false)
const localImagePath = ref('')
const loadingImage = ref(false)
const sourceError = ref('')
const sourceInfo = ref('')

// 当前画布图像
const imageBase64 = ref('')
const imageWidth = ref(0)
const imageHeight = ref(0)
const loadedImage = ref<HTMLImageElement | null>(null)

// Canvas 与选区（归一化 [0, 1]）
const canvasRef = ref<HTMLCanvasElement | null>(null)
const rect = reactive<NormRect>({ x: 0.1, y: 0.1, w: 0.2, h: 0.2 })
const dragging = ref(false)
const dragStart = reactive({ x: 0, y: 0 })

// 导出区状态
const packDir = ref('')
const featureName = ref('')
const featureKind = ref<'feature' | 'box'>('feature')
const featureThreshold = ref(0.85)
const featureDescription = ref('')
const exporting = ref(false)
const exportError = ref('')
const exportResult = ref<ExportResult | null>(null)

// 识别预览状态
const templateBase64 = ref('')
const templateLabel = ref('')
const templateSize = ref('')
const matchThreshold = ref(0.85)
const matchMaxResults = ref(10)
const useRoi = ref(false)
const matching = ref(false)
const matchError = ref('')
const matchResult = ref<MatchResult | null>(null)

// OCR 识别预览状态
const ocrDigitsOnly = ref(false)
const ocrLoading = ref(false)
const ocrError = ref('')
const ocrResult = ref<OcrPreview | null>(null)

// 颜色占比预览状态
const colorRange = reactive({
  rMin: 200,
  rMax: 255,
  gMin: 200,
  gMax: 255,
  bMin: 200,
  bMax: 255,
})
const colorLoading = ref(false)
const colorError = ref('')
const colorPercent = ref<number | null>(null)

const hasImage = computed(() => Boolean(imageBase64.value && imageWidth.value > 0 && imageHeight.value > 0))
const hasValidRect = computed(() => rect.w > 0.0005 && rect.h > 0.0005)
const canExport = computed(() =>
  hasImage.value && hasValidRect.value && packDir.value.trim().length > 0 && featureName.value.trim().length > 0 && !exporting.value,
)
const canMatch = computed(() => hasImage.value && Boolean(templateBase64.value) && !matching.value)

const refPixels = computed(() => ({
  x: Math.round(rect.x * REF_WIDTH),
  y: Math.round(rect.y * REF_HEIGHT),
  w: Math.round(rect.w * REF_WIDTH),
  h: Math.round(rect.h * REF_HEIGHT),
}))

function clamp01(value: number): number {
  if (!Number.isFinite(value)) return 0
  return Math.min(1, Math.max(0, value))
}

function round4(value: number): number {
  return Math.round(value * 10000) / 10000
}

function normalizeRectInput() {
  rect.x = round4(clamp01(rect.x))
  rect.y = round4(clamp01(rect.y))
  rect.w = round4(Math.min(1 - rect.x, clamp01(rect.w)))
  rect.h = round4(Math.min(1 - rect.y, clamp01(rect.h)))
}

function currentRectPayload(): NormRect {
  return {
    x: round4(clamp01(rect.x)),
    y: round4(clamp01(rect.y)),
    w: round4(Math.min(1 - clamp01(rect.x), clamp01(rect.w))),
    h: round4(Math.min(1 - clamp01(rect.y), clamp01(rect.h))),
  }
}

function selectFullCanvas() {
  rect.x = 0
  rect.y = 0
  rect.w = 1
  rect.h = 1
}

function resetSelection() {
  rect.x = 0.1
  rect.y = 0.1
  rect.w = 0.2
  rect.h = 0.2
}

function setImageFromBase64(base64: string, infoText: string, fallbackW = 0, fallbackH = 0): Promise<void> {
  return new Promise((resolve, reject) => {
    const clean = base64.replace(/^data:image\/\w+;base64,/, '')
    const img = new Image()
    img.onload = () => {
      imageBase64.value = clean
      imageWidth.value = img.naturalWidth || fallbackW
      imageHeight.value = img.naturalHeight || fallbackH
      loadedImage.value = img
      sourceInfo.value = infoText
      matchResult.value = null
      matchError.value = ''
      ocrResult.value = null
      ocrError.value = ''
      colorPercent.value = null
      colorError.value = ''
      redrawCanvas()
      resolve()
    }
    img.onerror = () => {
      reject(new Error('无法解码 PNG 图像数据。'))
    }
    img.src = `data:image/png;base64,${clean}`
  })
}

async function refreshWindows() {
  loadingWindows.value = true
  sourceError.value = ''
  try {
    const list = await invoke<WindowEntry[]>('dev_list_windows')
    windows.value = list
    if (selectedHwnd.value === '' || !list.some(w => w.hwnd === selectedHwnd.value)) {
      selectedHwnd.value = list[0]?.hwnd ?? ''
    }
  } catch (err) {
    sourceError.value = `刷新窗口列表失败：${String(err)}`
  } finally {
    loadingWindows.value = false
  }
}

async function captureWindow() {
  if (selectedHwnd.value === '' || capturing.value) return
  capturing.value = true
  sourceError.value = ''
  try {
    const res = await invoke<CaptureResult>('dev_capture_window', {
      hwnd: Number(selectedHwnd.value),
      backend: captureBackend.value,
      maskUid: maskUid.value,
    })
    const win = windows.value.find(w => w.hwnd === selectedHwnd.value)
    const label = win ? `${win.title || win.processName}` : `HWND ${selectedHwnd.value}`
    await setImageFromBase64(
      res.pngBase64,
      `窗口：${label} · ${res.width} × ${res.height} · ${res.elapsedMs} ms${maskUid.value ? ' · 已遮罩 UID' : ''}`,
      res.width,
      res.height,
    )
  } catch (err) {
    sourceError.value = `静默抓取失败：${String(err)}`
  } finally {
    capturing.value = false
  }
}

async function loadImageByPath() {
  const path = localImagePath.value.trim()
  if (!path || loadingImage.value) return
  loadingImage.value = true
  sourceError.value = ''
  try {
    const res = await invoke<CaptureResult>('dev_load_image', { path })
    await setImageFromBase64(
      res.pngBase64,
      `本地文件 · ${res.width} × ${res.height} · ${res.elapsedMs} ms`,
      res.width,
      res.height,
    )
  } catch (err) {
    sourceError.value = `读取图片失败：${String(err)}`
  } finally {
    loadingImage.value = false
  }
}

function readFileAsBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => {
      if (typeof reader.result !== 'string') {
        reject(new Error('文件读取结果无效。'))
        return
      }
      const idx = reader.result.indexOf(',')
      resolve(idx >= 0 ? reader.result.slice(idx + 1) : reader.result)
    }
    reader.onerror = () => reject(new Error('读取本地文件失败。'))
    reader.readAsDataURL(file)
  })
}

async function onSourceFileChange(event: Event) {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  if (!file) return
  sourceError.value = ''
  try {
    const b64 = await readFileAsBase64(file)
    await setImageFromBase64(b64, `离线文件：${file.name}`)
  } catch (err) {
    sourceError.value = String(err)
  } finally {
    input.value = ''
  }
}

async function onTemplateFileChange(event: Event) {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  if (!file) return
  matchError.value = ''
  try {
    const b64 = await readFileAsBase64(file)
    const img = new Image()
    await new Promise<void>((resolve, reject) => {
      img.onload = () => resolve()
      img.onerror = () => reject(new Error('模板 PNG 解码失败。'))
      img.src = `data:image/png;base64,${b64}`
    })
    templateBase64.value = b64
    templateLabel.value = file.name
    templateSize.value = `${img.naturalWidth} × ${img.naturalHeight}`
  } catch (err) {
    matchError.value = String(err)
  } finally {
    input.value = ''
  }
}

function cropSelectionAsTemplate() {
  if (!loadedImage.value || !hasValidRect.value) return
  matchError.value = ''
  const img = loadedImage.value
  const sx = Math.max(0, Math.round(rect.x * img.naturalWidth))
  const sy = Math.max(0, Math.round(rect.y * img.naturalHeight))
  const sw = Math.max(1, Math.min(img.naturalWidth - sx, Math.round(rect.w * img.naturalWidth)))
  const sh = Math.max(1, Math.min(img.naturalHeight - sy, Math.round(rect.h * img.naturalHeight)))

  const offscreen = document.createElement('canvas')
  offscreen.width = sw
  offscreen.height = sh
  const ctx = offscreen.getContext('2d')
  if (!ctx) {
    matchError.value = '无法创建离屏画布裁剪模板。'
    return
  }
  ctx.drawImage(img, sx, sy, sw, sh, 0, 0, sw, sh)
  const dataUrl = offscreen.toDataURL('image/png')
  templateBase64.value = dataUrl.replace(/^data:image\/png;base64,/, '')
  templateLabel.value = '当前选区裁剪'
  templateSize.value = `${sw} × ${sh}`
}

async function exportFeature() {
  if (!canExport.value) return
  exporting.value = true
  exportError.value = ''
  exportResult.value = null
  try {
    const res = await invoke<ExportResult>('dev_export_feature', {
      packDir: packDir.value.trim(),
      name: featureName.value.trim(),
      kind: featureKind.value,
      imagePngBase64: imageBase64.value,
      rect: currentRectPayload(),
      refWidth: REF_WIDTH,
      refHeight: REF_HEIGHT,
      threshold: Number(featureThreshold.value),
      description: featureDescription.value.trim(),
    })
    exportResult.value = res
  } catch (err) {
    exportError.value = `导出失败：${String(err)}`
  } finally {
    exporting.value = false
  }
}

async function runPreviewMatch() {
  if (!canMatch.value) return
  matching.value = true
  matchError.value = ''
  try {
    const res = await invoke<MatchResult>('dev_preview_match', {
      imagePngBase64: imageBase64.value,
      templatePngBase64: templateBase64.value,
      roi: useRoi.value ? currentRectPayload() : null,
      threshold: Number(matchThreshold.value),
      maxResults: Math.max(1, Math.round(Number(matchMaxResults.value) || 10)),
    })
    matchResult.value = res
    redrawCanvas()
  } catch (err) {
    matchError.value = `模板匹配失败：${String(err)}`
  } finally {
    matching.value = false
  }
}

async function runPreviewOcr() {
  if (!hasImage.value || ocrLoading.value) return
  ocrLoading.value = true
  ocrError.value = ''
  try {
    const res = await invoke<OcrPreview>('dev_preview_ocr', {
      imagePngBase64: imageBase64.value,
      roi: useRoi.value && hasValidRect.value ? currentRectPayload() : null,
      digitsOnly: ocrDigitsOnly.value,
    })
    ocrResult.value = res
    redrawCanvas()
  } catch (err) {
    ocrError.value = `OCR 识别失败：${String(err)}`
  } finally {
    ocrLoading.value = false
  }
}

async function runPreviewColor() {
  if (!hasImage.value || !hasValidRect.value || colorLoading.value) return
  colorLoading.value = true
  colorError.value = ''
  try {
    const pct = await invoke<number>('dev_preview_color', {
      imagePngBase64: imageBase64.value,
      roi: currentRectPayload(),
      range: {
        r: [Math.min(colorRange.rMin, colorRange.rMax), Math.max(colorRange.rMin, colorRange.rMax)],
        g: [Math.min(colorRange.gMin, colorRange.gMax), Math.max(colorRange.gMin, colorRange.gMax)],
        b: [Math.min(colorRange.bMin, colorRange.bMax), Math.max(colorRange.bMin, colorRange.bMax)],
      },
    })
    colorPercent.value = pct
  } catch (err) {
    colorError.value = `颜色测算失败：${String(err)}`
  } finally {
    colorLoading.value = false
  }
}

function pointerToNorm(event: PointerEvent): { x: number; y: number } | null {
  const canvas = canvasRef.value
  if (!canvas) return null
  const bounds = canvas.getBoundingClientRect()
  if (bounds.width <= 0 || bounds.height <= 0) return null
  return {
    x: clamp01((event.clientX - bounds.left) / bounds.width),
    y: clamp01((event.clientY - bounds.top) / bounds.height),
  }
}

function onPointerDown(event: PointerEvent) {
  if (event.button !== 0) return
  const pt = pointerToNorm(event)
  if (!pt) return
  dragging.value = true
  dragStart.x = pt.x
  dragStart.y = pt.y
  rect.x = round4(pt.x)
  rect.y = round4(pt.y)
  rect.w = 0
  rect.h = 0
  canvasRef.value?.setPointerCapture(event.pointerId)
}

function onPointerMove(event: PointerEvent) {
  if (!dragging.value) return
  const pt = pointerToNorm(event)
  if (!pt) return
  const x1 = Math.min(dragStart.x, pt.x)
  const y1 = Math.min(dragStart.y, pt.y)
  const x2 = Math.max(dragStart.x, pt.x)
  const y2 = Math.max(dragStart.y, pt.y)
  rect.x = round4(x1)
  rect.y = round4(y1)
  rect.w = round4(x2 - x1)
  rect.h = round4(y2 - y1)
}

function onPointerUp(event: PointerEvent) {
  if (!dragging.value) return
  dragging.value = false
  if (canvasRef.value?.hasPointerCapture(event.pointerId)) {
    canvasRef.value.releasePointerCapture(event.pointerId)
  }
}

function redrawCanvas() {
  const canvas = canvasRef.value
  if (!canvas) return
  const ctx = canvas.getContext('2d')
  if (!ctx) return

  const img = loadedImage.value
  const width = img ? img.naturalWidth : 960
  const height = img ? img.naturalHeight : 540
  if (canvas.width !== width || canvas.height !== height) {
    canvas.width = width
    canvas.height = height
  }

  ctx.clearRect(0, 0, width, height)

  if (img) {
    ctx.drawImage(img, 0, 0, width, height)
  } else {
    ctx.fillStyle = '#f5f7fc'
    ctx.fillRect(0, 0, width, height)
    ctx.strokeStyle = '#e5e8f0'
    ctx.lineWidth = 1
    const step = 32
    for (let x = step; x < width; x += step) {
      ctx.beginPath()
      ctx.moveTo(x, 0)
      ctx.lineTo(x, height)
      ctx.stroke()
    }
    for (let y = step; y < height; y += step) {
      ctx.beginPath()
      ctx.moveTo(0, y)
      ctx.lineTo(width, y)
      ctx.stroke()
    }
    ctx.fillStyle = '#63708a'
    ctx.font = '600 18px "Segoe UI", "Microsoft YaHei UI", sans-serif'
    ctx.textAlign = 'center'
    ctx.textBaseline = 'middle'
    ctx.fillText('请抓取窗口画面，或加载本地 PNG 图片', width / 2, height / 2)
  }

  const strokeScale = Math.max(1.5, Math.min(width, height) / 480)

  // 绘制绿色匹配命中框
  if (matchResult.value?.hits.length) {
    matchResult.value.hits.forEach((hit, idx) => {
      const isNorm = hit.x <= 1.01 && hit.y <= 1.01 && hit.w <= 1.01 && hit.h <= 1.01
      const hx = isNorm ? hit.x * width : hit.x
      const hy = isNorm ? hit.y * height : hit.y
      const hw = isNorm ? hit.w * width : hit.w
      const hh = isNorm ? hit.h * height : hit.h

      ctx.fillStyle = 'rgba(18, 131, 87, 0.16)'
      ctx.fillRect(hx, hy, hw, hh)
      ctx.strokeStyle = '#128357'
      ctx.lineWidth = 2 * strokeScale
      ctx.strokeRect(hx, hy, hw, hh)

      const label = `#${idx + 1} ${(hit.score * 100).toFixed(1)}%`
      const fontSize = Math.round(12 * strokeScale)
      ctx.font = `600 ${fontSize}px "Segoe UI", sans-serif`
      const textWidth = ctx.measureText(label).width
      const padX = 5 * strokeScale
      const boxH = fontSize + 6 * strokeScale
      const labelY = hy >= boxH ? hy - boxH : hy
      ctx.fillStyle = '#128357'
      ctx.fillRect(hx, labelY, textWidth + padX * 2, boxH)
      ctx.fillStyle = '#ffffff'
      ctx.textAlign = 'left'
      ctx.textBaseline = 'middle'
      ctx.fillText(label, hx + padX, labelY + boxH / 2)
    })
  }

  // 绘制橙色 OCR 识别框
  if (ocrResult.value?.lines.length) {
    ocrResult.value.lines.forEach((line) => {
      const ox = line.x * width
      const oy = line.y * height
      const ow = line.w * width
      const oh = line.h * height

      ctx.fillStyle = 'rgba(234, 88, 12, 0.14)'
      ctx.fillRect(ox, oy, ow, oh)
      ctx.strokeStyle = '#ea580c'
      ctx.lineWidth = 2 * strokeScale
      ctx.strokeRect(ox, oy, ow, oh)

      const label = line.text.length > 18 ? `${line.text.slice(0, 18)}…` : line.text
      const fontSize = Math.round(12 * strokeScale)
      ctx.font = `600 ${fontSize}px "Segoe UI", "Microsoft YaHei UI", sans-serif`
      const textWidth = ctx.measureText(label).width
      const padX = 5 * strokeScale
      const boxH = fontSize + 6 * strokeScale
      const labelY = oy >= boxH ? oy - boxH : oy + oh
      ctx.fillStyle = '#ea580c'
      ctx.fillRect(ox, labelY, textWidth + padX * 2, boxH)
      ctx.fillStyle = '#ffffff'
      ctx.textAlign = 'left'
      ctx.textBaseline = 'middle'
      ctx.fillText(label, ox + padX, labelY + boxH / 2)
    })
  }

  // 绘制蓝色当前选区框
  if (hasValidRect.value) {
    const rx = rect.x * width
    const ry = rect.y * height
    const rw = rect.w * width
    const rh = rect.h * height

    ctx.fillStyle = 'rgba(37, 99, 235, 0.14)'
    ctx.fillRect(rx, ry, rw, rh)
    ctx.strokeStyle = '#2563eb'
    ctx.lineWidth = 2 * strokeScale
    ctx.strokeRect(rx, ry, rw, rh)

    // 四角标记
    const handle = 4 * strokeScale
    ctx.fillStyle = '#2563eb'
    for (const [cx, cy] of [
      [rx, ry],
      [rx + rw, ry],
      [rx, ry + rh],
      [rx + rw, ry + rh],
    ]) {
      ctx.fillRect(cx - handle / 2, cy - handle / 2, handle, handle)
    }
  }
}

watch(
  () => [rect.x, rect.y, rect.w, rect.h, matchResult.value, ocrResult.value],
  () => redrawCanvas(),
)

onMounted(() => {
  redrawCanvas()
  void refreshWindows()
})
</script>

<template>
  <section class="dev-workbench" data-testid="dev-workbench" aria-labelledby="dev-workbench-title">
    <header class="top">
      <div>
        <h1 id="dev-workbench-title">素材采集与调试工作台</h1>
        <p class="muted subtitle">仅对窗口做只读采样、坐标标注、模板裁剪与识别预览，不向游戏发送任何输入。</p>
      </div>
      <span v-if="hasImage" class="canvas-badge" data-testid="dev-canvas-size">{{ imageWidth }} × {{ imageHeight }}</span>
    </header>

    <div class="workbench-grid">
      <div class="main-col">
        <!-- 1. 图像来源区 -->
        <section class="card" aria-labelledby="dev-source-title">
          <header class="card-title">
            <span class="card-icon"><Camera :size="18" /></span>
            <h2 id="dev-source-title">图像来源</h2>
          </header>
          <div class="card-body source-body">
            <div class="source-row">
              <div class="field grow">
                <label class="field-label" for="dev-window-select">目标窗口（静默采样）</label>
                <div class="inline-group">
                  <select id="dev-window-select" v-model="selectedHwnd" data-testid="dev-window-select" :disabled="loadingWindows || capturing">
                    <option v-if="!windows.length" value="">{{ loadingWindows ? '正在扫描窗口…' : '未发现可采集窗口' }}</option>
                    <option v-for="w in windows" :key="w.hwnd" :value="w.hwnd">
                      {{ w.title || '(无标题)' }} — {{ w.processName }} ({{ w.width }}×{{ w.height }})
                    </option>
                  </select>
                  <button type="button" class="btn secondary" data-testid="dev-refresh-windows" :disabled="loadingWindows" @click="refreshWindows">
                    <RefreshCw :class="{ spin: loadingWindows }" :size="15" />刷新
                  </button>
                </div>
              </div>
              <div class="field backend-field">
                <label class="field-label" for="dev-capture-backend">采集后端</label>
                <select id="dev-capture-backend" v-model="captureBackend" data-testid="dev-capture-backend" :disabled="capturing">
                  <option value="wgc">WGC</option>
                  <option value="print_window">PrintWindow</option>
                </select>
              </div>
            </div>

            <div class="capture-actions">
              <label class="checkbox-label">
                <input v-model="maskUid" type="checkbox" data-testid="dev-mask-uid" />
                <span>自动遮罩左下角 UID</span>
              </label>
              <button
                type="button"
                class="btn primary"
                data-testid="dev-capture-window"
                :disabled="selectedHwnd === '' || capturing"
                @click="captureWindow"
              >
                <LoaderCircle v-if="capturing" class="spin" :size="15" />
                <Camera v-else :size="15" />
                {{ capturing ? '正在抓取…' : '静默抓取一帧' }}
              </button>
            </div>

            <hr class="divider" />

            <div class="offline-row">
              <div class="field">
                <label class="field-label" for="dev-file-input">离线 PNG 文件（浏览器读取）</label>
                <div class="file-picker">
                  <Upload :size="15" />
                  <input id="dev-file-input" type="file" accept="image/png" data-testid="dev-file-input" @change="onSourceFileChange" />
                </div>
              </div>
              <div class="field grow">
                <label class="field-label" for="dev-image-path">或输入本机 PNG 路径</label>
                <div class="inline-group">
                  <input
                    id="dev-image-path"
                    v-model="localImagePath"
                    data-testid="dev-image-path"
                    type="text"
                    placeholder="例如 E:\samples\frame.png"
                    spellcheck="false"
                    autocomplete="off"
                    @keydown.enter.prevent="loadImageByPath"
                  />
                  <button
                    type="button"
                    class="btn secondary"
                    data-testid="dev-load-image"
                    :disabled="!localImagePath.trim() || loadingImage"
                    @click="loadImageByPath"
                  >
                    <FolderOpen :size="15" />读取
                  </button>
                </div>
              </div>
            </div>

            <p v-if="sourceInfo" class="info-line" data-testid="dev-source-info">{{ sourceInfo }}</p>
            <p v-if="sourceError" class="form-error" role="alert"><CircleAlert :size="14" />{{ sourceError }}</p>
          </div>
        </section>

        <!-- 2. Canvas 交互框选画布 -->
        <section class="card" aria-labelledby="dev-canvas-title">
          <header class="card-title">
            <span class="card-icon"><Crosshair :size="18" /></span>
            <h2 id="dev-canvas-title">画布框选与坐标</h2>
            <div class="title-actions push">
              <button type="button" class="text-action" @click="selectFullCanvas">全图</button>
              <button type="button" class="text-action" @click="resetSelection"><RotateCcw :size="13" />重置</button>
            </div>
          </header>
          <div class="card-body">
            <div class="canvas-stage">
              <canvas
                ref="canvasRef"
                class="dev-canvas"
                data-testid="dev-canvas"
                @pointerdown="onPointerDown"
                @pointermove="onPointerMove"
                @pointerup="onPointerUp"
                @pointercancel="onPointerUp"
              />
            </div>

            <div class="coord-summary">
              <div class="coord-chip">
                <small>归一化 [0, 1]</small>
                <code data-testid="dev-norm-coords">
                  x: {{ rect.x.toFixed(4) }}, y: {{ rect.y.toFixed(4) }}, w: {{ rect.w.toFixed(4) }}, h: {{ rect.h.toFixed(4) }}
                </code>
              </div>
              <div class="coord-chip">
                <small>1920×1080 参考像素</small>
                <code data-testid="dev-ref-coords">
                  x: {{ refPixels.x }}, y: {{ refPixels.y }}, w: {{ refPixels.w }}, h: {{ refPixels.h }}
                </code>
              </div>
            </div>

            <div class="rect-inputs">
              <label class="mini-field">
                <span>X</span>
                <input v-model.number="rect.x" data-testid="dev-rect-x" type="number" min="0" max="1" step="0.001" @change="normalizeRectInput" />
              </label>
              <label class="mini-field">
                <span>Y</span>
                <input v-model.number="rect.y" data-testid="dev-rect-y" type="number" min="0" max="1" step="0.001" @change="normalizeRectInput" />
              </label>
              <label class="mini-field">
                <span>W</span>
                <input v-model.number="rect.w" data-testid="dev-rect-w" type="number" min="0" max="1" step="0.001" @change="normalizeRectInput" />
              </label>
              <label class="mini-field">
                <span>H</span>
                <input v-model.number="rect.h" data-testid="dev-rect-h" type="number" min="0" max="1" step="0.001" @change="normalizeRectInput" />
              </label>
            </div>
          </div>
        </section>
      </div>

      <div class="side-col">
        <!-- 3. 模板裁剪导出区 -->
        <section class="card" aria-labelledby="dev-export-title">
          <header class="card-title">
            <span class="card-icon"><Crop :size="18" /></span>
            <h2 id="dev-export-title">模板裁剪与导出</h2>
          </header>
          <form class="card-body form-stack" @submit.prevent="exportFeature">
            <div class="field">
              <label class="field-label" for="dev-pack-dir">目标插件包目录</label>
              <input
                id="dev-pack-dir"
                v-model="packDir"
                data-testid="dev-pack-dir"
                type="text"
                placeholder="例如 E:\Projects\OneManager\examples-lua\sandbox-demo"
                spellcheck="false"
                autocomplete="off"
              />
            </div>
            <div class="two-col">
              <div class="field">
                <label class="field-label" for="dev-feature-name">特征名称</label>
                <input
                  id="dev-feature-name"
                  v-model="featureName"
                  data-testid="dev-feature-name"
                  type="text"
                  placeholder="例如 btn_claim"
                  spellcheck="false"
                  autocomplete="off"
                />
              </div>
              <div class="field">
                <label class="field-label" for="dev-feature-kind">类型</label>
                <select id="dev-feature-kind" v-model="featureKind" data-testid="dev-feature-kind">
                  <option value="feature">feature（模板特征）</option>
                  <option value="box">box（仅区域）</option>
                </select>
              </div>
            </div>
            <div class="two-col">
              <div class="field">
                <label class="field-label" for="dev-feature-threshold">默认阈值</label>
                <input
                  id="dev-feature-threshold"
                  v-model.number="featureThreshold"
                  data-testid="dev-feature-threshold"
                  type="number"
                  min="0.1"
                  max="1"
                  step="0.01"
                />
              </div>
              <div class="field">
                <label class="field-label" for="dev-feature-desc">说明</label>
                <input
                  id="dev-feature-desc"
                  v-model="featureDescription"
                  data-testid="dev-feature-desc"
                  type="text"
                  placeholder="可选说明"
                />
              </div>
            </div>
            <button type="submit" class="btn primary full-btn" data-testid="dev-export-feature" :disabled="!canExport">
              <LoaderCircle v-if="exporting" class="spin" :size="15" />
              <Save v-else :size="15" />
              {{ exporting ? '正在写入…' : '裁剪并写入 features.json' }}
            </button>
            <p v-if="exportError" class="form-error" role="alert"><CircleAlert :size="14" />{{ exportError }}</p>
            <div v-if="exportResult" class="result-box success-box" data-testid="dev-export-result" role="status">
              <strong><Check :size="14" />已写入特征配置</strong>
              <span>features.json：{{ exportResult.featuresPath }}</span>
              <span v-if="exportResult.templatePath">模板图：{{ exportResult.templatePath }}</span>
            </div>
          </form>
        </section>

        <!-- 4. 实时识别预览区 -->
        <section class="card" aria-labelledby="dev-match-title">
          <header class="card-title">
            <span class="card-icon"><Search :size="18" /></span>
            <h2 id="dev-match-title">实时识别预览</h2>
          </header>
          <div class="card-body form-stack">
            <div class="field">
              <label class="field-label" for="dev-template-input">测试模板 PNG</label>
              <div class="file-picker">
                <Upload :size="15" />
                <input id="dev-template-input" type="file" accept="image/png" data-testid="dev-template-input" @change="onTemplateFileChange" />
              </div>
            </div>

            <button
              type="button"
              class="btn secondary full-btn"
              data-testid="dev-crop-template"
              :disabled="!hasImage || !hasValidRect"
              @click="cropSelectionAsTemplate"
            >
              <Crop :size="15" />将当前选区裁为测试模板
            </button>

            <div v-if="templateBase64" class="template-preview">
              <img :src="`data:image/png;base64,${templateBase64}`" alt="当前测试模板" />
              <div class="template-meta">
                <strong>{{ templateLabel }}</strong>
                <small>{{ templateSize }}</small>
              </div>
            </div>

            <div class="two-col">
              <div class="field">
                <label class="field-label" for="dev-match-threshold">匹配阈值 ({{ matchThreshold.toFixed(2) }})</label>
                <div class="slider-row">
                  <input v-model.number="matchThreshold" type="range" min="0.1" max="1" step="0.01" />
                  <input
                    id="dev-match-threshold"
                    v-model.number="matchThreshold"
                    data-testid="dev-match-threshold"
                    type="number"
                    min="0.1"
                    max="1"
                    step="0.01"
                    class="compact-num"
                  />
                </div>
              </div>
              <div class="field">
                <label class="field-label" for="dev-match-max">最大命中数</label>
                <input id="dev-match-max" v-model.number="matchMaxResults" type="number" min="1" max="50" step="1" />
              </div>
            </div>

            <label class="checkbox-label">
              <input v-model="useRoi" type="checkbox" data-testid="dev-use-roi" />
              <span>仅在当前选区 ROI 内搜索</span>
            </label>

            <button type="button" class="btn primary full-btn" data-testid="dev-preview-match" :disabled="!canMatch" @click="runPreviewMatch">
              <LoaderCircle v-if="matching" class="spin" :size="15" />
              <Search v-else :size="15" />
              {{ matching ? '正在匹配…' : '运行模板匹配' }}
            </button>

            <p v-if="matchError" class="form-error" role="alert"><CircleAlert :size="14" />{{ matchError }}</p>

            <div v-if="matchResult" class="result-box" data-testid="dev-match-result" role="status">
              <div class="match-summary">
                <strong>命中 {{ matchResult.hits.length }} 处</strong>
                <small>耗时 {{ matchResult.elapsedMs }} ms</small>
              </div>
              <ul v-if="matchResult.hits.length" class="hit-list">
                <li v-for="(hit, index) in matchResult.hits" :key="index">
                  <span class="hit-rank">#{{ index + 1 }}</span>
                  <span class="hit-score">{{ (hit.score * 100).toFixed(2) }}%</span>
                  <code class="hit-coord">
                    ({{ hit.x.toFixed(3) }}, {{ hit.y.toFixed(3) }}, {{ hit.w.toFixed(3) }}, {{ hit.h.toFixed(3) }})
                  </code>
                </li>
              </ul>
              <p v-else class="muted">当前阈值下未命中目标。</p>
            </div>

            <hr class="divider" />

            <label class="checkbox-label">
              <input v-model="ocrDigitsOnly" type="checkbox" data-testid="dev-ocr-digits-only" />
              <span>仅数字</span>
            </label>

            <button
              type="button"
              class="btn secondary full-btn"
              data-testid="dev-preview-ocr"
              :disabled="!hasImage || ocrLoading"
              @click="runPreviewOcr"
            >
              <LoaderCircle v-if="ocrLoading" class="spin" :size="15" />
              <ScanText v-else :size="15" />
              {{ ocrLoading ? '正在识别…' : '运行 OCR 识别' }}
            </button>

            <p v-if="ocrError" class="form-error" role="alert"><CircleAlert :size="14" />{{ ocrError }}</p>

            <div v-if="ocrResult" class="result-box" data-testid="dev-ocr-result" role="status">
              <div class="match-summary">
                <strong>{{ ocrResult.backend }} · {{ ocrResult.lines.length }} 行</strong>
                <small>耗时 {{ ocrResult.elapsedMs }} ms</small>
              </div>
              <ul v-if="ocrResult.lines.length" class="hit-list">
                <li v-for="(line, index) in ocrResult.lines" :key="index">
                  <span class="hit-rank">#{{ index + 1 }}</span>
                  <span class="ocr-text">{{ line.text }}</span>
                  <span class="ocr-score">{{ (line.score * 100).toFixed(0) }}%</span>
                </li>
              </ul>
              <p v-else class="muted">未识别到文本。</p>
            </div>

            <details class="color-panel">
              <summary>颜色占比测算（当前选区 ROI）</summary>
              <div class="color-grid">
                <label class="mini-field"><span>R 最小</span><input v-model.number="colorRange.rMin" type="number" min="0" max="255" /></label>
                <label class="mini-field"><span>R 最大</span><input v-model.number="colorRange.rMax" type="number" min="0" max="255" /></label>
                <label class="mini-field"><span>G 最小</span><input v-model.number="colorRange.gMin" type="number" min="0" max="255" /></label>
                <label class="mini-field"><span>G 最大</span><input v-model.number="colorRange.gMax" type="number" min="0" max="255" /></label>
                <label class="mini-field"><span>B 最小</span><input v-model.number="colorRange.bMin" type="number" min="0" max="255" /></label>
                <label class="mini-field"><span>B 最大</span><input v-model.number="colorRange.bMax" type="number" min="0" max="255" /></label>
              </div>
              <button
                type="button"
                class="btn secondary full-btn"
                data-testid="dev-preview-color"
                :disabled="!hasImage || !hasValidRect || colorLoading"
                @click="runPreviewColor"
              >
                {{ colorLoading ? '测算中…' : '测算选区颜色占比' }}
              </button>
              <p v-if="colorError" class="form-error" role="alert"><CircleAlert :size="14" />{{ colorError }}</p>
              <p v-if="colorPercent !== null" class="info-line" data-testid="dev-color-result">
                符合 RGB 范围的像素占比：<strong>{{ (colorPercent * 100).toFixed(2) }}%</strong>
              </p>
            </details>
          </div>
        </section>
      </div>
    </div>
  </section>
</template>

<style scoped>
.subtitle { margin: 4px 0 0; }
.canvas-badge { padding: 4px 10px; border-radius: 999px; background: #eff1fd; color: var(--accent); font-size: 12px; font-weight: 600; font-variant-numeric: tabular-nums; }
.workbench-grid { display: grid; grid-template-columns: minmax(0, 1.45fr) minmax(300px, 1fr); gap: 14px; align-items: start; }
.main-col, .side-col { display: grid; gap: 14px; min-width: 0; }
.card { min-width: 0; background: #fff; border: 1px solid var(--line); border-radius: 13px; box-shadow: var(--shadow); }
.card-title { display: flex; gap: 9px; align-items: center; padding: 12px 15px; border-bottom: 1px solid var(--line); }
.card-title h2 { font-size: 15px; }
.card-icon { display: grid; place-items: center; width: 30px; height: 30px; color: var(--accent); background: #eff1fd; border-radius: 8px; }
.card-body { padding: 13px 15px; }
.source-body, .form-stack { display: grid; gap: 11px; }
.source-row, .offline-row, .two-col { display: flex; gap: 10px; align-items: flex-end; }
.two-col > .field { flex: 1; min-width: 0; }
.field { display: grid; gap: 5px; min-width: 0; }
.field.grow { flex: 1; }
.backend-field { width: 145px; flex: none; }
.field-label { font-size: 12px; font-weight: 600; color: #36415c; }
input[type='text'], input[type='number'], select {
  width: 100%;
  min-width: 0;
  height: 34px;
  padding-inline: 9px;
  border: 1px solid #dbe0ed;
  border-radius: 7px;
  background: #fff;
}
.inline-group { display: flex; gap: 7px; align-items: center; }
.inline-group .btn { flex: none; height: 34px; }
.capture-actions { display: flex; align-items: center; justify-content: space-between; gap: 10px; flex-wrap: wrap; }
.checkbox-label { display: inline-flex; align-items: center; gap: 7px; font-size: 13px; cursor: pointer; }
.checkbox-label input[type='checkbox'] { width: 15px; height: 15px; accent-color: var(--accent); cursor: pointer; }
.divider { margin: 2px 0; border: 0; border-top: 1px solid var(--line); }
.file-picker { display: flex; align-items: center; gap: 8px; min-height: 34px; padding: 4px 9px; border: 1px dashed #c8d0e5; border-radius: 7px; background: #f8f9fe; color: #4c5a77; }
.file-picker input[type='file'] { width: 100%; font-size: 12px; cursor: pointer; }
.info-line { margin: 0; font-size: 12px; color: #4c5a77; user-select: text; overflow-wrap: anywhere; }
.form-error { display: flex; align-items: center; gap: 6px; margin: 0; color: #a92e45; font-size: 12px; line-height: 1.45; overflow-wrap: anywhere; }
.title-actions { display: flex; gap: 10px; align-items: center; }
.text-action { gap: 4px; font-size: 12px; color: var(--accent); }
.text-action:hover { text-decoration: underline; }
.canvas-stage { border: 1px solid var(--line); border-radius: 9px; overflow: hidden; background: #f5f7fc; line-height: 0; }
.dev-canvas { width: 100%; height: auto; display: block; cursor: crosshair; touch-action: none; }
.coord-summary { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; margin-top: 10px; }
.coord-chip { display: grid; gap: 3px; padding: 7px 10px; border: 1px solid #ebedf7; border-radius: 8px; background: #f8f9fe; }
.coord-chip code { font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace; font-size: 12px; color: #202640; user-select: text; overflow-wrap: anywhere; }
.rect-inputs { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 8px; margin-top: 10px; }
.mini-field { display: grid; gap: 4px; font-size: 11px; font-weight: 600; color: var(--muted); }
.mini-field input { height: 30px; padding-inline: 7px; font-variant-numeric: tabular-nums; }
.full-btn { width: 100%; }
.result-box { display: grid; gap: 6px; padding: 9px 11px; border: 1px solid #e2e6f3; border-radius: 8px; background: #f8f9fe; font-size: 12px; user-select: text; overflow-wrap: anywhere; }
.success-box { border-color: #cde8da; background: #eef8f3; color: #21593f; }
.success-box strong { display: inline-flex; align-items: center; gap: 5px; }
.template-preview { display: flex; align-items: center; gap: 10px; padding: 7px 9px; border: 1px solid var(--line); border-radius: 8px; background: #fafbfe; }
.template-preview img { max-width: 84px; max-height: 52px; border: 1px solid var(--line); border-radius: 4px; object-fit: contain; background: #fff; }
.template-meta { display: grid; gap: 2px; min-width: 0; font-size: 12px; }
.template-meta strong { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.slider-row { display: flex; align-items: center; gap: 8px; }
.slider-row input[type='range'] { flex: 1; accent-color: var(--accent); cursor: pointer; }
.compact-num { width: 66px !important; flex: none; }
.match-summary { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
.hit-list { margin: 0; padding: 0; list-style: none; display: grid; gap: 5px; max-height: 180px; overflow: auto; }
.hit-list li { display: flex; align-items: center; gap: 8px; padding: 4px 6px; border-radius: 6px; background: #fff; border: 1px solid #ebedf7; }
.hit-rank { font-weight: 600; color: var(--muted); }
.hit-score { font-weight: 600; color: #128357; font-variant-numeric: tabular-nums; }
.ocr-text { font-weight: 600; color: #202640; overflow-wrap: anywhere; }
.ocr-score { margin-left: auto; font-weight: 600; color: #ea580c; font-variant-numeric: tabular-nums; }
.hit-coord { margin-left: auto; font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace; font-size: 11px; color: #4c5a77; }
.color-panel { padding-top: 6px; border-top: 1px solid var(--line); }
.color-panel summary { cursor: pointer; font-size: 12px; font-weight: 600; color: var(--accent); }
.color-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 7px; margin: 9px 0; }
@media (max-width: 980px) {
  .workbench-grid { grid-template-columns: minmax(0, 1fr); }
}
@media (max-width: 640px) {
  .source-row, .offline-row, .two-col { flex-direction: column; align-items: stretch; }
  .backend-field { width: 100%; }
  .coord-summary { grid-template-columns: minmax(0, 1fr); }
}
</style>
