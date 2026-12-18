<script lang="ts">
import type { Plugin, PluginTask, Profile } from '../model'
import { schemaDefaults, schemaValid } from './SchemaField.vue'

type TaskRow = { id: string; taskId: string; enabled?: boolean; params: Record<string, unknown> }

function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
}

function taskRow(value: unknown): value is TaskRow {
  return isRecord(value) && typeof value.id === 'string' && typeof value.taskId === 'string' && isRecord(value.params)
}

function matchesDefault(value: unknown, example: unknown): boolean {
  if (example === null) return value === null
  if (Array.isArray(example)) return Array.isArray(value)
  if (isRecord(example)) return isRecord(value)
  if (typeof example === 'number') return typeof value === 'number' && Number.isFinite(value)
  return typeof value === typeof example
}

// 声明 paramsSchema 的任务以 Schema 默认值打底，再叠加 manifest defaults。
export function taskDefaults(task: PluginTask | undefined): Record<string, unknown> | undefined {
  if (!task) return
  if (task.paramsSchema?.length) return { ...schemaDefaults(task.paramsSchema), ...(isRecord(task.defaults) ? task.defaults : {}) }
  return isRecord(task.defaults) ? task.defaults : undefined
}

export function validGenericConfig(config: Profile['config'], plugin: Plugin): boolean {
  if (!isRecord(config) || ('gamePath' in config && typeof config.gamePath !== 'string')) return false
  const rows = config.tasks
  if (!Array.isArray(rows)) return false
  const tasks = new Map(plugin.tasks.map(task => [task.id, task]))
  const ids = new Set<string>()
  for (const row of rows) {
    if (!taskRow(row) || !row.id.trim() || ids.has(row.id) || ('enabled' in row && typeof row.enabled !== 'boolean')) return false
    const task = tasks.get(row.taskId)
    if (task?.paramsSchema?.length) {
      if (task.resident || !schemaValid(task.paramsSchema, row.params)) return false
      ids.add(row.id)
      continue
    }
    const defaults = task?.defaults
    if (!isRecord(defaults) || Object.entries(defaults).some(([key, example]) =>
      !Object.hasOwn(row.params, key) || !matchesDefault(row.params[key], example))) return false
    ids.add(row.id)
  }
  return rows.some(row => row.enabled !== false)
}
</script>

<script setup lang="ts">
import { computed, reactive, ref, useId } from 'vue'
import { GripVertical, Plus, Trash2 } from '@lucide/vue'
import { moveTo, useSortable } from './sortable'
import SchemaField from './SchemaField.vue'
import TaskPicker from './TaskPicker.vue'

const props = defineProps<{ plugin: Plugin }>()
const config = defineModel<Profile['config']>('config', { required: true })
const uid = useId()
const tasks = computed(() => new Map(props.plugin.tasks.map(task => [task.id, task])))
// 常驻任务不进入任务表，由游戏设置里的常驻入口启动。
const addable = computed(() => props.plugin.tasks.filter(task => !task.resident))
const notes = computed(() => Object.fromEntries(addable.value.map(task => [task.id, {
  page: task.page || '见任务说明', effects: task.effects || '见任务参数',
}])))
const showPicker = computed(() => addable.value.some(task => task.page || task.effects))
const selectedId = ref('')
const typeToAdd = ref(addable.value[0]?.id ?? '')
const jsonDrafts = reactive(new Map<string, string>())
const rawRows = computed<unknown[]>(() => Array.isArray(config.value.tasks) ? config.value.tasks : [])
const rows = computed(() => rawRows.value.map((value, index) => ({
  row: taskRow(value) ? value : undefined,
  index,
})))
const selected = computed(() => rows.value.find(entry => entry.row?.id === selectedId.value)?.row ??
  rows.value.find(entry => entry.row)?.row)
const selectedTask = computed(() => selected.value && tasks.value.get(selected.value.taskId))
const activeCount = computed(() => rows.value.filter(({ row }) => row && row.enabled !== false).length)

const { source, target, start, over, drop, finish } = useSortable((from, to) => reorder(Number(from), Number(to)))

function updateRows(tasks: unknown[]) {
  config.value = { ...config.value, tasks }
}

function addTask(taskId = typeToAdd.value) {
  const task = tasks.value.get(taskId)
  const defaults = taskDefaults(task)
  if (!task || !defaults || task.resident) return
  const id = Array.from(crypto.getRandomValues(new Uint8Array(12)), byte => byte.toString(16).padStart(2, '0')).join('')
  const row: TaskRow = { id, taskId: task.id, params: JSON.parse(JSON.stringify(defaults)) }
  updateRows([...rawRows.value, row])
  selectedId.value = id
}

function removeTask(index: number) {
  const row = rows.value[index]?.row
  if (row) {
    for (const key of Object.keys(row.params)) jsonDrafts.delete(jsonKey(row, key))
  }
  updateRows(rawRows.value.filter((_, position) => position !== index))
}

function reorder(from: number, to: number) {
  const next = moveTo(rawRows.value, from, to)
  if (next) updateRows(next)
}

function moveByKey(event: KeyboardEvent, index: number) {
  if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return
  event.preventDefault()
  reorder(index, index + (event.key === 'ArrowUp' ? -1 : 1))
}

function replaceTask(current: TaskRow, changed: TaskRow) {
  updateRows(rawRows.value.map(row => row === current ? changed : row))
}

function jsonKey(row: TaskRow, key: string) {
  return JSON.stringify([row.id, key])
}

function jsonText(row: TaskRow, key: string) {
  return jsonDrafts.get(jsonKey(row, key)) ?? JSON.stringify(row.params[key], null, 2) ?? ''
}

function inputValue(value: unknown) {
  return typeof value === 'number' || typeof value === 'string' ? value : ''
}

function setParameter(key: string, event: Event) {
  const row = selected.value
  if (!row) return
  const input = event.target as HTMLInputElement | HTMLTextAreaElement
  let value: unknown = input.value
  if (input instanceof HTMLTextAreaElement) {
    jsonDrafts.set(jsonKey(row, key), input.value)
    try { value = JSON.parse(input.value) } catch { value = undefined }
  } else if (input.type === 'checkbox') {
    value = input.checked
  } else if (input.type === 'number') {
    value = input.valueAsNumber
  }
  replaceTask(row, { ...row, params: { ...row.params, [key]: value } })
}
</script>

<template>
  <div class="generic-editor" :class="{ 'with-parameters': selected }">
    <section class="task-settings" :aria-labelledby="uid + '-order'">
      <slot name="heading"/>
      <h3 :id="uid + '-order'">执行顺序</h3>
      <TransitionGroup tag="ol" name="task-order" class="task-order" data-testid="task-order" aria-label="执行顺序">
        <li v-for="{ row, index } in rows" :key="row?.id || 'invalid-' + index" class="task-row"
          data-testid="task-row" :data-task-type="row?.taskId" :data-task-id="row?.id" :data-enabled="row?.enabled !== false"
          :data-selected="!!row && selected === row" :data-dragged="source === String(index)" :data-drop-target="target === String(index)"
          @dragover="over($event, String(index))" @drop="drop($event, String(index))">
          <button type="button" class="icon-btn task-grip" data-testid="task-grip" :draggable="rows.length > 1"
            :aria-label="`排序第 ${index + 1} 项`" aria-keyshortcuts="ArrowUp ArrowDown" title="拖动排序，也可使用方向键"
            @dragstart="start($event, String(index))" @dragend="finish" @keydown="moveByKey($event, index)"><GripVertical :size="16"/></button>
          <button v-if="row" class="task-select" type="button" data-testid="task-select" :aria-pressed="selected === row"
            @click="selectedId = row.id">{{ tasks.get(row.taskId)?.name ?? row.taskId }}</button>
          <span v-else class="failed task-select">任务格式无效</span>
          <input v-if="row" class="task-toggle" type="checkbox" role="switch" data-testid="task-toggle"
            :aria-label="`执行第 ${index + 1} 项`" :checked="row.enabled !== false"
            @change="replaceTask(row, { ...row, enabled: row.enabled === false })">
          <button type="button" class="icon-btn" data-testid="task-remove" :aria-label="`移除第 ${index + 1} 项`"
            title="移除任务" @click="removeTask(index)"><Trash2 :size="16"/></button>
        </li>
      </TransitionGroup>
      <p v-if="!activeCount" class="muted">{{ rows.length ? '至少启用一项任务。' : '请添加至少一项任务。' }}</p>
      <div class="task-add">
        <select v-model="typeToAdd" data-testid="task-type-to-add" aria-label="选择要添加的任务">
          <option v-for="task in addable" :key="task.id" :value="task.id" :disabled="!taskDefaults(task)">{{ task.name }}</option>
        </select>
        <button type="button" class="btn outline" data-testid="task-add" :disabled="!taskDefaults(tasks.get(typeToAdd))"
          @click="addTask()"><Plus :size="16"/>添加任务</button>
        <TaskPicker v-if="showPicker" :game-name="plugin.name" :tasks="addable" :notes="notes" :full="false" @add="addTask"/>
      </div>
      <slot name="actions"/>
    </section>

    <section v-if="selected" :key="selected.id" class="task-details" :aria-labelledby="uid + '-parameters'">
      <h3 :id="uid + '-parameters'">{{ selectedTask?.name ?? selected.taskId }}</h3>
      <template v-if="selectedTask?.paramsSchema?.length">
        <p v-if="selectedTask.description">{{ selectedTask.description }}</p>
        <p v-if="selectedTask.limits" class="muted">{{ selectedTask.limits }}</p>
        <SchemaField class="schema-parameters" :fields="selectedTask.paramsSchema" :model-value="selected.params"
          @update:model-value="replaceTask(selected, { ...selected, params: $event })"/>
        <p v-if="selectedTask.resident" class="failed" role="status">常驻任务不能保存到任务表，请移除此任务。</p>
        <p v-else-if="!schemaValid(selectedTask.paramsSchema, selected.params)" class="failed" role="status">请修正标记的参数后保存。</p>
      </template>
      <template v-else-if="selectedTask && isRecord(selectedTask.defaults)">
        <p v-if="selectedTask.description">{{ selectedTask.description }}</p>
        <label v-for="(example, key) in selectedTask.defaults" :key="key" class="parameter"
          :class="{ 'boolean-field': typeof example === 'boolean' }">
          {{ key }}
          <input v-if="typeof example === 'boolean'" type="checkbox" :checked="selected.params[key] === true"
            :data-testid="'field-' + key" :aria-invalid="!matchesDefault(selected.params[key], example)" @change="setParameter(key, $event)">
          <input v-else-if="typeof example === 'number' || typeof example === 'string'"
            :type="typeof example === 'number' ? 'number' : 'text'" step="any" :value="inputValue(selected.params[key])"
            :data-testid="'field-' + key" :aria-invalid="!matchesDefault(selected.params[key], example)" @input="setParameter(key, $event)">
          <textarea v-else rows="3" spellcheck="false" :value="jsonText(selected, key)" :data-testid="'field-' + key"
            :aria-invalid="!matchesDefault(selected.params[key], example)" @input="setParameter(key, $event)"/>
        </label>
        <p v-if="Object.entries(selectedTask.defaults).some(([key, example]) => !matchesDefault(selected?.params[key], example))"
          class="failed" role="status">请修正标记的参数后保存。</p>
      </template>
      <p v-else class="failed" role="status">当前版本未提供此任务的参数定义，请移除此任务。</p>
    </section>
  </div>
</template>

<style scoped>
.generic-editor { display: grid; gap: 18px; align-items: start; min-width: 0; }
.generic-editor.with-parameters { grid-template-columns: minmax(0, 1.5fr) minmax(210px, 1fr); }
.task-settings, .task-details { min-width: 0; }
h3 { font-size: 14px; margin: 4px 0 9px; }
.task-order { display: grid; gap: 6px; list-style: none; margin: 0; padding: 0; }
.task-row {
  display: flex; align-items: center; gap: 5px; min-height: 42px;
  padding: 3px 5px; border: 1px solid var(--line); border-radius: 10px;
}
.task-row[data-selected=true], .task-row[data-drop-target=true] {
  border-color: var(--plugin-accent, var(--accent));
  background: color-mix(in srgb, var(--plugin-accent, var(--accent)) 8%, var(--surface));
}
.task-row[data-dragged=true] { opacity: .55; }
.task-order-move { transition: transform .16s; }
.task-grip { cursor: grab; }
.task-select { flex: 1; min-width: 0; text-align: left; overflow-wrap: anywhere; }
.task-toggle, .boolean-field input { accent-color: var(--plugin-accent, var(--accent)); }
.task-add { display: flex; gap: 8px; flex-wrap: wrap; margin-top: 10px; }
.task-add select { flex: 1 1 130px; }
.task-details { padding: 13px 15px; border: 1px solid var(--line); border-radius: 13px; background: #f7f8fc; }
.task-details p { margin: 6px 0; font-size: 12px; line-height: 1.55; }
.parameter { display: grid; gap: 5px; margin-top: 9px; font-size: 13px; overflow-wrap: anywhere; }
.parameter.boolean-field { display: flex; gap: 10px; align-items: center; }
.task-add select, .parameter input:not([type=checkbox]), .parameter textarea {
  min-width: 0; min-height: 34px; padding: 6px 8px;
  border: 1px solid var(--line); border-radius: 7px; background: var(--surface); font: inherit;
}
.parameter textarea { resize: vertical; }
.parameter [aria-invalid=true] { border-color: #bb4e58; outline: 1px solid #bb4e58; }
.schema-parameters { margin-top: 9px; }
@container (max-width: 670px) {
  .generic-editor.with-parameters { grid-template-columns: minmax(0, 1fr); }
}
</style>
