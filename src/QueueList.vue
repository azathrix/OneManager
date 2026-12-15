<script setup lang="ts">
import { ref } from 'vue'
import { ArrowDown, ArrowUp, ChevronDown, CircleCheck, CircleDashed, CircleX, GripVertical, LoaderCircle, ListOrdered, RotateCcw } from '@lucide/vue'
import { game, labels, type Group, type Outcome, type Run } from './model'
import GameIcon from './GameIcon.vue'

const props = defineProps<{ group: Group; run?: Run; disabled: boolean }>()
const emit = defineEmits<{ save: [group: Group] }>()
const drag = ref(-1)
const over = ref(-1)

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
function last(id: string) {
  return props.run?.attempts.filter(a => a.gameId === id).at(-1)
}
</script>

<template>
  <section class="queue">
    <header class="flex">
      <ListOrdered :size="19"/><h2>执行顺序</h2><span class="count">{{ group.items.length }}</span>
      <small class="push">{{ disabled ? '按已保存的顺序执行' : '拖动排序，前一款结束后自动开始下一款' }}</small>
    </header>
    <div class="grid thead">
      <span>序号</span><span>游戏</span><span>模拟情形</span><span>{{ run?.finishedAt ? '上次结果' : '运行状态' }}</span><span>排序</span>
    </div>
    <TransitionGroup tag="div" name="row">
      <div v-for="(item, i) in group.items" :key="item.gameId"
        data-testid="game-row" :data-game-id="item.gameId" class="grid row"
        :class="{ over: over === i && drag !== i, dragging: drag === i, live: last(item.gameId)?.status === 'running' }"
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
        <div class="scenario">
          <select :value="item.outcome" data-testid="outcome" :disabled="disabled"
            :aria-label="game(item.gameId).title + '模拟情形'" @change="setOutcome(i, $event)">
            <option value="success">正常完成</option>
            <option value="failOnce">首次失败</option>
            <option value="fail">持续失败</option>
          </select><ChevronDown :size="14"/>
        </div>
        <div class="state flex" :class="last(item.gameId)?.status">
          <template v-if="last(item.gameId)">
            <LoaderCircle v-if="last(item.gameId)?.status === 'running'" class="spin"/>
            <CircleCheck v-else-if="last(item.gameId)?.status === 'success'"/>
            <CircleX v-else/>
            {{ labels[last(item.gameId)!.status] }}
            <small v-if="last(item.gameId)!.number > 1" class="flex" title="已重试次数">
              <RotateCcw :size="12"/>{{ last(item.gameId)!.number - 1 }}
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
.queue { margin-top: 25px; }
header { gap: 9px; margin-bottom: 14px; }
header > svg { color: var(--lavender); }
.count { background: #292738; color: #bfb6ef; padding: 1px 8px; font-weight: 600; font-size: 12px; border-radius: 6px; }
.grid { display: grid; grid-template-columns: 9% minmax(144px, 1fr) 22% 22% 68px; align-items: center; padding-inline: 18px; }
.thead { height: 32px; font-size: 12px; color: var(--muted); }
.thead :first-child { padding-left: 16px; }
.thead :last-child { text-align: center; }
.row {
  height: clamp(60px, 8.65vh, 74px); background: var(--surface); border-radius: 12px;
  box-shadow: inset 0 0 0 1px var(--line); margin: 6px 0;
}
.row:hover { background: #20212c; }
.row-move { transition: transform .19s ease; }
.row.live, .row.over { background: #28263c; box-shadow: inset 0 0 0 1px #7161b4; }
.dragging { opacity: .45; }
.grip { font-weight: 500; gap: 7px; color: #9596a9; height: 100%; font-size: 13px; font-variant-numeric: tabular-nums; }
.grip[draggable=true] { cursor: grab; }
.grip svg { color: #626579; }
.identity { gap: 12px; padding-right: 10px; }
.identity b { font-weight: 600; }
.identity small { display: block; font-size: 11px; margin-top: 2px; letter-spacing: .1px; }
.scenario { width: 112px; position: relative; }
.scenario select {
  border: 1px solid #343642; width: 100%; border-radius: 7px; background: #22232e; color: #d1d2df;
  height: 32px; font-size: 13px; appearance: none; padding: 0 11px;
}
.scenario select:not(:disabled):hover { border-color: #6e639a; }
.scenario svg { position: absolute; right: 9px; top: 9px; pointer-events: none; color: #a2a3b6; }
.state { gap: 7px; font-size: 13px; }
.state small { gap: 3px; color: inherit; }
.arrows { justify-content: center; }
.arrows button { width: 30px; }
.arrows button:disabled { opacity: .25; }
@media(max-width: 1000px) {
  .grid { padding-inline: 11px; grid-template-columns: 54px minmax(142px, 1fr) 125px 120px 58px; }
  .identity { gap: 8px; }
  .game-icon { width: 33px; }
  .identity b { font-size: 13px; }
}
</style>
