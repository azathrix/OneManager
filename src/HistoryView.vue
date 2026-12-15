<script setup lang="ts">
import { ref, watch } from 'vue'
import { ChevronDown, History, Timer } from '@lucide/vue'
import { game, isActive, labels, runLabel, type Run } from './model'
import GameIcon from './GameIcon.vue'

const props = defineProps<{ runs: Run[]; busy: boolean; target?: string }>()
const emit = defineEmits<{ cancel: [id: string] }>()
const opened = ref<string>()
let revealed = false
const modeLabels = { rehearsal: '演练' }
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
  <header class="top"><h1>运行记录</h1><small>演练模式 · 最近 30 条已结束的记录</small></header>
  <div v-if="!runs.length" class="empty">
    <History :size="38"/><h2>暂无演练记录</h2><p>启动任务组后，可以在这里查看每一次尝试。</p>
  </div>
  <section v-for="r in runs" :key="r.id" :ref="el => revealTarget(el, r.id)">
    <button class="summary" :aria-expanded="opened === r.id" @click="opened = opened === r.id ? undefined : r.id">
      <Timer :size="20"/>
      <div class="truncate">{{ r.group.name }}
        <small>{{ new Date(r.createdAt).toLocaleDateString('zh-CN') }} {{ format(r.createdAt) }} · {{ r.trigger === 'manual' ? '手动' : '定时' }}{{ modeLabels[r.mode] }}</small>
      </div>
      <span class="push" :class="r.status">{{ runLabel(r) }}</span>
      <ChevronDown :class="{ flip: opened === r.id }"/>
    </button>
    <div v-if="opened === r.id" class="details">
      <div class="flex meta">
        {{ r.group.items.length }} 款游戏 · 每款最多重试 {{ r.group.retries }} 次
        <button v-if="isActive(r)" class="push failed" :disabled="busy" @click="emit('cancel',r.id)">取消演练</button>
      </div>
      <div v-for="(attempt, i) in r.attempts" :key="i" class="attempt flex" data-testid="attempt-row">
        <small>{{ format(attempt.startedAt) }}</small>
        <GameIcon :id="attempt.gameId"/>{{ game(attempt.gameId).title }}
        <span class="push">{{ attempt.number > 1 ? '重试 ' + (attempt.number-1) : '首次执行' }}</span>
        <span :class="attempt.status">{{ labels[attempt.status] }}</span>
      </div>
    </div>
  </section>
</template>
<style scoped>
section { border: 1px solid var(--line); border-radius: 14px; background: var(--surface); margin-bottom: 12px; }
.summary { width: 100%; padding: 18px 20px; gap: 16px; text-align: left; font-size: 16px; }
.summary svg { color: var(--lavender); }
.summary small { display: block; margin-top: 5px; }
.summary span, .details { font-size: 13px; }
.flip { transform: rotate(180deg); }
.details { margin: 0 20px; padding: 14px 0; border-top: 1px solid var(--line); }
.meta { color: var(--muted); margin-bottom: 8px; }
.attempt { gap: 14px; padding: 8px 0; }
.game-icon { width: 30px; border-radius: 8px; }
.attempt span:not(.game-icon) { width: 76px; text-align: right; }
</style>
