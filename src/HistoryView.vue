<script setup lang="ts">
import { computed, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { Trash2, ChevronRight, History, Check, TriangleAlert, CircleSlash, Clock3 } from '@lucide/vue'
import { attemptIndex, game, isActive, stepRows, taskSummary, runLabel, statusLabel, type Attempt, type Plugin, type Run } from './model'
import RunPlan from './RunPlan.vue'
import GameIcon from './GameIcon.vue'

const props = defineProps<{ runs: Run[]; plugins: Plugin[]; busy: boolean; cancelling: boolean }>()
const emit = defineEmits<{ reportsCleared: []; cancel: [id: string]; locate: [gameId: string, profileId?: string] }>()
const opened = ref<string>()
const filters = ['全部', '异常', '已取消']
const filter = ref(0)
const needsReview = (run: Run) => run.attempts.some(a => a.steps?.some(step => step.status === 'unknown'))
const visible = computed(() => props.runs.filter(r => {
  if (filter.value === 1) return r.status === 'failed' || r.status === 'interrupted' || needsReview(r)
  return filter.value === 0 || r.status === 'cancelled'
}))
const dialog = ref<HTMLDialogElement>()
const removing = ref(false)
const problem = ref('')
const selection = ref<string[]>([])
const title = ref('')
async function requestClear(run?: Run) {
  if (removing.value || props.busy) return
  removing.value = true
  problem.value = ''
  const index = filter.value
  try {
    selection.value = run ? [run.id] : await invoke<string[]>('report_ids', { filter: ['all','errors','cancelled'][index] })
    if (!selection.value.length) {
      problem.value = '当前筛选没有可清除的报告。'
      return
    }
    title.value = run ? '删除「' + run.group.name + '」的这条报告？' : '清除「' + filters[index] + '」中的 ' + selection.value.length + ' 条报告？'
    dialog.value?.showModal()
  } catch (err) {
    problem.value = String(err)
  } finally { removing.value = false }
}
async function clearReports() {
  if (removing.value) return
  removing.value = true
  try {
    await invoke('clear_reports', { ids: selection.value })
    if (opened.value && selection.value.includes(opened.value)) opened.value = undefined
    emit('reportsCleared')
  } catch (err) { problem.value = String(err) }
  finally {
    dialog.value?.close()
    removing.value = false
  }
}
function gameIds(run: Run) {
  return [...new Set(run.group.items.map(i => i.gameId))]
}
function snapshot(run: Run, attempt: Attempt) {
  return run.group.items[attemptIndex(run, attempt)]
}
function taskName(run: Run, attempt: Attempt) {
  const item = snapshot(run,attempt)
  return [item?.profileName, !attempt.steps?.length && taskSummary(props.plugins, item)].filter(Boolean).join(' · ')
}
function duration(run: Run) {
  if (run.finishedAt == null) return '—'
  const seconds = Math.max(0, Math.floor((run.finishedAt - run.createdAt) / 1000))
  if (!seconds) return '不足 1 秒'
  return (seconds >= 60 ? Math.floor(seconds / 60) + ' 分 ' : '') + seconds % 60 + ' 秒'
}
function startTime(ms: number) {
  const day = new Date(ms)
  const date = new Date().toDateString() === day.toDateString() ? '今天' : day.toLocaleDateString('zh-CN')
  return date + ' ' + format(ms).slice(0,5)
}
function format(ms: number) {
  return new Date(ms).toLocaleTimeString('zh-CN', { hour12: false })
}
</script>
<template>
  <header class="top">
    <h2>运行报告</h2>
    <div class="flex report-tools">
    <div class="flex filters">
      <button v-for="(label, i) in filters" :key="label" :aria-pressed="filter === i" @click="filter = i">{{ label }}</button>
    </div>
    <button class="flex clear" data-testid="clear-reports" v-if="runs.some(r => !isActive(r))" :disabled="busy || removing" @click="requestClear()">
      <Trash2 :size="14"/>{{ filter === 0 ? '清空报告' : '清除筛选结果' }}
    </button>
    </div>
  </header>
  <dialog ref="dialog" class="clear-dialog" aria-labelledby="clear-title" @cancel="removing && $event.preventDefault()">
    <h2 id="clear-title">{{ title }}</h2>
    <p>删除后无法恢复。{{ selection.length > 1 ? '包含更早的匹配记录。' : '' }}运行中和排队中的任务、任务表与定时安排均会保留。</p>
    <footer class="flex">
      <button autofocus class="btn secondary push" data-testid="reports-cancel" :disabled="removing" @click="dialog?.close()">取消</button>
      <button class="btn danger" data-testid="reports-confirm" :disabled="removing" @click="clearReports">确认删除</button>
    </footer>
  </dialog>
  <p v-if="problem" role="alert" class="failed">{{ problem }}</p>
  <div class="report">
    <div class="columns header"><span>调度表</span><span>开始时间</span><span>触发方式</span><span>用时</span><span>结果</span></div>
    <div v-if="!visible.length" class="no-results flex">
      <History :size="26"/>{{ runs.length ? '没有符合筛选条件的记录' : '暂无运行报告，首次调度后可在这里查看结果。' }}
    </div>
    <section v-for="r in visible" :key="r.id">
      <button class="columns summary" :aria-expanded="opened === r.id" @click="opened = opened === r.id ? undefined : r.id">
        <span class="flex name">
          <GameIcon v-for="id in gameIds(r).slice(0,3)" :id="id" :key="id"/>
          <b class="truncate">{{ r.group.name }}</b>
          <small v-if="needsReview(r)" class="review" data-testid="review-needed">待核对</small>
        </span>
        <span :title="new Date(r.createdAt).toLocaleString('zh-CN')">{{ startTime(r.createdAt) }}</span>
        <span>{{ r.trigger === 'manual' ? '手动' : '定时' }}</span>
        <span>{{ duration(r) }}</span>
        <span data-testid="run-status" class="result flex" :class="r.status">
          <component :is="r.status === 'success' ? Check : isActive(r) ? Clock3 : r.status === 'cancelled' ? CircleSlash : TriangleAlert" :size="13"/>
          {{ r.status === 'success' ? '已完成' : runLabel(r) }}
        </span>
        <ChevronRight :class="{ flip: opened === r.id }"/>
      </button>
    <div v-if="opened === r.id" class="details">
      <p v-if="needsReview(r)" class="review-warning">部分操作已发出，结果尚未确认。请先在游戏内核对奖励或消耗，再决定是否重跑。</p>
      <div class="flex meta">
        {{ r.trigger === 'manual' ? '手动真实运行' : '定时真实运行' }} · {{ gameIds(r).length }} 款游戏 · {{ r.group.items.length }} 张任务表 · 每款最多重试 {{ r.group.retries }} 次
        <button v-if="isActive(r)" class="push failed" :disabled="cancelling" @click="emit('cancel',r.id)">
          取消运行
        </button>
        <button v-else class="push flex clear" :disabled="busy || removing" data-testid="delete-report" @click="requestClear(r)"><Trash2 :size="14"/>删除报告</button>
      </div>
      <details><summary>查看当次任务表和参数</summary>
        <RunPlan :items="r.group.items" :plugins="plugins"/>
      </details>
      <div v-for="(attempt, i) in r.attempts" :key="i" class="attempt" data-testid="attempt-row">
        <div class="flex attempt-heading">
          <small>{{ format(attempt.startedAt) }}</small>
          <GameIcon :id="attempt.gameId"/>
          <div>{{ game(attempt.gameId).title }}
            <small class="task-name">{{ taskName(r,attempt) }}</small>
          </div>
          <span class="push">{{ attempt.number > 1 ? '重试 ' + (attempt.number-1) : '首次执行' }}</span>
          <span :class="attempt.status">{{ statusLabel(attempt.status) }}</span>
        </div>
        <template v-if="attempt.steps?.length && snapshot(r,attempt)">
          <ol class="step-list">
            <li v-for="row in stepRows(plugins, snapshot(r,attempt),attempt)" :key="row.id" data-testid="report-step">
              <div class="flex"><b>{{ row.name }}</b>
                <span v-if="row.result" :class="row.result.status">{{ statusLabel(row.result.status) }}</span>
                <span v-else class="muted">{{ attempt.status === 'running' ? '等待中' : '未执行' }}</span>
              </div>
              <p v-if="row.result?.message">{{ row.result.message }}</p>
            </li>
          </ol>
          <details v-if="attempt.message"><summary>原始记录</summary>
            <p class="attempt-message" data-testid="attempt-message">{{ attempt.message }}</p>
          </details>
        </template>
        <p v-else-if="attempt.message" class="attempt-message" data-testid="attempt-message">{{ attempt.message }}</p>
        <div v-if="['failed','interrupted'].includes(attempt.status)" class="fix flex">
          <button v-if="snapshot(r,attempt)?.profileId" :disabled="busy"
            @click="emit('locate',attempt.gameId,snapshot(r,attempt).profileId)">查看任务表</button>
          <button :disabled="busy" @click="emit('locate',attempt.gameId)">游戏设置</button>
        </div>
      </div>
      <template v-for="(item,i) in r.group.items" :key="i">
        <p v-if="!r.attempts.some(a => attemptIndex(r,a) === i)" class="muted" data-testid="queue-result">
          {{ game(item.gameId).title }} · {{ item.profileName }} · {{ isActive(r) ? '待执行' : '未执行' }}
        </p>
      </template>
    </div>
  </section>
  </div>
</template>
<style scoped>
.review { flex: none; padding: 2px 6px; background: #fff1d8; color: #844504; border-radius: 5px; font-weight: 600; }
.review-warning { margin: 0 0 12px; font-size: 13px; color: #844504; }
summary { cursor: pointer; color: var(--accent); margin: 8px 0; }
.top { margin-top: 6px; }
.report-tools, .clear-dialog footer { gap: 10px; }
.clear { gap: 5px; font-size: 12px; color: #596887; border-radius: 8px; padding: 7px 9px; }
.clear:hover:not(:disabled) { background:#fff0f2; color:#c42d46; }
.clear-dialog { width: min(430px, calc(100vw - 32px)); }
.clear-dialog p { line-height: 1.65; margin: 14px 0 20px; }
.filters { padding: 3px; gap: 2px; background: #f1f3f9; border-radius: 10px; }
.filters button { padding: 6px 14px; font-size: 12px; border-radius: 8px; color: #485473; }
.filters [aria-pressed=true] { color: var(--accent); font-weight: 600; background: white; box-shadow: var(--shadow); }
.report { border: 1px solid var(--line); border-radius: 14px; overflow: hidden; color: #405071; }
.columns { display: grid; grid-template-columns: minmax(0,2.2fr) 1.6fr 1fr 1fr 108px 16px; gap: 10px; align-items: center; padding: 0 18px; }
.header { background: #f7f8fc; height: 39px; font-size: 12px; color: var(--muted); }
.no-results { justify-content: center; min-height: 136px; gap: 12px; color: var(--muted); }
.summary { width: 100%; text-align: left; font-size: 13px; height: 59px; border-top: 1px solid var(--line); border-radius: 0; }
.summary:hover, .summary[aria-expanded=true] { background: #f8f9ff; }
.name { min-width: 0; color: #1e2a50; }
.name b { margin-left: 11px; }
.name .game-icon + .game-icon { margin-left: -9px; box-shadow: 0 0 0 2px white; }
.result { width: fit-content; gap: 4px; border-radius: 7px; background: color-mix(in srgb,currentColor 9%,white); font-size: 12px; padding: 5px 8px; }
.summary > svg { color: var(--muted); transition: transform .18s; }
.flip { transform: rotate(90deg); }
.details { font-size: 13px; animation: enter .18s ease-out; }
.details { margin: 0 20px; padding: 14px 0; border-top: 1px solid var(--line); }
.meta { color: var(--muted); margin-bottom: 8px; }
.attempt { padding: 8px 0; }
.step-list { margin: 10px 10px 0 46px; padding-left: 25px; }
.step-list li { padding: 5px 0; }
.step-list .flex, .fix { gap: 14px; }
.step-list p { margin: 4px 0; white-space: pre-line; overflow-wrap: anywhere; user-select: text; }
.unknown { color: #a5610a; }
.skipped { color: var(--muted); }
.fix { margin: 8px 0 0 70px; color: var(--accent); }
.fix button:hover { text-decoration: underline; }
.attempt-heading { gap: 14px; }
.attempt-heading > div { min-width: 0; }
.attempt-heading > span { flex-shrink: 0; }
.task-name { display: block; overflow-wrap: anywhere; margin-top: 3px; }
.attempt-message { white-space: pre-line; color: #405269; overflow-wrap: anywhere; user-select: text; line-height: 1.5; margin: 7px 0 0 70px; }
.game-icon { width: 30px; border-radius: 8px; }
.attempt span:not(.game-icon) { width: 76px; text-align: right; }
</style>
