<script setup lang="ts">
import { computed, ref, useId, watch } from 'vue'
import { LayoutGrid, Plus, Search, X } from '@lucide/vue'
import type { PluginTask } from '../../model'
import { goalCategories, goals } from './goals'

const props = defineProps<{ gameName: string; tasks: PluginTask[]; full: boolean }>()
const emit = defineEmits<{ add: [taskId: string] }>()
const dialog = ref<HTMLDialogElement>()
const resultList = ref<HTMLDivElement>()
const titleId = useId()
const query = ref('')
const category = ref('')

const available = computed(() => {
  const taskIds = new Set(props.tasks.map(task => task.id))
  return Object.entries(goals).filter(([id]) => taskIds.has(id))
})
const categories = computed(() => ['', ...goalCategories.filter(name =>
  available.value.some(([, goal]) => goal.category === name))])
const results = computed(() => {
  const terms = query.value.normalize('NFKC').trim().toLowerCase().split(/\s+/).filter(Boolean)
  return available.value.filter(([id, goal]) => {
    if (category.value && goal.category !== category.value) return false
    const searchable = [id, goal.name, goal.category, goal.summary, goal.aliases].join(' ').toLowerCase()
    return terms.every(term => searchable.includes(term))
  })
})

function resetScroll() {
  if (resultList.value) resultList.value.scrollTop = 0
}
watch([query, category], resetScroll)

function open() {
  query.value = ''
  category.value = ''
  dialog.value?.showModal()
  resetScroll()
}

function add(taskId: string) {
  if (props.full) return
  emit('add', taskId)
  dialog.value?.close()
}
</script>

<template>
  <button class="btn picker-open" type="button" data-testid="task-picker-open"
    aria-haspopup="dialog" :disabled="!available.length" @click="open">
    <LayoutGrid :size="16" aria-hidden="true"/>任务面板
  </button>

  <dialog ref="dialog" class="picker" data-testid="task-picker" :aria-labelledby="titleId">
    <header class="picker-heading">
      <span class="picker-icon"><LayoutGrid :size="19" aria-hidden="true"/></span>
      <h3 :id="titleId">{{ gameName }}任务面板</h3>
      <button class="icon-btn picker-close" type="button" data-testid="task-picker-close" aria-label="关闭任务面板"
        @click="dialog?.close()"><X :size="19" aria-hidden="true"/></button>
    </header>
    <div class="picker-filters">
      <div class="picker-search">
        <Search :size="17" aria-hidden="true"/>
        <input v-model="query" type="search" data-testid="task-picker-search" aria-label="搜索任务目标"
          placeholder="搜索目标，例如邮件、无音区、凝素" autofocus @keydown.enter.prevent>
      </div>
      <div class="picker-categories" role="group" aria-label="任务分类">
        <button v-for="name in categories" :key="name" type="button" data-testid="task-picker-category"
          :data-category="name" :aria-pressed="category === name" @click="category = name">{{ name || '全部' }}</button>
      </div>
    </div>
    <div ref="resultList" class="picker-results">
      <p class="result-count" role="status">
        {{ results.length ? `${results.length} 项任务` : '未找到匹配的任务。' }}
        <span v-if="full">任务表已满，请先移除一项。</span>
      </p>
      <ul v-if="results.length" class="goal-grid" aria-label="匹配的任务">
        <li v-for="[taskId, goal] in results" :key="taskId" data-testid="task-picker-card" :data-task-type="taskId">
          <button class="goal-card" type="button" data-testid="task-picker-add" :disabled="full"
            :aria-label="'添加' + goal.name" :aria-describedby="`${titleId}-${taskId}`" @click="add(taskId)">
            <span class="goal-icon" :data-category="goal.category">
              <component :is="goal.icon" :size="18" aria-hidden="true"/>
            </span>
            <span class="goal-text">
              <strong>{{ goal.name }}</strong>
              <span :id="`${titleId}-${taskId}`">{{ goal.summary }}</span>
            </span>
            <span class="goal-add"><Plus :size="16" aria-hidden="true"/></span>
          </button>
        </li>
      </ul>
    </div>
  </dialog>
</template>

<style scoped>
.picker-open {
  color: var(--plugin-accent, var(--accent));
  border: 1px solid #d9dff7;
  background: #f3f5ff;
}
.picker-open:hover:not(:disabled) { border-color: #aab3ec; background: #ebeeff; }
.picker {
  --picker-accent: var(--plugin-accent, var(--accent));
  width: min(696px, calc(100vw - 32px));
  height: min(628px, calc(100dvh - 32px));
  max-width: none;
  max-height: none;
  padding: 0;
  overflow: hidden;
  background: #fff;
}
.picker[open] { display: grid; grid-template-rows: auto auto minmax(0, 1fr); }
.picker-heading { display: flex; align-items: center; gap: 10px; padding: 16px 20px 12px; }
.picker-heading h3 { margin: 0; font-size: 17px; font-weight: 650; }
.picker-close { margin-left: auto; }
.picker-icon {
  display: grid;
  place-items: center;
  width: 36px;
  height: 36px;
  border-radius: 10px;
  color: var(--picker-accent);
  background: #eef0ff;
}
.picker-filters { display: grid; gap: 10px; padding: 0 20px 12px; border-bottom: 1px solid var(--line); }
.picker-search {
  display: flex;
  align-items: center;
  gap: 9px;
  padding-inline: 11px;
  border: 1px solid #dce2ed;
  border-radius: 8px;
  background: #f8f9fc;
  color: var(--muted);
}
.picker-search:focus-within { border-color: #9fa9e9; box-shadow: 0 0 0 2px #e8ebff; }
.picker-search input {
  width: 100%;
  min-width: 0;
  height: 36px;
  padding: 0;
  border: 0;
  outline: none;
  background: transparent;
  color: var(--white);
  font-size: 13px;
}
.picker-search input::placeholder { color: var(--muted); }
.picker-categories { display: flex; flex-wrap: wrap; gap: 5px 6px; }
.picker-categories button {
  min-height: 28px;
  padding: 3px 10px;
  border: 1px solid transparent;
  border-radius: 6px;
  color: var(--muted);
  font-size: 12px;
}
.picker-categories button:hover { background: #f5f6fb; }
.picker-categories button[aria-pressed=true] {
  border-color: #dfe3ff;
  background: #eef0ff;
  color: var(--picker-accent);
  font-weight: 600;
}
.picker-results { overflow: auto; padding: 10px 20px 17px; }
.result-count { margin: 0 0 8px; color: var(--muted); font-size: 12px; }
.result-count span { margin-left: 8px; color: #8e4f08; }
.goal-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
  padding: 0;
  margin: 0;
  list-style: none;
}
.goal-card {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr) auto;
  align-items: center;
  gap: 10px;
  width: 100%;
  height: 100%;
  min-height: 58px;
  padding: 8px 10px;
  border: 1px solid var(--line);
  border-radius: 9px;
  background: #fff;
  text-align: left;
}
.goal-icon {
  display: grid;
  place-items: center;
  width: 34px;
  height: 34px;
  border-radius: 8px;
  color: #5357b7;
  background: #eef0ff;
}
.goal-icon[data-category='材料刷取'] { color: #236b74; background: #eaf6f6; }
.goal-icon[data-category='声骸收集'] { color: #7357a7; background: #f3eefc; }
.goal-icon[data-category='周常挑战'] { color: #8c591c; background: #fbf2e3; }
.goal-icon[data-category='声骸养成'] { color: #356957; background: #eaf5ef; }
.goal-text { display: grid; gap: 3px; min-width: 0; }
.goal-text strong { font-size: 13px; font-weight: 650; }
.goal-text span { color: var(--muted); font-size: 12px; line-height: 1.35; }
.goal-add {
  display: grid;
  place-items: center;
  width: 25px;
  height: 25px;
  border-radius: 6px;
  background: #f3f5fb;
  color: var(--picker-accent);
}
.goal-card:hover:not(:disabled) { border-color: #bfc8f2; background: #fafaff; }
.goal-card:hover:not(:disabled) .goal-add { background: #e9ecff; }
@media (max-width: 550px) {
  .picker-heading, .picker-filters, .picker-results { padding-inline: 14px; }
  .goal-grid { grid-template-columns: minmax(0, 1fr); }
}
</style>
