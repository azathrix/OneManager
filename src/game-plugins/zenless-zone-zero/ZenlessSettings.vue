<script lang="ts">
import type { Plugin, PluginTask, Profile } from '../../model'
import { isRecord, maxInterval, minInterval, validInterval } from './defaults'

type TaskRow = { id: string; taskId: string; enabled?: boolean; params: Record<string, unknown> }

const taskLimit = 32

function taskRow(value: unknown): value is TaskRow {
  return isRecord(value) && typeof value.id === 'string' && typeof value.taskId === 'string' && isRecord(value.params)
}

function validParams({ taskId, params }: TaskRow) {
  if (!validInterval(params.sampleIntervalMs)) return false
  if (taskId === 'check-window') {
    return Object.keys(params).length === 2 && typeof params.requireHandbook === 'boolean'
  }
  return (taskId === 'open-errands' || taskId === 'claim-engagement') && Object.keys(params).length === 1
}

export function validZenlessConfig(config: Profile['config'], plugin: Plugin): boolean {
  if (Object.keys(config).some(key => key !== 'tasks' && key !== 'gamePath') ||
    ('gamePath' in config && typeof config.gamePath !== 'string')) return false
  const rows = config.tasks
  if (!Array.isArray(rows) || rows.length < 1 || rows.length > taskLimit) return false
  const ids = new Set<string>()
  for (const row of rows) {
    if (!taskRow(row) || ('enabled' in row && typeof row.enabled !== 'boolean') ||
      Object.keys(row).length !== ('enabled' in row ? 4 : 3) || !row.id.trim() || ids.has(row.id) ||
      !plugin.tasks.some(task => task.id === row.taskId) || !validParams(row)) return false
    ids.add(row.id)
  }
  return rows.some(row => row.enabled !== false)
}
</script>

<script setup lang="ts">
import { computed, nextTick, ref, useId } from 'vue'
import { ArrowDown, ArrowUp, ChevronRight, Copy, GripVertical, Plus, ToggleLeft, ToggleRight, Trash2, X } from '@lucide/vue'
import TaskPicker from '../../plugins/TaskPicker.vue'
import { moveTo, useSortable } from '../../plugins/sortable'

const props = defineProps<{ plugin: Plugin; defaults?: (task: PluginTask) => Record<string, unknown> }>()
const notes = {
  'check-window': { page: '已打开的绝区零国服窗口，可要求停在快捷手册', effects: '只读取画面，无资源消耗' },
  'open-errands': { page: '街区或已打开的快捷手册。自动启动时使用客户端保留的登录状态', effects: '打开快捷手册并切换到日常页，无资源消耗' },
  'claim-engagement': { page: '快捷手册日常页，可先安排「切换到日常」', effects: '尝试领取今日最大活跃度奖励，无资源消耗' },
}
const config = defineModel<Profile['config']>('config', { required: true })
const uid = useId()
const typeToAdd = ref(props.plugin.tasks[0]?.id ?? '')
const taskTypes = computed(() => new Map(props.plugin.tasks.map(task => [task.id, task])))
const categories = computed(() => [...new Set(props.plugin.tasks.map(task => task.category))])
const taskList = ref<HTMLDivElement>()
const rows = computed(() => Array.isArray(config.value.tasks) ? config.value.tasks.filter(taskRow) : [])
const activeCount = computed(() => rows.value.filter(row => row.enabled !== false).length)
const selectedId = ref('')
const parametersOpen = ref(true)
const selected = computed(() => rows.value.find(row => row.id === selectedId.value) ?? rows.value[0])
const selectedType = computed(() => selected.value && taskTypes.value.get(selected.value.taskId))

const { source, target, start, over, drop, finish } = useSortable((from, to) => {
  reorder(rows.value.findIndex(row => row.id === from), rows.value.findIndex(row => row.id === to))
})

function updateRows(tasks: TaskRow[]) {
  config.value = { ...config.value, tasks }
}

function selectTask(id: string) {
  selectedId.value = id
  parametersOpen.value = true
}

async function insertTask(row: Omit<TaskRow, 'id'>, index = rows.value.length) {
  if (rows.value.length >= taskLimit) return
  const id = Array.from(crypto.getRandomValues(new Uint32Array(3)), value => value.toString(16).padStart(8, '0')).join('')
  const next = rows.value.slice()
  next.splice(index, 0, { ...row, id, params: JSON.parse(JSON.stringify(row.params)) })
  updateRows(next)
  selectTask(id)
  await nextTick()
  const list = taskList.value
  const item = list?.querySelector(`[data-task-id="${id}"]`)
  if (list && item) list.scrollTop += Math.max(0, item.getBoundingClientRect().bottom - list.getBoundingClientRect().bottom + 3)
}

function addTask(taskId: string) {
  const task = taskTypes.value.get(taskId)
  if (task) void insertTask({ taskId, params: props.defaults?.(task) ?? task.defaults })
}

function toggleTask(row: TaskRow) {
  updateRows(rows.value.map(entry => entry.id === row.id ? { ...entry, enabled: row.enabled === false } : entry))
}

function removeTask(index: number) {
  const remaining = rows.value.filter((_, position) => position !== index)
  if (rows.value[index]?.id === selected.value?.id) {
    selectedId.value = remaining[Math.min(index, remaining.length - 1)]?.id ?? ''
  }
  updateRows(remaining)
}

function reorder(from: number, to: number) {
  const next = moveTo(rows.value, from, to)
  if (!next) return
  selectedId.value = selected.value?.id ?? ''
  updateRows(next)
}

function moveByKey(event: KeyboardEvent, index: number) {
  if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return
  event.preventDefault()
  reorder(index, index + (event.key === 'ArrowUp' ? -1 : 1))
}

function setParam(key: string, event: Event) {
  const row = selected.value
  if (!row) return
  const input = event.target as HTMLInputElement
  const value = input.type === 'checkbox' ? input.checked : input.value === '' ? '' : input.valueAsNumber
  updateRows(rows.value.map(entry => entry.id === row.id
    ? { ...entry, params: { ...entry.params, [key]: value } }
    : entry))
}
</script>

<template>
  <div class="zenless-settings" :class="{ 'two-columns': selectedType && parametersOpen }">
    <section class="task-settings" :aria-labelledby="uid + '-tasks'">
      <slot name="heading"/>
      <header class="task-heading flex">
        <h3 :id="uid + '-tasks'">执行顺序</h3>
        <small v-if="activeCount !== rows.length">{{ activeCount }} / {{ rows.length }} 项启用</small>
        <small v-else>{{ rows.length }} 项</small>
      </header>
      <div ref="taskList" class="task-list-window">
      <TransitionGroup tag="ol" name="task-order" class="task-order" data-testid="task-order" aria-label="执行顺序">
        <li v-for="(row, index) in rows" :key="row.id" class="task-row" data-testid="task-row"
          :data-task-id="row.id" :data-task-type="row.taskId" :data-selected="parametersOpen && selected?.id === row.id"
          :data-enabled="row.enabled !== false"
          :data-dragged="source === row.id" :data-drop-target="target === row.id"
          @dragover="over($event, row.id)" @drop="drop($event, row.id)">
          <button class="icon-btn task-grip" type="button" data-testid="task-grip" :draggable="rows.length > 1"
            :aria-label="`排序 ${taskTypes.get(row.taskId)?.name ?? row.taskId}，第 ${index + 1} 项`"
            aria-keyshortcuts="ArrowUp ArrowDown" title="拖动排序，也可使用方向键"
            @dragstart="start($event, row.id)" @dragend="finish" @keydown="moveByKey($event, index)">
            <GripVertical :size="16"/>
          </button>
          <button class="task-select" type="button" data-testid="task-select" :aria-pressed="parametersOpen && selected?.id === row.id"
            @click="selectTask(row.id)">
            <span class="task-text">
              <strong>{{ taskTypes.get(row.taskId)?.name ?? row.taskId }}</strong>
              <small v-if="!validParams(row)" class="failed">参数无效</small>
              <small v-else-if="row.enabled === false">已禁用</small>
            </span>
            <ChevronRight class="row-chevron" :size="15"/>
          </button>
          <div class="flex row-actions">
            <button class="icon-btn task-toggle" type="button" role="switch" data-testid="task-toggle"
              :aria-checked="row.enabled !== false" :aria-label="`执行第 ${index + 1} 项`"
              :title="row.enabled === false ? '启用任务' : '禁用任务'" @click="toggleTask(row)">
              <ToggleLeft v-if="row.enabled === false" :size="18"/><ToggleRight v-else :size="18"/>
            </button>
            <button class="icon-btn" type="button" data-testid="task-copy"
              :disabled="rows.length >= taskLimit" :aria-label="`复制第 ${index + 1} 项`"
              title="复制任务" @click="insertTask(row, index + 1)"><Copy/></button>
            <button class="icon-btn" type="button" data-testid="task-move-up" :disabled="index === 0"
              :aria-label="`上移第 ${index + 1} 项`" title="上移" @click="reorder(index, index - 1)"><ArrowUp/></button>
            <button class="icon-btn" type="button" data-testid="task-move-down" :disabled="index === rows.length - 1"
              :aria-label="`下移第 ${index + 1} 项`" title="下移" @click="reorder(index, index + 1)"><ArrowDown/></button>
            <button class="icon-btn" type="button" data-testid="task-remove"
              :aria-label="`移除第 ${index + 1} 项`" title="移除任务" @click="removeTask(index)"><Trash2/></button>
          </div>
        </li>
      </TransitionGroup>
      </div>
      <p v-if="!rows.length" class="muted">添加至少一项任务后即可保存。</p>
      <p v-else-if="!activeCount" class="task-warning failed" role="status">至少启用一项任务后即可保存。</p>
      <div class="task-add">
        <TaskPicker :game-name="plugin.name" :tasks="plugin.tasks" :notes="notes" :full="rows.length >= taskLimit" @add="addTask"/>
        <select v-model="typeToAdd" data-testid="task-type-to-add" aria-label="选择要添加的任务" :disabled="rows.length >= taskLimit">
          <optgroup v-for="category in categories" :key="category" :label="category ?? plugin.name">
            <option v-for="task in plugin.tasks.filter(task => task.category === category)" :key="task.id" :value="task.id">{{ task.name }}</option>
          </optgroup>
        </select>
        <button class="btn outline" type="button" data-testid="task-add" :disabled="!typeToAdd || rows.length >= taskLimit"
          @click="addTask(typeToAdd)"><Plus/>添加任务</button>
      </div>
      <slot name="actions"/>
    </section>

    <section v-if="selected && selectedType && parametersOpen" :key="selected.id" class="task-details" :aria-labelledby="uid + '-parameters'">
      <header class="parameter-heading flex">
        <h4 :id="uid + '-parameters'">{{ selectedType.name }}</h4>
        <button class="icon-btn" type="button" aria-label="收起任务参数" data-testid="task-parameters-close"
          @click="parametersOpen = false"><X :size="16"/></button>
      </header>
      <p>{{ selectedType.description }}</p>
      <label v-if="selected.taskId === 'check-window'" class="check-control">
        <input type="checkbox" role="switch" data-testid="field-requireHandbook" :checked="selected.params.requireHandbook === true"
          @change="setParam('requireHandbook', $event)">
        要求当前显示快捷手册
      </label>
      <label class="control">两次识别间隔（毫秒）
        <input type="number" :min="minInterval" :max="maxInterval" step="1" required
          data-testid="field-sampleIntervalMs" :value="selected.params.sampleIntervalMs"
          :aria-invalid="!validInterval(selected.params.sampleIntervalMs)" @input="setParam('sampleIntervalMs', $event)">
        <small>300–3000 毫秒</small>
      </label>
    </section>
  </div>
</template>

<style scoped>
.zenless-settings { display: grid; gap: 18px; align-items: start; min-width: 0; }
.zenless-settings.two-columns { grid-template-columns: minmax(0, 1.8fr) minmax(230px, 1fr); }
.task-settings, .task-details { min-width: 0; }
h3, h4 { margin: 0; font-weight: 600; font-size: 14px; }
.task-heading, .parameter-heading { justify-content: space-between; gap: 8px; }
.task-heading { margin: 3px 0 8px; }
.task-heading small { white-space: nowrap; }
.task-list-window { margin: 0 -3px; max-height: min(36vh, 345px); overflow-y: auto; }
.task-order { list-style: none; padding: 3px; margin: 0; }
.task-row {
  display: grid; grid-template-columns: auto minmax(0, 1fr) auto; align-items: center;
  margin-bottom: 6px; border: 1px solid var(--line); border-radius: 11px; padding: 2px 6px;
  transition: background-color .16s, border-color .16s, opacity .16s;
}
.task-row:last-child { margin-bottom: 0; }
.task-row[data-selected=true], .task-row[data-drop-target=true] {
  border-color: var(--plugin-accent, var(--accent));
  background: color-mix(in srgb, var(--plugin-accent, var(--accent)) 9%, var(--surface));
}
.task-row[data-dragged=true] { opacity: .5; }
.task-row[data-enabled=false] .task-select { color: var(--muted); }
.task-order-move { transition: transform .16s; }
.task-grip { width: 23px; cursor: grab; }
.task-select { gap: 8px; min-width: 0; min-height: 46px; padding: 5px 7px; text-align: left; }
.task-select strong { overflow-wrap: anywhere; font-size: 13px; }
.task-text { display: grid; min-width: 0; gap: 2px; }
.row-chevron { flex: none; margin-left: auto; color: var(--muted); }
.row-actions .icon-btn { width: 26px; height: 28px; }
.row-actions .task-toggle[aria-checked=true] { color: var(--plugin-accent, var(--accent)); }
.task-warning { margin: 8px 0 0; font-size: 12px; }
.task-add { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 10px; }
.task-add select { flex: 1 1 135px; }
.task-details { padding: 15px 17px; border: 1px solid var(--line); border-radius: 14px; background: #f7f8fc; }
.task-details p { margin: 5px 0 12px; color: var(--muted); font-size: 12px; line-height: 1.55; }
.check-control { display: flex; gap: 8px; align-items: center; margin-bottom: 10px; font-size: 13px; }
.check-control input { accent-color: var(--plugin-accent, var(--accent)); }
.control { display: grid; gap: 5px; font-size: 13px; }
.control input, select {
  min-width: 0; height: 35px; padding: 0 9px; border: 1px solid var(--line); border-radius: 7px; background: var(--surface);
}
.control input[aria-invalid=true] { border-color: #d45c63; }
@container (max-width: 710px) {
  .zenless-settings.two-columns { grid-template-columns: minmax(0, 1fr); }
}
@container (max-width: 450px) {
  .row-chevron { display: none; }
}
</style>
