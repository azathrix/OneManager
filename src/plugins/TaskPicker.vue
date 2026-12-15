<script setup lang="ts">
import { computed, ref, useId, watch } from 'vue'
import { LayoutGrid, Plus, Search, X } from '@lucide/vue'
import type { PluginTask } from '../model'

interface TaskNotes {
  page: string
  effects: string
}

const props = defineProps<{ gameName: string; tasks: PluginTask[]; full: boolean; notes: Record<string, TaskNotes> }>()
const emit = defineEmits<{ add: [taskId: string] }>()
const dialog = ref<HTMLDialogElement>()
const resultList = ref<HTMLDivElement>()
const titleId = useId()
const query = ref('')
const category = ref('')
const categories = computed(() => ['', ...new Set(props.tasks.map(task => task.category ?? '其他任务'))])
const results = computed(() => {
  const search = query.value.trim().toLowerCase()
  return props.tasks.map(task => ({
    ...task,
    category: task.category ?? '其他任务',
    notes: props.notes[task.id] ?? { page: '见任务说明', effects: '见任务参数' },
  })).filter(task => (!category.value || task.category === category.value) && [
    task.name, task.id, task.category, task.description, task.notes.page, task.notes.effects,
  ].some(value => value.toLowerCase().includes(search)))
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
    aria-haspopup="dialog" :disabled="!tasks.length" @click="open"><LayoutGrid :size="16"/>任务面板</button>

  <dialog ref="dialog" class="picker" data-testid="task-picker" :aria-labelledby="titleId">
    <header class="picker-heading">
      <span class="picker-icon"><LayoutGrid :size="21"/></span>
      <h3 :id="titleId">{{ gameName }}任务面板</h3>
      <button class="icon-btn" type="button" data-testid="task-picker-close" aria-label="关闭任务面板"
        @click="dialog?.close()"><X :size="18"/></button>
    </header>
    <div class="picker-filters">
      <div class="picker-search">
        <Search :size="17"/>
        <input v-model="query" type="search" data-testid="task-picker-search" aria-label="搜索任务"
          placeholder="搜索任务名称、入口或消耗" autofocus @keydown.enter.prevent>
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
      <ul v-if="results.length" class="picker-cards" aria-label="匹配的任务">
        <li v-for="task in results" :key="task.id" class="picker-card" data-testid="task-picker-card" :data-task-type="task.id">
          <div class="card-heading">
            <div>
              <small class="card-category">{{ task.category }}</small>
              <h4>{{ task.name }}</h4>
            </div>
            <button class="btn outline" type="button" data-testid="task-picker-add" :disabled="full"
              :aria-label="'添加' + task.name" @click="add(task.id)"><Plus :size="15"/>添加</button>
          </div>
          <p>{{ task.description }}</p>
          <dl>
            <dt>起始页面</dt><dd>{{ task.notes.page }}</dd>
            <dt>操作与消耗</dt><dd>{{ task.notes.effects }}</dd>
          </dl>
        </li>
      </ul>
    </div>
  </dialog>
</template>

<style scoped>
.picker-open {
  color: var(--plugin-accent, var(--accent)); border: 1px solid #d9dff7;
  background: #f3f5ff;
}
.picker-open:hover:not(:disabled) { border-color: #aab3ec; background: #ebeeff; }
.picker {
  width: min(900px, calc(100vw - 36px)); max-width: none; max-height: min(730px, calc(100dvh - 36px));
  padding: 0; overflow: hidden; background: #fff;
}
.picker[open] { display: grid; grid-template-rows: auto auto minmax(0, 1fr); }
.picker-heading { display: flex; gap: 12px; align-items: center; padding: 18px 22px 14px; }
.picker-heading h3 { margin: 0; font-size: 18px; font-weight: 650; }
.picker-heading button { margin-left: auto; align-self: start; }
.picker-icon {
  display: grid; place-items: center; width: 40px; height: 40px; border-radius: 12px;
  color: var(--plugin-accent, var(--accent)); background: #eef0ff;
}
.picker-filters { display: grid; gap: 11px; padding: 0 22px 14px; border-bottom: 1px solid var(--line); }
.picker-search {
  display: flex; align-items: center; gap: 9px; padding-inline: 12px; border: 1px solid #dbe2ee;
  border-radius: 8px; background: #f7f9fd; color: var(--muted);
}
.picker-search:focus-within { border-color: #8899df; box-shadow: 0 0 0 2px #c5d4fb; }
.picker-search input {
  width: 100%; min-width: 0; height: 39px; padding: 0; border: 0; outline: none;
  background: transparent; color: var(--white);
}
.picker-categories { display: flex; flex-wrap: wrap; gap: 5px 7px; }
.picker-categories button {
  min-height: 30px; padding: 4px 10px; border: 1px solid transparent;
  border-radius: 6px; color: var(--muted); font-size: 13px;
}
.picker-categories button:hover { background: #f4f6fd; }
.picker-categories button[aria-pressed=true] {
  background: #eef0ff; border-color: #dfe3ff; color: var(--plugin-accent, var(--accent)); font-weight: 600;
}
.picker-results { overflow: auto; padding: 12px 22px 22px; }
.result-count { margin: 0 0 9px; color: var(--muted); font-size: 12px; }
.result-count span { margin-left: 9px; color: #a5610a; }
.picker-cards {
  display: grid; grid-template-columns: repeat(auto-fit, minmax(min(325px, 100%), 1fr)); gap: 11px;
  padding: 0; margin: 0; list-style: none;
}
.picker-card { min-width: 0; padding: 14px; border: 1px solid var(--line); border-radius: 11px; box-shadow: var(--shadow); }
.card-heading { display: flex; justify-content: space-between; align-items: center; gap: 8px; }
.card-heading button { flex: none; height: 30px; padding-inline: 9px; }
.card-heading h4 { margin: 3px 0 0; font-size: 14px; font-weight: 650; }
.card-category { color: var(--plugin-accent, var(--accent)); font-size: 11px; }
.picker-card p { margin: 8px 0; color: var(--muted); font-size: 12px; line-height: 1.55; }
.picker-card dl {
  display: grid; grid-template-columns: max-content minmax(0, 1fr); gap: 4px 9px;
  margin: 0; padding: 9px 10px; border-radius: 7px; background: #f6f8fc; font-size: 12px; line-height: 1.5;
}
.picker-card dt { color: var(--muted); }
.picker-card dd { margin: 0; }
@media (max-width: 640px) {
  .picker-heading, .picker-filters, .picker-results { padding-inline: 14px; }
}
</style>
