<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { ArrowDownToLine, Copy, Pause, Play, ScrollText, Trash2 } from '@lucide/vue'
import type { LiveState } from './model'

const props = defineProps<{
  live: LiveState
  running: boolean
  activeTitle?: string
  pausing?: boolean
}>()
const emit = defineEmits<{
  pause: [paused: boolean]
  clear: []
}>()

const level = ref('')
const query = ref('')
const follow = ref(true)
const copied = ref(false)
const logBox = ref<HTMLElement>()
const levels = [
  ['', '全部'],
  ['debug', '调试'],
  ['info', '信息'],
  ['warn', '警告'],
  ['error', '错误'],
] as const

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

const levelCounts = computed(() => {
  const counts: Record<string, number> = { '': props.live.logs.length, debug: 0, info: 0, warn: 0, error: 0 }
  for (const entry of props.live.logs) {
    const lv = normalLevel(entry.level)
    counts[lv] = (counts[lv] ?? 0) + 1
  }
  return counts
})

const logs = computed(() => {
  const search = query.value.trim().toLowerCase()
  return props.live.logs.filter(entry =>
    (!level.value || normalLevel(entry.level) === level.value) &&
    (!search || (entry.message + ' ' + entry.target).toLowerCase().includes(search))
  )
})

async function copyLogs() {
  const text = logs.value.map(entry =>
    `[${time(entry.tsMs)}][${normalLevel(entry.level).toUpperCase()}]${entry.target ? `[${entry.target}]` : ''} ${entry.message}`
  ).join('\n')
  try {
    await navigator.clipboard.writeText(text)
    copied.value = true
    window.setTimeout(() => { copied.value = false }, 1500)
  } catch {
    // 剪贴板受限时静默
  }
}

function onScroll() {
  const box = logBox.value
  if (!box) return
  follow.value = box.scrollHeight - box.scrollTop - box.clientHeight < 28
}

function scrollToBottom() {
  follow.value = true
  const box = logBox.value
  if (box) box.scrollTop = box.scrollHeight
}

watch(() => props.live.logs.at(-1)?.seq, async () => {
  if (!follow.value) return
  await nextTick()
  const box = logBox.value
  if (box) box.scrollTop = box.scrollHeight
})
</script>

<template>
  <section class="logs-page" data-testid="logs-view" aria-labelledby="logs-page-title">
    <header class="top">
      <div class="title-wrap">
        <h1 id="logs-page-title">运行日志</h1>
        <span class="status-pill" :class="running ? (live.paused ? 'paused' : 'running') : 'idle'">
          {{ running ? (live.paused ? '已暂停' : '运行中') : '空闲' }}
        </span>
        <small v-if="activeTitle" class="active-name truncate">{{ activeTitle }}</small>
      </div>
      <div class="head-actions">
        <button v-if="running" type="button" class="btn secondary" data-testid="logs-pause" :disabled="pausing"
          @click="emit('pause', !live.paused)">
          <component :is="live.paused ? Play : Pause" :size="14"/>{{ live.paused ? '恢复运行' : '暂停运行' }}
        </button>
        <button type="button" class="btn secondary" :aria-pressed="follow" @click="follow ? (follow = false) : scrollToBottom()">
          <ArrowDownToLine :size="14"/>{{ follow ? '跟随底部' : '已暂停滚动' }}
        </button>
        <button type="button" class="btn secondary" data-testid="live-copy" :disabled="!logs.length" @click="copyLogs">
          <Copy :size="14"/>{{ copied ? '已复制' : '复制日志' }}
        </button>
        <button type="button" class="btn secondary" data-testid="logs-clear" :disabled="running || (!live.logs.length && !live.error)"
          @click="emit('clear')">
          <Trash2 :size="14"/>清空日志
        </button>
      </div>
    </header>

    <p v-if="live.error" class="failed error-banner" role="alert">{{ live.error }}</p>

    <div class="console-card">
      <div class="toolbar">
        <div class="levels" role="group" aria-label="日志级别">
          <button v-for="[value, name] in levels" :key="value" type="button" :aria-pressed="level === value"
            :data-testid="'live-level-' + (value || 'all')" @click="level = value">
            {{ name }}<small v-if="levelCounts[value]">{{ levelCounts[value] }}</small>
          </button>
        </div>
        <input v-model="query" type="search" placeholder="筛选步骤、关键字或报错信息…" aria-label="筛选日志" data-testid="live-log-filter">
      </div>

      <ol ref="logBox" class="logs" data-testid="live-logs" aria-live="off" @scroll.passive="onScroll">
        <li v-for="entry in logs" :key="entry.seq" :class="'level-' + normalLevel(entry.level)">
          <time>{{ time(entry.tsMs) }}</time>
          <b>{{ normalLevel(entry.level).toUpperCase() }}</b>
          <span v-if="entry.target" class="target">{{ entry.target }}</span>
          <span class="message">{{ entry.message }}</span>
        </li>
        <li v-if="!logs.length" class="empty-log">
          <ScrollText :size="20"/>
          <span>{{ live.logs.length ? '没有匹配筛选条件的日志。' : '暂无实时运行日志。任务或调试桥接启动后会在此逐条输出每一步动作与识别状态。' }}</span>
        </li>
      </ol>
    </div>
  </section>
</template>

<style scoped>
.logs-page { display: grid; gap: 12px; }
.top { display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 12px; }
.title-wrap { display: flex; align-items: center; gap: 10px; min-width: 0; }
.status-pill { flex: none; padding: 2px 9px; border-radius: 999px; font-size: 12px; font-weight: 600; }
.status-pill.running { background: #eef0ff; color: var(--accent); }
.status-pill.paused { background: #fff3dc; color: #a5610a; }
.status-pill.idle { background: #f1f4fa; color: #5b6982; }
.active-name { max-width: 380px; color: var(--muted); font-size: 12px; }
.head-actions { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; }
.head-actions .btn { height: 32px; }
.head-actions .btn[aria-pressed=true] { border-color: #c8cff8; background: #f3f5ff; color: var(--accent); }
.error-banner { margin: 0; padding: 9px 12px; border-radius: 9px; background: #fff1f3; }
.console-card { display: grid; grid-template-rows: auto minmax(0, 1fr); background: #fff; border: 1px solid var(--line); border-radius: 13px; box-shadow: var(--shadow); overflow: hidden; }
.toolbar { display: flex; align-items: center; flex-wrap: wrap; gap: 8px 12px; padding: 10px 14px; border-bottom: 1px solid var(--line); background: #fafbfe; }
.levels { display: flex; flex-wrap: wrap; gap: 4px; }
.levels button { display: inline-flex; align-items: center; gap: 5px; min-height: 28px; padding: 2px 9px; border: 1px solid transparent; border-radius: 7px; color: var(--muted); font-size: 12px; }
.levels button small { padding: 0 5px; border-radius: 999px; background: #eceff7; color: #4d5d79; font-size: 11px; font-variant-numeric: tabular-nums; }
.levels button[aria-pressed=true] { background: #eef0ff; border-color: #dfe3ff; color: var(--accent); font-weight: 600; }
.levels button[aria-pressed=true] small { background: #dfe3ff; color: var(--accent); }
.toolbar input { flex: 1 1 200px; min-width: 0; height: 30px; padding: 0 10px; border: 1px solid var(--line); border-radius: 7px; background: #fff; }
.logs { height: calc(100vh - 215px); min-height: 360px; overflow: auto; margin: 0; padding: 10px 14px; list-style: none; background: #f7f9fd;
  font: 12.5px/1.68 ui-monospace, 'Cascadia Mono', Consolas, 'Microsoft YaHei UI', monospace; user-select: text; }
.logs li { display: flex; gap: 10px; min-width: 0; padding: 1px 4px; border-radius: 4px; }
.logs li:hover:not(.empty-log) { background: #eef2fb; }
.logs time { color: var(--muted); flex: none; font-variant-numeric: tabular-nums; }
.logs b { flex: none; width: 46px; font-weight: 600; color: #4b5b78; }
.logs .target { flex: none; color: #5159b8; }
.logs .message { min-width: 0; overflow-wrap: anywhere; color: #24324b; }
.level-warn b, .level-warn .message { color: #a5610a; }
.level-error { background: #fff4f6; }
.level-error b, .level-error .message { color: #c7253e; }
.level-debug { opacity: .76; }
.empty-log { height: 100%; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 8px; color: var(--muted); text-align: center; font-family: inherit; }
</style>
