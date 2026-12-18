<script setup lang="ts">
import { computed, ref, useId, watch } from 'vue'
import { LayoutGrid, Plus, Search, X } from '@lucide/vue'
import type { PluginTask } from '../model'

interface TaskNotes {
  page: string
  effects: string
}

const props = withDefaults(defineProps<{
  gameName: string
  tasks: PluginTask[]
  full: boolean
  notes: Record<string, TaskNotes>
  label?: string
  variant?: 'primary' | 'soft'
}>(), {
  label: '任务面板',
  variant: 'soft',
})
const emit = defineEmits<{ add: [taskId: string] }>()
const dialog = ref<HTMLDialogElement>()
const resultList = ref<HTMLDivElement>()
const titleId = useId()
const query = ref('')
const category = ref('')
const categories = computed(() => ['', ...new Set(props.tasks.map(task => task.category ?? '其他任务'))])
const showCategories = computed(() => categories.value.length > 3)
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

defineExpose({ open })
</script>

<template>
  <button class="btn picker-open" :class="{ 'picker-primary': variant === 'primary' }" type="button" data-testid="task-picker-open"
    aria-haspopup="dialog" :disabled="!tasks.length" @click="open">
    <Plus v-if="label === '添加任务'" :size="16"/>
    <LayoutGrid v-else :size="16"/>
    {{ label }}
  </button>

  <dialog ref="dialog" class="picker" data-testid="task-picker" :aria-labelledby="titleId">
    <header class="picker-heading">
      <span class="picker-icon"><LayoutGrid :size="20"/></span>
      <div class="picker-title-group">
        <h3 :id="titleId">{{ gameName }} · 选择任务</h3>
        <small class="muted">选择要加入任务表的项目，添加后可在右侧调整参数</small>
      </div>
      <button class="icon-btn" type="button" data-testid="task-picker-close" aria-label="关闭任务面板"
        @click="dialog?.close()"><X :size="18"/></button>
    </header>
    <div class="picker-filters">
      <div class="picker-search">
        <Search :size="16"/>
        <input v-model="query" type="search" data-testid="task-picker-search" aria-label="搜索任务"
          placeholder="搜索任务名称、入口或消耗" autofocus @keydown.enter.prevent>
      </div>
      <div v-if="showCategories" class="picker-categories" role="group" aria-label="任务分类">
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
            <div class="card-title-wrap">
              <span class="card-category">{{ task.category }}</span>
              <h4>{{ task.name }}</h4>
            </div>
            <button class="btn outline card-add-btn" type="button" data-testid="task-picker-add" :disabled="full"
              :aria-label="'添加' + task.name" @click="add(task.id)"><Plus :size="15"/>添加</button>
          </div>
          <p v-if="task.description" class="card-desc">{{ task.description }}</p>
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
  background: #f3f5ff; height: 34px; padding-inline: 12px;
}
.picker-open:hover:not(:disabled) { border-color: #aab3ec; background: #e9edff; }
.picker-open.picker-primary {
  background: var(--plugin-accent, var(--accent)); color: #fff; border-color: transparent;
  box-shadow: 0 3px 10px #5159cd24;
}
.picker-open.picker-primary:hover:not(:disabled) {
  background: color-mix(in srgb, var(--plugin-accent, var(--accent)) 88%, #000);
}
.picker {
  width: min(880px, calc(100vw - 36px)); max-width: none; max-height: min(720px, calc(100dvh - 36px));
  padding: 0; overflow: hidden; background: #fff;
}
.picker[open] { display: grid; grid-template-rows: auto auto minmax(0, 1fr); }
.picker-heading { display: flex; gap: 12px; align-items: center; padding: 18px 22px 14px; }
.picker-title-group { min-width: 0; display: grid; gap: 2px; }
.picker-heading h3 { margin: 0; font-size: 17px; font-weight: 650; }
.picker-heading button { margin-left: auto; align-self: start; }
.picker-icon {
  display: grid; place-items: center; width: 38px; height: 38px; border-radius: 11px; flex: none;
  color: var(--plugin-accent, var(--accent)); background: #eef0ff;
}
.picker-filters { display: grid; gap: 10px; padding: 0 22px 14px; border-bottom: 1px solid var(--line); }
.picker-search {
  display: flex; align-items: center; gap: 9px; padding-inline: 12px; border: 1px solid #dbe2ee;
  border-radius: 9px; background: #f7f9fd; color: var(--muted);
}
.picker-search:focus-within { border-color: #8899df; box-shadow: 0 0 0 2px #c5d4fb; background: #fff; }
.picker-search input {
  width: 100%; min-width: 0; height: 38px; padding: 0; border: 0; outline: none;
  background: transparent; color: var(--white);
}
.picker-categories { display: flex; flex-wrap: wrap; gap: 5px 7px; }
.picker-categories button {
  min-height: 29px; padding: 4px 10px; border: 1px solid transparent;
  border-radius: 7px; color: var(--muted); font-size: 12.5px;
}
.picker-categories button:hover { background: #f4f6fd; color: var(--white); }
.picker-categories button[aria-pressed=true] {
  background: #eef0ff; border-color: #dfe3ff; color: var(--plugin-accent, var(--accent)); font-weight: 600;
}
.picker-results { overflow: auto; padding: 14px 22px 22px; background: #fafbfe; }
.result-count { margin: 0 0 10px; color: var(--muted); font-size: 12px; }
.result-count span { margin-left: 9px; color: #a5610a; }
.picker-cards {
  display: grid; grid-template-columns: repeat(auto-fit, minmax(min(320px, 100%), 1fr)); gap: 12px;
  padding: 0; margin: 0; list-style: none;
}
.picker-card {
  display: flex; flex-direction: column; gap: 9px; min-width: 0; padding: 14px 15px;
  border: 1px solid var(--line); border-radius: 12px; background: #fff; box-shadow: var(--shadow);
  transition: border-color .16s, box-shadow .16s;
}
.picker-card:hover { border-color: #c7cff0; box-shadow: 0 4px 14px #1d35570e; }
.card-heading { display: flex; justify-content: space-between; align-items: flex-start; gap: 10px; }
.card-title-wrap { min-width: 0; display: grid; gap: 4px; }
.card-add-btn { flex: none; height: 30px; padding-inline: 10px; font-size: 12.5px; color: var(--plugin-accent, var(--accent)); border-color: #d6dcf5; background: #f7f8ff; }
.card-add-btn:hover:not(:disabled) { border-color: var(--plugin-accent, var(--accent)); background: #ecefff; }
.card-heading h4 { margin: 0; font-size: 14px; font-weight: 650; line-height: 1.35; }
.card-category {
  justify-self: start; padding: 1px 7px; border-radius: 999px;
  background: #eff1fd; color: var(--plugin-accent, var(--accent)); font-size: 11px; font-weight: 500;
}
.card-desc { margin: 0; color: var(--muted); font-size: 12.5px; line-height: 1.55; }
.picker-card dl {
  display: grid; grid-template-columns: max-content minmax(0, 1fr); gap: 4px 10px;
  margin: auto 0 0; padding: 9px 11px; border-radius: 8px; background: #f5f7fc; font-size: 12px; line-height: 1.5;
}
.picker-card dt { color: var(--muted); font-weight: 500; }
.picker-card dd { margin: 0; color: #364158; }
@media (max-width: 640px) {
  .picker-heading, .picker-filters, .picker-results { padding-inline: 14px; }
}
</style>
