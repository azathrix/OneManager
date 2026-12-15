<script lang="ts">
import type { Plugin, Profile } from '../model'
import AccountCards, { cardIssue, type AccountCard } from './AccountCards.vue'
import { fields, validField, optionIssue, selectedStats, stats } from './wutheringFields'

type TaskRow = { id: string; taskId: string; params: Record<string, unknown> }

const tableLimit = 32
const minInterval = 300
const maxInterval = 3000
const maxScore = 999

function isTaskRow(value: unknown): value is TaskRow {
  if (!value || typeof value !== 'object') return false
  const { id, taskId, params } = value as Partial<TaskRow>
  return typeof id === 'string' && typeof taskId === 'string' &&
    Boolean(params && typeof params === 'object' && !Array.isArray(params))
}

function taskRows(value: unknown) {
  return Array.isArray(value) ? value.filter(isTaskRow) : []
}

function validNumber(value: unknown, min: number, max: number) {
  return typeof value === 'number' && Number.isInteger(value) && value >= min && value <= max
}

const allowedExtras = new Set([
  'probe-window', 'inspect-daily', 'review-rewards', 'claim-daily', 'skip-dialog', 'auto-pickup',
  'auto-combat', 'reset-mouse', 'continuous-assist', 'tacet', 'forgery', 'simulation', 'cultivation',
  'nightmare-nest', 'farm-echo', 'weekly-garden',
])

function extraIssue({ taskId, params }: TaskRow) {
  if (!allowedExtras.has(taskId)) return '此任务需要手动准备页面，不能作为账号附加任务。'
  if (taskId === 'claim-daily' && !params.autoNavigate) return '账号附加任务需要开启自动导航。'
  if (taskId === 'farm-echo' && params.travelMode === '当前位置') return '账号附加任务须从指南进入首领挑战。'
  if (taskId === 'continuous-assist' && (params.autoLogin || params.fastTravel)) return '请关闭自动登录与快速旅行，以便核对账号。'
  return ''
}

// Only fields added after 0.3.6 may be missing in a saved table or account card.
function resolvedRow(row: TaskRow): TaskRow {
  if (row.taskId === 'enhance-echoes') return { ...row, params: {
    maxEchoes: 1, lockPassing: false, discardRejected: false, requireFirstEffective: false, requireEffectiveBeforeCrit: false,
    ...row.params,
  } }
  if (!['auto-combat', 'continuous-assist'].includes(row.taskId)) return row
  return { ...row, params: {
    useEchoSkill: false, rotateTeam: false, teamCharacters: '', healerSlot: 0, healBelowPercent: 40,
    ...row.params,
  } }
}

function validParams(row: TaskRow, plugin: Plugin): boolean {
  const { taskId, params } = resolvedRow(row)
  switch (taskId) {
    case 'probe-window':
      return typeof params.requireDailyPage === 'boolean'
    case 'inspect-daily':
      return validNumber(params.sampleIntervalMs, minInterval, maxInterval) && validNumber(params.minimumScore, 0, maxScore)
    case 'review-rewards':
      return validNumber(params.sampleIntervalMs, minInterval, maxInterval) && typeof params.requireExplicitStatus === 'boolean'
    default: {
      const schema = plugin.tasks.find(task => task.id === taskId)?.defaults
      return !!schema && Object.keys(params).length === Object.keys(schema).length &&
        Object.entries(schema).every(([key, initial]) => {
          if (key !== 'accounts') return validField(key, params[key], initial)
          const cards = params.accounts as AccountCard[]
          return Array.isArray(cards) && !cardIssue(cards, params) && cards.every(card =>
            Array.isArray(card.tasks) && card.tasks.length <= 8 && card.tasks.every(row =>
              isTaskRow(row) && !extraIssue(row) && validParams(row, plugin)))
        }) && !optionIssue(taskId, params)
    }
  }
}

export function validWutheringConfig(config: Profile['config'], plugin: Plugin) {
  const rows = taskRows(config.tasks)
  return Array.isArray(config.tasks) && rows.length === config.tasks.length &&
    rows.length >= 1 && rows.length <= tableLimit && new Set(rows.map(row => row.id)).size === rows.length &&
    rows.every(row => row.id.trim() && plugin.tasks.some(task => task.id === row.taskId) && validParams(row, plugin))
}
</script>

<script setup lang="ts">
import { computed, nextTick, ref, useId } from 'vue'
import { ArrowDown, ArrowUp, ChevronRight, Eye, Gamepad2, Gift, GripVertical, Monitor, Plus, Trash2, X } from '@lucide/vue'
import { moveTo, useSortable } from './sortable'

const props = defineProps<{ plugin: Plugin; embedded?: boolean }>()
const uid = useId()
const maxTasks = computed(() => props.embedded ? 8 : tableLimit)
const subPlugin = computed(() => ({
  ...props.plugin,
  tasks: props.plugin.tasks.filter(task => allowedExtras.has(task.id)).map(task => {
    if (task.id === 'continuous-assist') return { ...task, defaults: { ...task.defaults, autoLogin: false } }
    if (task.id === 'farm-echo') return { ...task, defaults: { ...task.defaults, travelMode: '讨伐强敌' } }
    return task
  }),
}))
const config = defineModel<Profile['config']>('config', { required: true })
const rows = computed(() => taskRows(config.value.tasks).map(resolvedRow))
const taskTypes = computed(() => new Map(props.plugin.tasks.map(task => [task.id, task])))
const categories = computed(() => [...new Set(props.plugin.tasks.map(task => task.category))])
const typeToAdd = ref(props.plugin.tasks[0]?.id ?? '')
const selectedId = ref('')
const parametersOpen = ref(true)
const selected = computed(() => rows.value.find(row => row.id === selectedId.value) ?? rows.value[0])
const selectedType = computed(() => selected.value && taskTypes.value.get(selected.value.taskId))
const taskList = ref<HTMLOListElement>()
const taskSymbols = new Map([
  ['probe-window', { icon: Monitor, color: '#356dc3', summary: '窗口与画面' }],
  ['inspect-daily', { icon: Eye, color: '#187862', summary: '读取活跃度' }],
  ['review-rewards', { icon: Eye, color: '#187862', summary: '核对结果' }],
  ['claim-daily', { icon: Gift, color: '#a94e13', summary: '仅已达成' }],
])
const {
  source: dragged, target: dropTarget, start: startDrag, over: dragOver, drop: dropTask, finish: finishDrag,
} = useSortable((source, target) => {
  const from = rows.value.findIndex(row => row.id === source)
  const to = rows.value.findIndex(row => row.id === target)
  reorder(from, to)
})

function updateRows(tasks: TaskRow[]) {
  config.value = { ...config.value, tasks }
}

function selectTask(id: string) {
  selectedId.value = id
  parametersOpen.value = true
}

async function addTask() {
  const task = taskTypes.value.get(typeToAdd.value)
  if (!task || rows.value.length >= maxTasks.value) return
  const id = Array.from(crypto.getRandomValues(new Uint32Array(3)), value => value.toString(16).padStart(8, '0')).join('')
  updateRows([...rows.value, { id, taskId: task.id, params: JSON.parse(JSON.stringify(task.defaults)) }])
  selectTask(id)
  await nextTick()
  if (taskList.value) taskList.value.scrollTop = taskList.value.scrollHeight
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
  const value = input.type === 'checkbox' ? input.checked : input.type !== 'number' ? input.value : Number.isNaN(input.valueAsNumber) ? '' : input.valueAsNumber
  assign(key, value)
}

function toggleStat(stat: string) {
  const choice = selectedStats(selected.value?.params.effectiveStats)
  assign('effectiveStats', (choice.includes(stat) ? choice.filter(s => s !== stat) : [...choice, stat]).join('、'))
}

function assign(key: string, value: unknown) {
  const row = selected.value
  if (!row) return
  const updated = { ...row, params: { ...row.params, [key]: value } }
  updateRows(rows.value.map(entry => entry.id === row.id ? updated : entry))
}
</script>

<template>
  <div class="wuthering-settings" :class="{ 'two-columns': !embedded && selected && parametersOpen }">
    <section class="task-settings" :aria-labelledby="uid + '-task'">
      <slot name="heading"/>
      <header class="flex task-heading">
        <h3 :id="uid + '-task'">执行顺序</h3>
        <small>{{ rows.length }} 项</small>
      </header>
      <div ref="taskList" class="task-list-window" :class="{ compact: embedded }">
        <TransitionGroup tag="ol" name="task-order" class="task-order" data-testid="task-order" aria-label="执行顺序">
          <li v-for="(row, index) in rows" :key="row.id" class="task-row" data-testid="task-row"
            :data-task-id="row.id" :data-task-type="row.taskId"
            :data-selected="parametersOpen && selected?.id === row.id"
            :data-dragged="dragged === row.id" :data-drop-target="dropTarget === row.id"
            @dragover="dragOver($event, row.id)" @drop="dropTask($event, row.id)">
            <button class="icon-btn task-grip" type="button" data-testid="task-grip" :draggable="rows.length > 1"
              :aria-label="`排序 ${taskTypes.get(row.taskId)?.name ?? row.taskId}，第 ${index + 1} 项`"
              aria-keyshortcuts="ArrowUp ArrowDown" title="拖动排序，也可使用方向键"
              @dragstart="startDrag($event, row.id)" @dragend="finishDrag" @keydown="moveByKey($event, index)">
              <GripVertical :size="16"/>
            </button>
            <button class="task-select" type="button" data-testid="task-select" :aria-pressed="parametersOpen && selected?.id === row.id"
              @click="selectTask(row.id)">
              <span class="task-symbol" :style="{ '--symbol': taskSymbols.get(row.taskId)?.color }">
                <component :is="taskSymbols.get(row.taskId)?.icon ?? Gamepad2" :size="17"/>
              </span>
              <strong>{{ taskTypes.get(row.taskId)?.name ?? row.taskId }}</strong>
              <small v-if="!validParams(row, plugin)" class="failed">参数无效</small>
              <small v-else class="task-summary">{{ taskSymbols.get(row.taskId)?.summary ?? taskTypes.get(row.taskId)?.category }}</small>
              <ChevronRight class="row-chevron" :size="15"/>
            </button>
            <div class="flex row-actions">
              <button class="icon-btn" type="button" data-testid="task-move-up" :disabled="index === 0"
                :aria-label="`上移第 ${index + 1} 项`" title="上移" @click="reorder(index, index - 1)"><ArrowUp/></button>
              <button class="icon-btn" type="button" data-testid="task-move-down" :disabled="index === rows.length - 1"
                :aria-label="`下移第 ${index + 1} 项`" title="下移" @click="reorder(index, index + 1)"><ArrowDown/></button>
              <button class="icon-btn remove-task" type="button" data-testid="task-remove"
                :aria-label="`移除第 ${index + 1} 项`" title="移除任务" @click="removeTask(index)"><Trash2/></button>
            </div>
          </li>
        </TransitionGroup>
      </div>
      <p v-if="!rows.length" class="task-empty muted">{{ embedded ? '可按需添加此账号的附加任务。' : '添加至少一项任务后即可保存。' }}</p>
      <div class="task-add">
        <select v-model="typeToAdd" data-testid="task-type-to-add" aria-label="选择要添加的任务"
          :disabled="rows.length >= maxTasks">
          <optgroup v-for="category in categories" :key="category" :label="category ?? plugin.name">
            <option v-for="task in plugin.tasks.filter(t => t.category === category)" :key="task.id" :value="task.id">{{ task.name }}</option>
          </optgroup>
        </select>
        <button class="btn outline" type="button" data-testid="task-add" :disabled="!typeToAdd || rows.length >= maxTasks"
          @click="addTask"><Plus/>添加任务</button>
      </div>
      <slot name="actions"/>
    </section>

    <!-- 旧表单同步卸载，避免快速切换同类任务时短暂存在两套可编辑参数。 -->
      <section v-if="selected && selectedType" v-show="parametersOpen" :key="selected.id" class="task-details" :aria-labelledby="uid + '-parameters'">
        <header class="parameter-heading">
          <h4 :id="uid + '-parameters'">{{ selectedType.name }}</h4>
          <button class="icon-btn" type="button" aria-label="收起任务参数" data-testid="task-parameters-close"
            @click="parametersOpen = false"><X :size="16"/></button>
        </header>
        <p>{{ selectedType.description }}</p>
        <template v-if="selected.taskId === 'probe-window'">
          <label class="check-control switch-control">
            <input type="checkbox" role="switch" data-testid="field-requireDailyPage" :checked="selected.params.requireDailyPage === true"
              @change="setParam('requireDailyPage', $event)">
            要求当前显示活跃度页
          </label>
          <small>开启后，请先打开索拉指南的活跃度页。</small>
        </template>
        <div v-else-if="selected.taskId === 'inspect-daily' || selected.taskId === 'review-rewards'" class="task-parameters">
          <label class="control">两次识别间隔（毫秒）
            <input type="number" :min="minInterval" :max="maxInterval" step="1" required
              data-testid="field-sampleIntervalMs" :value="selected.params.sampleIntervalMs"
              :aria-invalid="!validNumber(selected.params.sampleIntervalMs, minInterval, maxInterval)"
              @input="setParam('sampleIntervalMs', $event)">
            <small>300–3000 毫秒</small>
          </label>
          <label v-if="selected.taskId === 'inspect-daily'" class="control">最低活跃度
            <input type="number" min="0" :max="maxScore" step="1" required
              data-testid="field-minimumScore" :value="selected.params.minimumScore"
              :aria-invalid="!validNumber(selected.params.minimumScore, 0, maxScore)"
              @input="setParam('minimumScore', $event)">
            <small>0–999，填 0 时只读取数值</small>
          </label>
          <div v-else class="review-option">
            <label class="check-control switch-control">
              <input type="checkbox" role="switch" data-testid="field-requireExplicitStatus" :checked="selected.params.requireExplicitStatus === true"
                @change="setParam('requireExplicitStatus', $event)">
              仅接受明确的领取状态
            </label>
            <small>开启后，只有明确识别出已领取或可领取才确认结果。画面全部为「前往」时无法确认。</small>
          </div>
        </div>
        <template v-else>
          <div class="task-parameters">
            <template v-for="(initial, key) in selectedType.defaults" :key="key">
              <fieldset v-if="key === 'effectiveStats'" class="stats">
                <legend>有效词条</legend>
                <label v-for="stat in stats" :key="stat" class="check-control">
                  <input type="checkbox" :checked="selectedStats(selected.params[key]).includes(stat)" @change="toggleStat(stat)">{{ stat }}
                </label>
              </fieldset>
              <label v-else-if="typeof initial === 'boolean'" class="check-control switch-control">
                <input type="checkbox" role="switch" :data-testid="'field-' + key" :checked="selected.params[key] === true"
                  @change="setParam(key, $event)">
                {{ fields[key]?.label ?? key }}
              </label>
              <label v-else-if="key !== 'accounts'" class="control">{{ fields[key]?.label ?? key }}
                <select v-if="fields[key]?.choices" :data-testid="'field-' + key" :value="selected.params[key]"
                  @change="setParam(key, $event)">
                  <option v-for="choice in fields[key].choices" :key="choice">{{ choice }}</option>
                </select>
                <input v-else :type="typeof initial === 'number' ? 'number' : 'text'" :data-testid="'field-' + key"
                  :value="selected.params[key]" :min="fields[key]?.min" :max="fields[key]?.max"
                  :aria-invalid="!validField(key, selected.params[key], initial)" @input="setParam(key, $event)">
                <small v-if="fields[key]?.hint">{{ fields[key].hint }}</small>
                <small v-else-if="typeof initial === 'number'">{{ fields[key]?.min }}–{{ fields[key]?.max }}</small>
              </label>
            </template>
          </div>
          <AccountCards v-if="!embedded && selected.taskId === 'multi-account-daily'"
            :cards="selected.params.accounts as AccountCard[]" :shared="selected.params" @change="assign('accounts', $event)">
            <template #default="{ rows: tasks, update }">
              <WutheringSettings embedded :plugin="subPlugin" :config="{ tasks }" @update:config="update($event.tasks)"/>
            </template>
          </AccountCards>
          <small v-if="embedded && extraIssue(selected)" class="failed">{{ extraIssue(selected) }}</small>
          <small v-if="optionIssue(selected.taskId, selected.params)" class="failed">{{ optionIssue(selected.taskId, selected.params) }}</small>
        </template>
      </section>
  </div>
</template>

<style scoped>
.wuthering-settings { display: grid; gap: 18px; align-items: start; min-width: 0; }
.wuthering-settings.two-columns { grid-template-columns: minmax(0, 1.8fr) minmax(240px, 1fr); }
.task-settings { min-width: 0; }
h3, h4 { margin: 0; font-size: 14px; font-weight: 600; }
.control { display: grid; gap: 5px; min-width: 0; font-size: 13px; font-weight: 500; }
.control small { font-weight: 400; }
.control input, select {
  height: 35px; min-width: 0; padding: 0 9px; border: 1px solid var(--line); border-radius: 7px;
  background: var(--surface); font-weight: 400;
}
.control input { width: 100%; }
.control input[aria-invalid=true] { border-color: #d45c63; }
.task-heading { justify-content: space-between; gap: 12px; margin: 3px 0 8px; }
.task-heading > small { white-space: nowrap; }
.task-list-window { max-height: min(36vh, 345px); overflow-y: auto; margin: 0 -3px; }
.task-list-window.compact { max-height: 205px; }
.task-order { list-style: none; padding: 3px; margin: 0; }
.task-row {
  display: grid; grid-template-columns: auto minmax(0, 1fr) auto; align-items: center;
  margin-bottom: 6px; border: 1px solid var(--line); border-radius: 11px; padding: 2px 6px;
  transition: opacity .16s, background-color .16s, border-color .16s;
}
.task-row:last-child { margin-bottom: 0; }
.task-row[data-selected=true] { background: #f2f3ff; border-color: #bcc2ff; }
.task-row[data-dragged=true] { opacity: .5; }
.task-row[data-drop-target=true] { border-color: var(--plugin-accent, var(--accent)); background: #eaedff; }
.task-order-move { transition: transform .16s; }
.task-grip { width: 23px; color: #73809b; cursor: grab; }
.task-grip:active { cursor: grabbing; }
.task-select { gap: 8px; min-width: 0; min-height: 48px; padding: 5px 7px; text-align: left; line-height: 1.35; }
.task-select strong { overflow-wrap: anywhere; font-size: 13px; }
.task-select small { flex-shrink: 0; }
.task-symbol {
  --symbol: #5965a9;
  display: grid; place-items: center; width: 28px; height: 28px; flex: none; border-radius: 7px;
  color: var(--symbol); background: color-mix(in srgb, var(--symbol) 11%, white);
}
.row-chevron { margin-left: auto; color: var(--muted); }
.row-actions .icon-btn { width: 26px; height: 28px; }
.row-actions .icon-btn:not(:disabled):hover { color: #145cc3; background: #dbeaff; }
.row-actions .remove-task:not(:disabled):hover { color: #ad2434; background: #fce9ed; }
.task-empty { padding: 20px 12px; border: 1px dashed var(--line); border-radius: 10px; margin: 0; }
.task-add { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 10px; }
.task-add select { flex: 1 1 135px; font-size: 13px; }
.task-add .btn { padding-inline: 10px; }
.task-details { min-width: 0; padding: 15px 17px; border: 1px solid var(--line); border-radius: 14px; background: #f7f8fc; }
.task-details { animation: enter .16s ease-out; }
.parameter-heading { display: flex; align-items: center; justify-content: space-between; min-width: 0; gap: 8px; }
.parameter-heading .icon-btn { margin-right: -5px; }
.task-details p { margin: 5px 0 11px; color: var(--muted); font-size: 12px; line-height: 1.55; }
.task-parameters { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(150px, 100%), 1fr)); gap: 9px 12px; }
.check-control { display: flex; align-items: center; gap: 8px; font-size: 13px; min-height: 32px; line-height: 1.45; }
.check-control input { margin: 0; accent-color: var(--plugin-accent, var(--accent)); }
.switch-control { flex-direction: row-reverse; justify-content: space-between; }
.switch-control input {
  appearance: none; cursor: pointer; flex: none; width: 32px; height: 18px; border-radius: 10px;
  border: 1px solid #77849b; background: radial-gradient(circle at 8px 50%, #fff 5px, transparent 5.5px) #77849b;
  transition: background-color .16s, border-color .16s;
}
.switch-control input:checked {
  border-color: var(--plugin-accent, var(--accent));
  background: radial-gradient(circle at 22px 50%, #fff 5px, transparent 5.5px) var(--plugin-accent, var(--accent));
}
@media (forced-colors: active) {
  .switch-control input { appearance: auto; width: auto; height: auto; }
}
.check-control + small { display: block; margin-top: 5px; line-height: 1.55; }
.stats { grid-column: 1 / -1; min-width: 0; display: grid; grid-template-columns: repeat(auto-fit, minmax(min(125px,100%), 1fr)); border: 1px solid var(--line); border-radius: 7px; }
.stats legend { font-size: 13px; }
@container (max-width: 710px) {
  .wuthering-settings.two-columns { grid-template-columns: minmax(0, 1fr); }
}
@container (max-width: 450px) {
  .task-summary { display: none; }
}
</style>
