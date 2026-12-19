<script setup lang="ts">
import { computed } from 'vue'
import { CalendarClock, ChevronDown, ChevronRight, Play, Square } from '@lucide/vue'
import { attemptIndex, coverFor, game, resolveGroup, statusLabel, stepRows, weekdays, type Group, type Item, type LiveState, type Plugin, type Profile, type Run } from './model'
import GameIcon from './GameIcon.vue'
import HistoryView from './HistoryView.vue'
import ManualQueue from './ManualQueue.vue'
import LiveMonitor from './plugins/LiveMonitor.vue'

const props = defineProps<{
  groups: Group[]; profiles: Profile[]; plugins: Plugin[]; runs: Run[]; active?: Run
  current?: Group; ready: boolean; busy: boolean; cancelling: boolean; today: number; installed: Plugin[]
  live: LiveState; pausing?: boolean
}>()
const emit = defineEmits<{
  reportsCleared: []; select: [id: string]; games: []; schedule: []; cancel: [id: string]; run: [group: Group]
  manual: [profiles: Profile[]]; createTable: [gameId: string]; locate: [gameId: string, profileId?: string]
  pause: [id: string, paused: boolean]; preview: [enabled: boolean]; clearLive: []; openLogs: []
}>()
const resident = computed(() => props.active?.group.id.startsWith('resident:'))
const items = computed(() => props.active?.group.items ?? [])
const savedItems = computed(() => props.current ? resolveGroup(props.current, props.profiles, props.today)?.items : undefined)
const taskCount = (item: Item) => Array.isArray(item.config?.tasks) ? item.config.tasks.filter(row => row.enabled !== false).length : 1
const total = computed(() => items.value.reduce((sum, item) => sum + taskCount(item), 0))
const last = computed(() => props.active?.attempts.at(-1))
const index = computed(() => props.active && last.value ? attemptIndex(props.active, last.value) : 0)
const focus = computed(() => items.value[index.value])
const gameTitle = (id: string) => props.plugins.find(plugin => plugin.gameId === id)?.name ?? game(id).title
const artwork = computed(() => focus.value ? coverFor(focus.value.gameId) : '')
const message = computed(() => last.value?.status === 'running' ? last.value.message : '')
const rows = computed(() => focus.value ? stepRows(props.plugins, focus.value, last.value) : [])
const position = computed(() => rows.value.findIndex(r => r.result?.status === 'running'))
const step = computed(() => rows.value[position.value])
const progressNote = computed(() => {
  if (!step.value) return ''
  const note = step.value.result?.message || message.value
  return note?.replace(/^\d+\/\d+\s*/, '') === step.value.name ? '' : note
})
const next = computed(() => {
  const item = items.value[index.value + 1]
  return rows.value[position.value + 1]?.name ?? (item && gameTitle(item.gameId) + ' ' + (item.profileName || ''))
})
const completed = computed(() => {
  const run = props.active
  if (!run) return 0
  const done = new Set(run.attempts.filter(a => a.status === 'success').map(a => attemptIndex(run, a)))
  return items.value.reduce((n, item, i) => n + (done.has(i) ? taskCount(item) : 0), 0)
})
const showLiveMonitor = computed(() => {
  if (props.active && props.active.status === 'running') return true
  if (!props.live.logs.length && !props.live.error) return false
  const matching = props.runs.find(r => r.id === props.live.runId)
  return matching?.status !== 'cancelled'
})
</script>

<template>
  <div>
    <header class="top"><h1>控制台</h1><small>{{ weekdays[today - 1] }} · 本地时间</small></header>
    <section v-if="active" class="hero">
      <img v-if="artwork" :src="artwork" alt="">
      <div class="content">
        <div class="meta on"><i/>{{ statusLabel(active.status) }}{{ live.runId === active.id && live.paused ? '（已暂停）' : '' }} · {{ active.trigger === 'manual' ? '手动调度' : '定时调度' }}</div>
        <h2 class="truncate">{{ active.group.name }}</h2>
        <div v-if="focus" class="flex stage">
          <GameIcon :id="focus.gameId" :title="gameTitle(focus.gameId)"/><b>{{ gameTitle(focus.gameId) }}</b>
          <span class="truncate">{{ resident ? '常驻辅助' : focus.profileName || '旧版任务' }}</span><ChevronRight :size="13"/>
          <span class="truncate" :title="message" data-testid="live-message">{{ step?.name || message || '等待执行' }}</span>
        </div>
        <small v-if="progressNote" class="progress-note" data-testid="live-detail" aria-live="polite">{{ progressNote }}</small>
        <progress v-if="!resident" :value="completed + Math.max(0,position)" :max="total || 1" aria-label="任务进度"/>
        <div class="flex actions">
          <button class="btn danger" data-testid="cancel-run" :disabled="cancelling" @click="emit('cancel', active.id)">
            <Square :size="12" fill="currentColor"/>{{ resident ? '停止辅助' : '取消本轮' }}
          </button>
          <small v-if="resident" class="truncate">调度开始前自动停止</small>
          <small v-else class="truncate">
            {{ last && last.number > 1 ? '重试 ' + (last.number - 1) + ' · ' : '' }}
            {{ step ? '表内第 ' + (position + 1) + ' / ' + rows.length + ' 项' : '已完成 ' + completed + ' / ' + total + ' 项' }}
            {{ next ? ' · 下一步 ' + next : '' }}
          </small>
        </div>
      </div>
    </section>
    <LiveMonitor v-if="showLiveMonitor"
      :run-id="active && active.status === 'running' ? active.id : live.runId"
      :running="Boolean(active && active.status === 'running')"
      :live="live" :pausing="pausing"
      @pause="active && emit('pause', active.id, $event)"
      @preview="emit('preview', $event)"
      @clear="emit('clearLive')"
      @open-logs="emit('openLogs')"/>
    <ManualQueue v-if="ready" :profiles="profiles" :installed="installed" :busy="busy"
      @run="emit('manual', $event)" @games="emit('games')" @create-table="emit('createTable', $event)"/>
    <p v-else class="loading" role="status">正在读取任务表…</p>
    <section v-if="current && (!active || resident)" class="saved-schedules" aria-labelledby="saved-schedule-title">
      <div class="schedule-icon"><CalendarClock :size="19"/></div>
      <div class="saved-title">
        <h2 id="saved-schedule-title">已保存的调度表</h2>
        <span data-testid="group-clock">{{ current.enabled ? '定时 ' + current.time : '定时关闭' }}</span>
      </div>
      <label class="saved-choice">
        <span class="truncate" data-testid="group-title" aria-hidden="true">{{ current.name }}</span><ChevronDown :size="14"/>
        <select aria-label="选择调度表" data-testid="dashboard-select" :value="current.id"
          @change="emit('select', ($event.target as HTMLSelectElement).value)">
          <option v-for="group in groups" :key="group.id" :value="group.id">{{ group.name }}</option>
        </select>
      </label>
      <div class="saved-actions">
        <button type="button" class="btn secondary" data-testid="run-group" :disabled="busy || !savedItems?.length" @click="emit('run', current)">
          <Play :size="14"/>立即运行
        </button>
        <button type="button" class="text-action" @click="emit('schedule')">管理调度表<ChevronRight :size="15"/></button>
      </div>
      <p v-if="!savedItems?.length" class="saved-note">{{ savedItems ? '今天没有安排任务' : '请检查任务表引用' }}</p>
    </section>
    <HistoryView @reports-cleared="emit('reportsCleared')" :runs="runs" :plugins="plugins" :busy="busy" :cancelling="cancelling" @cancel="emit('cancel',$event)"
      @locate="(gameId,id) => emit('locate',gameId,id)"/>
  </div>
</template>

<style scoped>
.hero { position: relative; margin-bottom: 14px; background: linear-gradient(100deg,#f2f5ff,#e4e9ff); border-radius: 17px; overflow: hidden; color: #212c58; }
.hero > img { position: absolute; right: 0; width: 60%; height: 100%; object-fit: cover; object-position: 74% 42%; mask-image: linear-gradient(100deg,transparent 5%,#0001 27%,black 70%); }
.content { position: relative; width: 59%; padding: 24px 28px; min-height: 220px; display: flex; flex-direction: column; align-items: flex-start; justify-content: center; animation: enter .2s ease-out; }
.meta, .stage { color: #3e4f76; font-size: 13px; gap: 9px; }
.meta { display: flex; align-items: center; font-size: 12px; }
.meta i { width: 7px; height: 7px; background: #12ad83; border-radius: 50%; box-shadow: 0 0 0 3px #12ad8328; margin-left: 3px; }
.on i { background: var(--accent); box-shadow: 0 0 0 3px #5159cd33; }
.content h2 { max-width: 100%; margin: 10px 0; font-size: 22px; font-weight: 700; }
.actions { margin-top: 20px; gap: 11px; max-width: 100%; }
.actions .btn { flex-shrink: 0; height: 40px; border-radius: 10px; padding-inline: 17px; gap: 9px; }
.stage { max-width: 100%; }
.stage b { flex-shrink: 0; }
.progress-note { margin-top: 7px; font-size: 12px; line-height: 1.5; color: #3e4f76; overflow-wrap: anywhere; }
.game-icon { width: 28px; border-radius: 8px; }
progress { width: min(100%,375px); height: 5px; margin-top: 13px; border: none; appearance: none; }
progress::-webkit-progress-bar { background: #dae0f4; border-radius: 5px; }
progress::-webkit-progress-value { background: var(--accent); border-radius: 5px; transition: width .25s; }
.loading { color: var(--muted); margin-block: 12px; }
.saved-schedules { display: grid; grid-template-columns: auto auto minmax(140px, 1fr) auto; align-items: center; gap: 8px 12px; margin-top: 14px; padding: 12px 16px; border: 1px solid var(--line); border-radius: 12px; box-shadow: var(--shadow); }
.schedule-icon { display: grid; place-items: center; width: 36px; height: 36px; border-radius: 9px; background: #f0f2fb; color: #5159b8; }
.saved-title h2 { font-size: 14px; }
.saved-title span, .saved-note { color: var(--muted); font-size: 12px; }
.saved-choice { display: flex; align-items: center; justify-content: space-between; position: relative; gap: 8px; min-width: 0; height: 34px; padding-inline: 9px; border: 1px solid var(--line); border-radius: 7px; }
.saved-choice:focus-within { outline: 2px solid #4096ff; outline-offset: 2px; }
.saved-choice select { position: absolute; inset: 0; width: 100%; opacity: 0; }
.saved-actions { display: flex; align-items: center; gap: 12px; }
.saved-actions .btn { height: 34px; }
.text-action { min-height: 34px; gap: 4px; color: var(--accent); font-size: 13px; white-space: nowrap; }
.text-action:hover { text-decoration: underline; }
.saved-note { grid-column: 3 / -1; margin: 0; }
@media (max-width: 800px) {
  .saved-schedules { grid-template-columns: auto auto minmax(0, 1fr); }
  .saved-actions, .saved-note { grid-column: 2 / -1; }
}
</style>
