<script setup lang="ts">
import { ref, watch } from 'vue'
import { ChevronDown, History, Timer } from '@lucide/vue'
import { game, isActive, taskSummary, runLabel, statusLabel, type Plugin, type Run } from './model'
import RunPlan from './RunPlan.vue'
import GameIcon from './GameIcon.vue'

const props = defineProps<{ runs: Run[]; plugins: Plugin[]; busy: boolean; target?: string }>()
const emit = defineEmits<{ cancel: [id: string] }>()
const opened = ref<string>()
let revealed = false
function triggerLabel(trigger: Run['trigger']) {
  return trigger === 'manual' ? '手动真实运行' : '定时真实运行'
}
function taskName(run: Run, gameId: string) {
  const item = run.group.items.find(item => item.gameId === gameId)
  return [item?.profileName, taskSummary(props.plugins, item)].filter(Boolean).join(' · ')
}
watch(() => props.target, id => { opened.value = id ?? props.runs[0]?.id }, { immediate: true })
watch(() => props.runs, (runs, before) => {
  if (!before.length || (opened.value && !runs.some(r => r.id === opened.value))) {
    opened.value = runs[0]?.id
  }
})
function revealTarget(element: unknown, id: string) {
  if (!revealed && id === props.target && element instanceof HTMLElement) {
    revealed = true
    element.scrollIntoView({ block: 'nearest' })
  }
}
function format(ms: number) {
  return new Date(ms).toLocaleTimeString('zh-CN', { hour12: false })
}
</script>
<template>
  <header class="top"><h1>运行记录</h1><small>最近 30 条已结束的记录</small></header>
  <div v-if="!runs.length" class="empty">
    <History :size="38"/><h2>暂无运行记录</h2><p>启动任务组后，可以在这里查看每一次尝试。</p>
  </div>
  <section v-for="r in runs" :key="r.id" :ref="el => revealTarget(el, r.id)">
    <button class="summary" :aria-expanded="opened === r.id" @click="opened = opened === r.id ? undefined : r.id">
      <Timer :size="20"/>
      <div class="truncate">{{ r.group.name }}
        <small>{{ new Date(r.createdAt).toLocaleDateString('zh-CN') }} {{ format(r.createdAt) }} · {{ triggerLabel(r.trigger) }}</small>
      </div>
      <span class="push" :class="r.status">{{ runLabel(r) }}</span>
      <ChevronDown :class="{ flip: opened === r.id }"/>
    </button>
    <div v-if="opened === r.id" class="details">
      <div class="flex meta">
        {{ r.group.items.length }} 款游戏 · 每款最多重试 {{ r.group.retries }} 次
        <button v-if="isActive(r)" class="push failed" :disabled="busy" @click="emit('cancel',r.id)">
          取消运行
        </button>
      </div>
      <details><summary>查看当次任务表和参数</summary>
        <RunPlan :items="r.group.items" :plugins="plugins"/>
      </details>
      <div v-for="(attempt, i) in r.attempts" :key="i" class="attempt" data-testid="attempt-row">
        <div class="flex attempt-heading">
          <small>{{ format(attempt.startedAt) }}</small>
          <GameIcon :id="attempt.gameId"/>
          <div>{{ game(attempt.gameId).title }}
            <small class="task-name">{{ taskName(r, attempt.gameId) }}</small>
          </div>
          <span class="push">{{ attempt.number > 1 ? '重试 ' + (attempt.number-1) : '首次执行' }}</span>
          <span :class="attempt.status">{{ statusLabel(attempt.status) }}</span>
        </div>
        <p v-if="attempt.message" class="attempt-message" data-testid="attempt-message">{{ attempt.message }}</p>
      </div>
    </div>
  </section>
</template>
<style scoped>
summary { cursor: pointer; color: var(--accent); margin: 8px 0; }
section { border: 1px solid var(--line); border-radius: 14px; background: var(--surface); margin-bottom: 12px; }
.summary { width: 100%; padding: 18px 20px; gap: 16px; text-align: left; font-size: 16px; }
.summary svg { color: var(--lavender); }
.summary small { display: block; margin-top: 5px; }
.summary span, .details { font-size: 13px; }
.flip { transform: rotate(180deg); }
.details { margin: 0 20px; padding: 14px 0; border-top: 1px solid var(--line); }
.meta { color: var(--muted); margin-bottom: 8px; }
.attempt { padding: 8px 0; }
.attempt-heading { gap: 14px; }
.attempt-heading > div { min-width: 0; }
.attempt-heading > span { flex-shrink: 0; }
.task-name { display: block; overflow-wrap: anywhere; margin-top: 3px; }
.attempt-message { white-space: pre-line; color: #405269; overflow-wrap: anywhere; user-select: text; line-height: 1.5; margin: 7px 0 0 70px; }
.game-icon { width: 30px; border-radius: 8px; }
.attempt span:not(.game-icon) { width: 76px; text-align: right; }
</style>
