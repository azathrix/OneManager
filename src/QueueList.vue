<script setup lang="ts">
import { computed, ref } from 'vue'
import { ArrowDown, ArrowUp, ChevronDown, CircleCheck, CircleDashed, CircleX, GripVertical, LoaderCircle, ListOrdered, MessageSquare, RotateCcw } from '@lucide/vue'
import { game, isActive, taskSummary, weekdays, runLabel, statusLabel, type Group, type Item, type Outcome, type Plugin, type Run } from './model'
import GameIcon from './GameIcon.vue'

const props = defineProps<{ group: Group; weekday: number; plugins: Plugin[]; run?: Run; disabled: boolean }>()
const emit = defineEmits<{ save: [group: Group] }>()
const drag = ref(-1)
const over = ref(-1)
const live = computed(() => props.group.mode === 'live')
const latestAttempt = computed(() => props.run?.attempts.at(-1))
const latestTaskName = computed(() => {
  const item = snapshotItem(latestAttempt.value?.gameId)
  return item?.profileName || taskSummary(props.plugins, item) || '任务不可用'
})
const rows = computed(() => props.group.items.map(item => ({ item, attempt: lastAttempt(item) })))

function move(from: number, to: number) {
  if (props.disabled || from < 0 || from === to || to < 0 || to >= props.group.items.length) return
  const items = props.group.items.slice()
  items.splice(to, 0, ...items.splice(from, 1))
  emit('save', { ...props.group, items })
}
function onDrop(to: number) {
  move(drag.value, to)
  drag.value = over.value = -1
}
function setOutcome(index: number, e: Event) {
  const outcome = (e.target as HTMLSelectElement).value as Outcome
  const items = props.group.items.slice()
  items[index] = { ...items[index], outcome }
  emit('save', { ...props.group, items })
}
function snapshotItem(gameId?: string) {
  return props.run?.group.items.find(item => item.gameId === gameId)
}
function lastAttempt(item: Item) {
  const previous = snapshotItem(item.gameId)
  if (live.value && (!item.profileId || previous?.profileId !== item.profileId ||
      JSON.stringify(previous.config) !== JSON.stringify(item.config))) return
  return props.run?.attempts.filter(attempt => attempt.gameId === item.gameId).at(-1)
}
</script>

<template>
  <section class="queue">
    <div v-if="live && run" class="progress" role="status" aria-atomic="true">
      <div class="flex progress-title">
        <LoaderCircle v-if="isActive(run)" class="spin"/>
        <MessageSquare v-else/>
        <b>{{ isActive(run) ? '当前运行' : '上次运行' }} · {{ runLabel(run) }}</b>
      </div>
      <p v-if="latestAttempt?.message || isActive(run)" data-testid="live-message">
        <span v-if="latestAttempt">{{ game(latestAttempt.gameId).title }} · {{ latestTaskName }} · </span>{{
        latestAttempt?.message || '等待插件报告进度…'
      }}</p>
    </div>
    <header class="flex">
      <ListOrdered :size="19"/><h2>执行顺序</h2><span class="count">{{ group.items.length }}</span>
      <small class="push">{{ disabled ? '按已保存的顺序执行' : '拖动序号排序，前一款结束后自动开始下一款' }}</small>
    </header>
    <div class="grid thead">
      <span>序号</span><span>游戏</span><span>{{ live ? isActive(run) ? '本轮任务表' : weekdays[weekday - 1] + '任务表' : '模拟情形' }}</span><span>{{ run?.finishedAt ? '上次结果' : '运行状态' }}</span><span>排序</span>
    </div>
    <TransitionGroup tag="div" name="row">
      <div v-for="({ item, attempt }, i) in rows" :key="item.gameId"
        data-testid="game-row" :data-game-id="item.gameId" class="grid row"
        :class="{ over: over === i && drag !== i, dragging: drag === i, live: attempt?.status === 'running' }"
        @dragover.prevent="over = drag >= 0 ? i : -1" @drop.prevent="onDrop(i)">
        <div class="grip flex" :draggable="!disabled" :title="disabled ? '' : '拖动排序'"
          @dragstart="drag = i; $event.dataTransfer?.setData('text/plain', item.gameId)"
          @dragend="drag = over = -1">
          <GripVertical :size="16"/>{{ (i + 1).toString().padStart(2, '0') }}
        </div>
        <div class="identity flex">
          <GameIcon :id="item.gameId"/>
          <div class="truncate"><b>{{ game(item.gameId).title }}</b>
            <small class="truncate">{{ game(item.gameId).en }}</small>
          </div>
        </div>
        <div v-if="live" class="task-title truncate" data-testid="queue-task" :title="taskSummary(plugins, item)">
          {{ item.profileName ?? '请选择任务表' }}
          <small class="truncate">{{ taskSummary(plugins, item) }}</small>
        </div>
        <div v-else class="scenario">
          <select :value="item.outcome" data-testid="outcome" :disabled="disabled"
            :aria-label="game(item.gameId).title + '模拟情形'" @change="setOutcome(i, $event)">
            <option value="success">正常完成</option>
            <option value="failOnce">首次失败</option>
            <option value="fail">持续失败</option>
          </select><ChevronDown :size="14"/>
        </div>
        <div class="state flex" :class="attempt?.status" data-testid="queue-result">
          <template v-if="attempt">
            <LoaderCircle v-if="attempt.status === 'running'" class="spin"/>
            <CircleCheck v-else-if="attempt.status === 'success'"/>
            <CircleX v-else/>
            {{ statusLabel(attempt.status, group.mode) }}
            <small v-if="attempt.number > 1" class="flex" title="已重试次数">
              <RotateCcw :size="12"/>{{ attempt.number - 1 }}
            </small>
          </template>
          <template v-else><CircleDashed/>{{ !run ? '暂无记录' : run.finishedAt ? '未执行' : '等待中' }}</template>
        </div>
        <div class="arrows flex">
          <button class="icon-btn" data-testid="move-up" :disabled="!i || disabled"
            :aria-label="'上移' + game(item.gameId).title" @click="move(i, i-1)"><ArrowUp/></button>
          <button class="icon-btn" data-testid="move-down" :disabled="i===group.items.length-1 || disabled"
            :aria-label="'下移' + game(item.gameId).title" @click="move(i, i+1)"><ArrowDown/></button>
        </div>
      </div>
    </TransitionGroup>
  </section>
</template>

<style scoped>
.queue { margin-top: 18px; background: white; padding: 20px 22px 14px; border: 1px solid var(--line); border-radius: 13px; box-shadow: var(--shadow); }
.task-title small { display: block; margin-top: 4px; }
.progress p { white-space: pre-line; }
.progress { border: 1px solid #c4ddfd; background: #f3f8ff; padding: 13px 16px; border-radius: 12px; margin-bottom: 21px; }
.progress-title { gap: 8px; color: #125dae; }
.progress p { margin: 7px 0 0; line-height: 1.5; color: #384b67; overflow-wrap: anywhere; user-select: text; }
header { gap: 9px; margin-bottom: 14px; }
header > svg { color: var(--lavender); }
.count { background: #e6f4ff; color: #086ad8; padding: 1px 8px; font-weight: 600; font-size: 12px; border-radius: 6px; }
.grid { display: grid; grid-template-columns: 9% minmax(144px, 1fr) 22% 22% 68px; align-items: center; padding-inline: 18px; }
.thead { height: 36px; background: #f6f8fb; font-size: 12px; color: var(--muted); border-radius: 6px; }
.thead :first-child { padding-left: 16px; }
.thead :last-child { text-align: center; }
.row {
  height: clamp(58px, 8.45vh, 70px); background: var(--surface);
  border-bottom: 1px solid var(--line);
}
.row:hover { background: #f8fafe; }
.row-move { transition: transform .19s ease; }
.row.live, .row.over { background: #eaf5ff; box-shadow: inset 0 0 0 1px #69b1ff; }
.dragging { opacity: .45; }
.grip { font-weight: 500; gap: 7px; color: #63718a; height: 100%; font-size: 13px; font-variant-numeric: tabular-nums; }
.grip[draggable=true] { cursor: grab; }
.grip svg { color: #a2afc1; }
.identity { gap: 12px; padding-right: 10px; }
.identity b { font-weight: 600; }
.identity small { display: block; font-size: 11px; margin-top: 2px; letter-spacing: .1px; }
.scenario { width: 112px; position: relative; }
.scenario select {
  border: 1px solid #d6dce5; width: 100%; border-radius: 7px; background: #fff; color: #34445b;
  height: 32px; font-size: 13px; appearance: none; padding: 0 11px;
}
.scenario select:not(:disabled):hover { border-color: #1677ff; }
.scenario svg { position: absolute; right: 9px; top: 9px; pointer-events: none; color: #7988a0; }
.task-title { padding-right: 9px; font-size: 13px; color: #34445b; }
.state { gap: 7px; font-size: 13px; }
.state small { gap: 3px; color: inherit; }
.arrows { justify-content: center; }
.arrows button { width: 30px; }
.arrows button:disabled { opacity: .25; }
@media(max-width: 1000px) {
  .queue { padding-inline: 14px; }
  .grid { padding-inline: 11px; grid-template-columns: 54px minmax(142px, 1fr) 125px 120px 58px; }
  .identity { gap: 8px; }
  .game-icon { width: 33px; }
  .identity b { font-size: 13px; }
}
</style>
