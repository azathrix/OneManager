<script setup lang="ts">
import { computed, nextTick, onUnmounted, ref, watch } from 'vue'
import { Activity, Copy, Pause, Play, Trash2 } from '@lucide/vue'
import type { LiveState } from '../model'

const props = defineProps<{ runId: string; live: LiveState; pausing?: boolean; running?: boolean }>()
const emit = defineEmits<{ pause: [paused: boolean]; preview: [enabled: boolean]; clear: [] }>()

const open = ref(false)
const level = ref('')
const query = ref('')
const copied = ref(false)
const logBox = ref<HTMLElement>()
const levels = [['', '全部'], ['debug', '调试'], ['info', '信息'], ['warn', '警告'], ['error', '错误']] as const

// 宿主只保留最近一次运行的数据，runId 不符时视为尚无数据。
const state = computed<LiveState>(() => props.live.runId === props.runId ? props.live
  : { runId: props.runId, logs: [], vars: [], paused: false, error: '' })
const logs = computed(() => {
  const search = query.value.trim().toLowerCase()
  return state.value.logs.filter(entry => (!level.value || normalLevel(entry.level) === level.value) &&
    (!search || (entry.message + ' ' + entry.target).toLowerCase().includes(search)))
})
const errorCount = computed(() => state.value.logs.filter(entry => normalLevel(entry.level) === 'error').length)
const latestLog = computed(() => state.value.logs.at(-1))

async function copyLogs() {
  const text = logs.value.map(entry =>
    `[${time(entry.tsMs)}][${normalLevel(entry.level).toUpperCase()}]${entry.target ? `[${entry.target}]` : ''} ${entry.message}`
  ).join('\n')
  try {
    await navigator.clipboard.writeText(text)
    copied.value = true
    window.setTimeout(() => { copied.value = false }, 1500)
  } catch { /* 剪贴板不可用时静默 */ }
}
const frame = computed(() => state.value.frame)
// 识别框坐标：0–1 为归一化，否则按帧像素换算。
const overlays = computed(() => {
  const current = frame.value
  if (!current) return []
  return current.overlays.map(box => {
    const normalized = [box.x, box.y, box.w, box.h].every(value => value >= 0 && value <= 1)
    const sx = normalized || !current.width ? 1 : current.width
    const sy = normalized || !current.height ? 1 : current.height
    return { ...box, x: box.x / sx, y: box.y / sy, w: box.w / sx, h: box.h / sy }
  })
})

function normalLevel(value: string) {
  const name = value.toLowerCase()
  if (name.startsWith('warn')) return 'warn'
  if (name.startsWith('err') || name === 'fatal') return 'error'
  if (name === 'trace' || name === 'debug') return 'debug'
  return 'info'
}
function time(ms: number) {
  return new Date(ms).toLocaleTimeString('zh-CN', { hour12: false })
}
function display(value: unknown) {
  if (typeof value === 'string') return value
  if (typeof value === 'boolean') return value ? '是' : '否'
  return JSON.stringify(value) ?? '—'
}

function toggle(event: Event) {
  open.value = (event.target as HTMLDetailsElement).open
  emit('preview', open.value)
}
onUnmounted(() => { if (open.value) emit('preview', false) })

// 用户停在底部时跟随最新日志。
watch(() => state.value.logs.at(-1)?.seq, async () => {
  const box = logBox.value
  if (!box) return
  const follow = box.scrollHeight - box.scrollTop - box.clientHeight < 24
  await nextTick()
  if (follow) box.scrollTop = box.scrollHeight
})
</script>

<template>
  <details class="live-monitor" data-testid="live-monitor" @toggle="toggle">
    <summary>
      <Activity :size="16"/><span>运行控制台 · 实时监视</span>
      <small v-if="state.paused" class="paused-tag" data-testid="live-paused">已暂停</small>
      <small v-if="errorCount > 0" class="err-tag">{{ errorCount }} 条报错</small>
      <small v-if="latestLog" class="latest-preview truncate">{{ latestLog.message }}</small>
      <small class="muted">{{ state.logs.length }} 条日志 · {{ state.vars.length }} 个变量</small>
    </summary>
    <div class="monitor-body">
      <div class="monitor-actions">
        <button v-if="running !== false" type="button" class="btn outline" data-testid="live-pause" :disabled="pausing"
          @click="emit('pause', !state.paused)">
          <component :is="state.paused ? Play : Pause" :size="14"/>{{ state.paused ? '恢复运行' : '暂停运行' }}
        </button>
        <button type="button" class="btn outline" data-testid="live-copy" :disabled="!logs.length" @click="copyLogs">
          <Copy :size="14"/>{{ copied ? '已复制' : '复制日志' }}
        </button>
        <button v-if="running === false" type="button" class="btn outline" data-testid="live-clear" @click="emit('clear')">
          <Trash2 :size="14"/>清空控制台
        </button>
        <small class="muted">{{ running === false ? '运行已结束，日志保留在此便于排查或复制。' : '暂停会在当前步骤的安全检查点生效，取消仍可随时进行。' }}</small>
      </div>
      <p v-if="state.error" class="failed" role="alert">{{ state.error }}</p>
      <div class="monitor-grid">
        <section class="frame-panel" aria-label="画面预览">
          <h3>画面预览</h3>
          <div v-if="frame" class="frame" :style="{ aspectRatio: frame.width && frame.height ? frame.width + ' / ' + frame.height : undefined }">
            <img :src="'data:image/jpeg;base64,' + frame.jpegBase64" alt="游戏画面预览" draggable="false">
            <svg viewBox="0 0 1 1" preserveAspectRatio="none" aria-hidden="true">
              <g v-for="(box, index) in overlays" :key="index">
                <rect :x="box.x" :y="box.y" :width="box.w" :height="box.h" :stroke="box.color || '#ff3b6b'"
                  fill="none" stroke-width="2" vector-effect="non-scaling-stroke"/>
              </g>
            </svg>
            <span v-for="(box, index) in overlays.filter(entry => entry.label)" :key="'label-' + index" class="overlay-label"
              :style="{ left: box.x * 100 + '%', top: box.y * 100 + '%', background: box.color || '#ff3b6b' }">{{ box.label }}</span>
            <small class="frame-time">{{ time(frame.tsMs) }}</small>
          </div>
          <p v-else class="muted placeholder">暂无画面。插件采集画面时会在这里显示。</p>
        </section>
        <section class="vars-panel" aria-label="变量">
          <h3>变量</h3>
          <dl v-if="state.vars.length" data-testid="live-vars">
            <div v-for="entry in state.vars" :key="entry.key">
              <dt :title="entry.key">{{ entry.label || entry.key }}</dt><dd>{{ display(entry.value) }}</dd>
            </div>
          </dl>
          <p v-else class="muted placeholder">暂无变量。</p>
        </section>
      </div>
      <section class="log-panel" aria-label="日志">
        <div class="log-tools">
          <h3>日志</h3>
          <div class="levels" role="group" aria-label="日志级别">
            <button v-for="[value, name] in levels" :key="value" type="button" :aria-pressed="level === value"
              :data-testid="'live-level-' + (value || 'all')" @click="level = value">{{ name }}</button>
          </div>
          <input v-model="query" type="search" placeholder="筛选日志" aria-label="筛选日志" data-testid="live-log-filter">
        </div>
        <ol ref="logBox" class="logs" data-testid="live-logs" aria-live="off">
          <li v-for="entry in logs" :key="entry.seq" :class="'level-' + normalLevel(entry.level)">
            <time>{{ time(entry.tsMs) }}</time>
            <b>{{ normalLevel(entry.level).toUpperCase() }}</b>
            <span v-if="entry.target" class="target">{{ entry.target }}</span>
            <span class="message">{{ entry.message }}</span>
          </li>
          <li v-if="!logs.length" class="muted empty-log">{{ state.logs.length ? '没有匹配的日志。' : '暂无日志。' }}</li>
        </ol>
      </section>
    </div>
  </details>
</template>

<style scoped>
.live-monitor { margin-bottom: 14px; border: 1px solid var(--line); border-radius: 12px; box-shadow: var(--shadow); }
.live-monitor summary { display: flex; align-items: center; gap: 8px; padding: 11px 16px; cursor: pointer; font-weight: 600; color: #384867; }
.live-monitor summary .muted { margin-left: auto; font-weight: 400; }
.paused-tag { padding: 1px 7px; border-radius: 6px; background: #fff3dc; color: #a5610a; font-weight: 600; }
.err-tag { padding: 1px 7px; border-radius: 6px; background: #ffe4e8; color: #b4233b; font-weight: 600; }
.latest-preview { max-width: 340px; color: var(--muted); font-size: 12px; font-weight: 400; }
.monitor-body { display: grid; gap: 12px; padding: 0 16px 16px; }
.monitor-actions { display: flex; align-items: center; flex-wrap: wrap; gap: 10px; }
.monitor-actions .btn { height: 32px; }
.monitor-body p { margin: 0; }
h3 { margin: 0 0 8px; font-size: 13px; color: #435673; }
.monitor-grid { display: grid; grid-template-columns: minmax(0, 1.6fr) minmax(200px, 1fr); gap: 12px; }
.frame { position: relative; width: 100%; overflow: hidden; border-radius: 8px; background: #0f1527; }
.frame img { display: block; width: 100%; height: 100%; object-fit: contain; }
.frame svg { position: absolute; inset: 0; width: 100%; height: 100%; pointer-events: none; }
.overlay-label { position: absolute; transform: translateY(-100%); padding: 0 4px; color: #fff; font-size: 11px; white-space: nowrap; }
.frame-time { position: absolute; right: 6px; bottom: 4px; color: #fff; text-shadow: 0 1px 2px #000; font-size: 11px; }
.placeholder { padding: 18px 12px; border: 1px dashed var(--line); border-radius: 8px; text-align: center; }
.vars-panel dl { display: grid; gap: 4px; margin: 0; max-height: 260px; overflow: auto; font-size: 12px; }
.vars-panel dl div { display: grid; grid-template-columns: minmax(70px, 40%) 1fr; gap: 8px; padding: 4px 6px; border-radius: 6px; background: #f6f8fc; }
.vars-panel dt { color: var(--muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.vars-panel dd { margin: 0; overflow-wrap: anywhere; user-select: text; font-variant-numeric: tabular-nums; }
.log-tools { display: flex; align-items: center; flex-wrap: wrap; gap: 8px 12px; margin-bottom: 8px; }
.log-tools h3 { margin: 0; }
.levels { display: flex; gap: 4px; }
.levels button { min-height: 26px; padding: 2px 8px; border: 1px solid transparent; border-radius: 6px; color: var(--muted); font-size: 12px; }
.levels button[aria-pressed=true] { background: #eef0ff; border-color: #dfe3ff; color: var(--accent); font-weight: 600; }
.log-tools input { flex: 1 1 140px; min-width: 0; height: 28px; padding: 0 8px; border: 1px solid var(--line); border-radius: 7px; }
.logs { max-height: 240px; overflow: auto; margin: 0; padding: 6px 8px; list-style: none; border-radius: 8px; background: #f6f8fc;
  font: 12px/1.6 ui-monospace, Consolas, 'Microsoft YaHei UI', monospace; user-select: text; }
.logs li { display: flex; gap: 8px; min-width: 0; }
.logs time { color: var(--muted); flex: none; }
.logs b { flex: none; width: 44px; font-weight: 600; color: #4b5b78; }
.logs .target { flex: none; color: #5159b8; }
.logs .message { min-width: 0; overflow-wrap: anywhere; }
.level-warn b, .level-warn .message { color: #a5610a; }
.level-error b, .level-error .message { color: #cc2940; }
.level-debug { opacity: .75; }
.empty-log { justify-content: center; padding: 8px 0; }
@media (max-width: 800px) {
  .monitor-grid { grid-template-columns: minmax(0, 1fr); }
}
</style>
