<script setup lang="ts">
import { computed, onUnmounted, ref } from 'vue'
import { Activity, Pause, Play, ScrollText, Trash2 } from '@lucide/vue'
import type { LiveState } from '../model'

const props = defineProps<{ runId: string; live: LiveState; pausing?: boolean; running?: boolean }>()
const emit = defineEmits<{ pause: [paused: boolean]; preview: [enabled: boolean]; clear: []; openLogs: [] }>()

const open = ref(false)

// 宿主只保留最近一次运行的数据，runId 不符时视为尚无数据。
const state = computed<LiveState>(() => props.live.runId === props.runId ? props.live
  : { runId: props.runId, logs: [], vars: [], paused: false, error: '' })
const errorCount = computed(() => state.value.logs.filter(entry => normalLevel(entry.level) === 'error').length)
const latestLog = computed(() => state.value.logs.at(-1))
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
</script>

<template>
  <details class="live-monitor" data-testid="live-monitor" @toggle="toggle">
    <summary>
      <Activity :size="16"/><span>实时监视 · 画面与变量</span>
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
        <button type="button" class="btn outline" data-testid="open-logs-tab" @click="emit('openLogs')">
          <ScrollText :size="14"/>查看运行日志（{{ state.logs.length }}）
        </button>
        <button v-if="running === false" type="button" class="btn outline" data-testid="live-clear" @click="emit('clear')">
          <Trash2 :size="14"/>清空监视
        </button>
        <small class="muted">{{ running === false ? '运行已结束，完整步骤可前往「运行日志」查看。' : '暂停会在当前步骤的安全检查点生效，取消仍可随时进行。' }}</small>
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
@media (max-width: 800px) {
  .monitor-grid { grid-template-columns: minmax(0, 1fr); }
}
</style>
