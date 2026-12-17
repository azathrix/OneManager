<script lang="ts">
import type { Plugin, PluginTask, Profile } from '../../model'
import AccountCards, { cardIssue, type AccountCard } from './AccountCards.vue'
import { combatDefaults, teamCombat, validRotation } from './combatLibrary'
import { echoRoutes, teamExample, fields, validField, optionIssue, selectedStats, stats } from './wutheringFields'
import { isFunctionalTask, newParams, trainingParams, type WutheringWorkspace } from './wutheringWorkspace'

type TaskRow = { id: string; taskId: string; enabled?: boolean; params: Record<string, unknown> }
type TeamSlot = 'combat' | 'firstCombat' | 'secondCombat'
type TeamBinding = Partial<Record<TeamSlot | 'training', string>>
type TeamBindings = Record<string, TeamBinding>
const wastesTaskId = 'whimpering-wastes'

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

function isRecord(value: unknown): value is Record<string, unknown> {
  return Boolean(value && typeof value === 'object' && !Array.isArray(value))
}

function validCombat(value: unknown, initial: unknown) {
  return isRecord(value) && isRecord(initial) &&
    Object.entries(initial).every(([key, defaultValue]) => key === 'rotation' || validField(key, value[key], defaultValue)) &&
    Object.entries(value).every(([key, setting]) => key === 'rotation' ? validRotation(setting) : validField(key, setting, combatDefaults[key]))
}

function bindingsFor(config: Profile['config'], rowId: string): TeamBinding {
  const bindings = config.teamBindings
  return isRecord(bindings) && Object.hasOwn(bindings, rowId) && isRecord(bindings[rowId]) ? bindings[rowId] as TeamBinding : {}
}

function bindingIssue(row: TaskRow, config: Profile['config']) {
  if (row.taskId !== wastesTaskId) return ''
  const { firstCombat, secondCombat } = bindingsFor(config, row.id)
  return typeof firstCombat === 'string' && firstCombat.trim() && typeof secondCombat === 'string' && secondCombat.trim()
    ? '' : '请选择冥歌海墟上半场和下半场的队伍。'
}

const allowedExtras = new Set([
  'probe-window', 'inspect-daily', 'review-rewards', 'claim-daily', 'skip-dialog', 'auto-pickup',
  'auto-combat', 'reset-mouse', 'continuous-assist', 'tacet', 'forgery', 'simulation', 'cultivation',
  'nightmare-nest', 'farm-echo', 'weekly-garden',
])

function extraIssue({ taskId, params }: TaskRow) {
  if (params.approachTarget) return '账号附加任务不支持自动接近。'
  if (!allowedExtras.has(taskId)) return '此任务需要手动准备页面，不能作为账号附加任务。'
  if (taskId === 'claim-daily' && !params.autoNavigate) return '账号附加任务需要开启自动导航。'
  if (taskId === 'farm-echo' && params.travelMode === '当前位置') return '账号附加任务须从指南进入首领挑战。'
  if (taskId === 'continuous-assist' && (params.autoLogin || params.fastTravel)) return '请关闭自动登录与快速旅行，以便核对账号。'
  return ''
}

// Only fields added after 0.3.6 may be missing in a saved table or account card.
function resolvedRow(row: TaskRow, plugin: Plugin): TaskRow {
  const combat = plugin.tasks.find(task => task.id === row.taskId)?.defaults.combat
  if (combat && typeof combat === 'object') {
    const current = row.params.combat
    if (current !== undefined && (!current || typeof current !== 'object' || Array.isArray(current))) return row
    return { ...row, params: { approachTarget: false, ...row.params, combat: { ...combat, ...current } } }
  }
  if (row.taskId === 'enhance-echoes') return { ...row, params: {
    maxEchoes: 1, lockPassing: false, discardRejected: false, requireFirstEffective: false, requireEffectiveBeforeCrit: false,
    ...row.params,
  } }
  if (!['auto-combat', 'continuous-assist'].includes(row.taskId)) return row
  return { ...row, params: {
    useEchoSkill: false, rotateTeam: false, teamCharacters: '', healerSlot: 0, healBelowPercent: 40, heavyAttackMs: 0,
    ...row.params,
  } }
}

function validParams(row: TaskRow, plugin: Plugin): boolean {
  const { taskId, params } = resolvedRow(row, plugin)
  switch (taskId) {
    case 'probe-window':
      return typeof params.requireDailyPage === 'boolean'
    case 'inspect-daily':
      return validNumber(params.sampleIntervalMs, minInterval, maxInterval) && validNumber(params.minimumScore, 0, maxScore)
    case 'review-rewards':
      return validNumber(params.sampleIntervalMs, minInterval, maxInterval) && typeof params.requireExplicitStatus === 'boolean'
    default: {
      const schema = plugin.tasks.find(task => task.id === taskId)?.defaults
      return !!schema && Object.keys(params).every(key => Object.hasOwn(schema, key) ||
        (key === 'rotation' && ['auto-combat', 'continuous-assist'].includes(taskId) && validRotation(params.rotation))) &&
        Object.entries(schema).every(([key, initial]) => {
          if (key === 'combat' || key === 'firstCombat' || key === 'secondCombat') return validCombat(params[key], initial)
          if (key === 'rotation') return params.rotation === undefined || validRotation(params.rotation)
          if (['cardStartHour','cardEndHour','previewOnly','targetCharacter','selectTarget','dailyLimit','reserveWaveplates','useAvailable','doubleReward','byOutput','allNests','dungeonName'].includes(key) && params[key] === undefined) return true
          if (key === 'nestNames' && params.allNests) return typeof params.nestNames === 'string'
          if (key !== 'accounts') return validField(key, params[key], initial)
          const cards = params.accounts as AccountCard[]
          return Array.isArray(cards) && !cardIssue(cards, params) && cards.every(card =>
            Array.isArray(card.tasks) && card.tasks.length <= 8 && card.tasks.every(row =>
              isTaskRow(row) && !('enabled' in row) && !extraIssue(row) && validParams(row, plugin)))
        }) && !optionIssue(taskId, params)
    }
  }
}

export function validWutheringConfig(config: Profile['config'], plugin: Plugin) {
  const rows = taskRows(config.tasks)
  return Array.isArray(config.tasks) && rows.length === config.tasks.length &&
    rows.length >= 1 && rows.length <= tableLimit && new Set(rows.map(row => row.id)).size === rows.length &&
    rows.some(row => row.enabled !== false) && rows.every(row => {
      const task = plugin.tasks.find(item => item.id === row.taskId)
      return (!('enabled' in row) || typeof row.enabled === 'boolean') && Boolean(row.id.trim()) &&
        Boolean(task && (config.flowVersion !== 1 || isFunctionalTask(task))) && !bindingIssue(row, config) && validParams(row, plugin)
    })
}
</script>

<script setup lang="ts">
import { computed, nextTick, ref, useId, watch } from 'vue'
import { ArrowDown, ArrowUp, ChevronRight, Copy, Gamepad2, GripVertical, Plus, ToggleLeft, ToggleRight, Trash2, X } from '@lucide/vue'
import GoalPicker from './GoalPicker.vue'
import { goals, goalCategories, goalName, goalCategory } from './goals'
import { goalSummary } from './notes'
import { moveTo, useSortable } from '../../plugins/sortable'

const props = defineProps<{ plugin: Plugin; embedded?: boolean; workspace?: WutheringWorkspace }>()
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
const v1 = computed(() => config.value.flowVersion === 1)
const rows = computed(() => taskRows(config.value.tasks).map(row => resolvedRow(row, props.plugin)))
const activeCount = computed(() => rows.value.filter(row => row.enabled !== false).length)
const addableTasks = computed(() => props.plugin.tasks.filter(isFunctionalTask).map(task => ({
  ...task, name: goalName(task.id), category: goalCategory(task.id),
})))
const categories = computed(() => goalCategories.filter(name => addableTasks.value.some(task => task.category === name)))
const taskTypes = computed(() => new Map(addableTasks.value.map(task => [task.id, task])))
const typeToAdd = ref('')
watch(addableTasks, tasks => {
  if (!tasks.some(task => task.id === typeToAdd.value)) typeToAdd.value = tasks[0]?.id ?? ''
}, { immediate: true })
const selectedId = ref('')
const parametersOpen = ref(true)
const selected = computed(() => rows.value.find(row => row.id === selectedId.value) ?? rows.value[0])
const selectedType = computed(() => selected.value && taskTypes.value.get(selected.value.taskId))
const combatSchema = computed(() => selectedType.value?.defaults.combat as Record<string, unknown> | undefined)
const combatValues = computed(() => (selected.value?.params.combat ?? {}) as Record<string, unknown>)
const selectedBinding = computed(() => selected.value ? bindingsFor(config.value, selected.value.id) : {})
const bindingSlots = computed(() => {
  if (selected.value?.params.previewOnly) return []
  if (!v1.value || !props.workspace || !selectedType.value) return []
  if (selectedType.value.id === wastesTaskId) return [
    { key: 'firstCombat', label: '上半场队伍' }, { key: 'secondCombat', label: '下半场队伍' },
  ] as const
  return combatSchema.value ? [{ key: 'combat', label: '战斗队伍' }] as const : []
})
const selectedIssue = computed(() => selected.value &&
  (bindingIssue(selected.value, config.value) || optionIssue(selected.value.taskId, selected.value.params)))
const taskList = ref<HTMLDivElement>()
const {
  source: dragged, target: dropTarget, start: startDrag, over: dragOver, drop: dropTask, finish: finishDrag,
} = useSortable((source, target) => {
  const from = rows.value.findIndex(row => row.id === source)
  const to = rows.value.findIndex(row => row.id === target)
  reorder(from, to)
})

function updateRows(tasks: TaskRow[], changed?: TeamBindings) {
  const next: Profile['config'] = { ...config.value, tasks }
  if (changed) {
    if (Object.keys(changed).length) next.teamBindings = changed
    else delete next.teamBindings
  }
  config.value = next
}

function selectTask(id: string) {
  selectedId.value = id
  parametersOpen.value = true
}

async function insertTask(row: Omit<TaskRow, 'id'>, index = rows.value.length, binding?: TeamBinding) {
  if (rows.value.length >= maxTasks.value) return
  const id = Array.from(crypto.getRandomValues(new Uint32Array(3)), value => value.toString(16).padStart(8, '0')).join('')
  const next = rows.value.slice()
  next.splice(index, 0, { ...row, id, params: JSON.parse(JSON.stringify(row.params)) })
  updateRows(next, binding && Object.keys(binding).length ? { ...config.value.teamBindings as TeamBindings, [id]: { ...binding } } : undefined)
  selectTask(id)
  await nextTick()
  const list = taskList.value
  const item = list?.querySelector(`[data-task-id="${id}"]`)
  if (list && item) list.scrollTop += Math.max(0, item.getBoundingClientRect().bottom - list.getBoundingClientRect().bottom + 3)
}

function addTask(taskId: string) {
  const task = addableTasks.value.find(item => item.id === taskId)
  if (!task) return
  const workspace = props.workspace
  const params = v1.value && workspace ? newParams(task, workspace) : task.defaults
  const defaultTeamId = v1.value && workspace && isRecord(task.defaults.combat) ? workspace.defaultTeamId : ''
  const combat = defaultTeamId && workspace ? teamCombat(workspace.library, defaultTeamId) : undefined
  void insertTask({ taskId, params: combat ? { ...params, combat } : params }, rows.value.length,
    combat ? { combat: defaultTeamId } : undefined)
}

function copyTask(row: TaskRow, index: number) {
  const { taskId, enabled, params } = row
  void insertTask({ taskId, params, ...('enabled' in row ? { enabled } : {}) }, index, bindingsFor(config.value, row.id))
}

function toggleTask(row: TaskRow) {
  updateRows(rows.value.map(entry => entry.id === row.id ? { ...entry, enabled: row.enabled === false } : entry))
}

function removeTask(index: number) {
  const id = rows.value[index]?.id
  if (!id) return
  const remaining = rows.value.filter((_, position) => position !== index)
  if (id === selected.value?.id) {
    selectedId.value = remaining[Math.min(index, remaining.length - 1)]?.id ?? ''
  }
  const bindings = { ...config.value.teamBindings as TeamBindings }
  delete bindings[id]
  updateRows(remaining, bindings)
}

function setBinding(slot: TeamSlot, event: Event) {
  const row = selected.value
  const task = selectedType.value
  const workspace = props.workspace
  if (!row || !task || !workspace) return
  const id = (event.target as HTMLSelectElement).value
  const combat = id ? teamCombat(workspace.library, id) : undefined
  if (id && !combat) return
  const binding = { ...selectedBinding.value }
  if (combat) binding[slot] = id
  else delete binding[slot]
  const bindings = { ...config.value.teamBindings as TeamBindings, [row.id]: binding }
  if (!Object.keys(binding).length) delete bindings[row.id]
  const updated = { ...row, params: { ...row.params, [slot]: combat ?? task.defaults[slot] } }
  updateRows(rows.value.map(item => item.id === row.id ? updated : item), bindings)
}

function showParam(task: PluginTask, key: string) {
  if (selectedBinding.value.training && ['targetCharacter','selectTarget','dailyLimit','category','runs','waveplateLimit','reserveWaveplates','untilDaily'].includes(key)) return false
  if (key === 'selectTarget' && !selected.value?.params.targetCharacter) return false
  if (key === 'autoNavigate' || key === 'sampleIntervalMs') return false
  if (key === 'combat' || key === 'firstCombat' || key === 'secondCombat' || key === 'rotation') return false
  return !(key === 'useLiberation' && selectedBinding.value.combat && isRecord(task.defaults.combat))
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

function setParam(key: string, event: Event, combat = false) {
  const row = selected.value
  if (!row) return
  const input = event.target as HTMLInputElement
  const value = input.type === 'checkbox' ? input.checked : input.type !== 'number' ? input.value : Number.isNaN(input.valueAsNumber) ? '' : input.valueAsNumber
  if (combat) assign('combat', { ...combatValues.value, [key]: value })
  else if (key==='targetCharacter' && !value) patchTask({targetCharacter:'',selectTarget:false})
  else assign(key, value)
}

function toggleStat(stat: string) {
  const choice = selectedStats(selected.value?.params.effectiveStats)
  assign('effectiveStats', (choice.includes(stat) ? choice.filter(s => s !== stat) : [...choice, stat]).join('、'))
}

function fillTeam() {
  const slots = { teamCharacters: teamExample, healerSlot: 2 }
  patchTask(combatSchema.value ? { combat: { ...combatValues.value, ...slots } } : slots)
}

function fillRoute(route: typeof echoRoutes[number]) {
  patchTask(route.task === 'farm-echo'
    ? { boss: route.target, travelMode: route.page, bossLevel: 0 }
    : { nestNames: route.target })
}

function assign(key: string, value: unknown) {
  patchTask({ [key]: value })
}

function linkTraining(event: Event) {
  const row = selected.value
  if (!row || row.taskId !== 'cultivation') return
  const id = (event.target as HTMLSelectElement).value
  const plan = props.workspace?.training?.find(p => p.id === id)
  if (id && !plan) return
  const binding = { ...selectedBinding.value }
  if (id) binding.training = id
  else delete binding.training
  const bindings = { ...config.value.teamBindings as TeamBindings, [row.id]: binding }
  if (!Object.keys(binding).length) delete bindings[row.id]
  const updated = plan ? { ...row, params: { ...row.params, ...trainingParams(plan) } } : row
  updateRows(rows.value.map(item => item.id === row.id ? updated : item), bindings)
}

function applyTraining(event: Event) {
  const select = event.target as HTMLSelectElement
  const plan = props.workspace?.training?.[select.selectedIndex - 1]
  if (plan) {
    patchTask(trainingParams(plan))
  }
  select.selectedIndex = 0
}
function patchTask(options: Record<string, unknown>) {
  const row = selected.value
  if (!row) return
  const updated = { ...row, params: { ...row.params, ...options } }
  updateRows(rows.value.map(entry => entry.id === row.id ? updated : entry))
}
</script>

<template>
  <div class="wuthering-settings" :class="{ 'two-columns': !embedded && selected && parametersOpen }">
    <section class="task-settings" :aria-labelledby="uid + '-task'">
      <slot name="heading"/>
      <header class="flex task-heading">
        <h3 :id="uid + '-task'">任务顺序</h3>
        <small v-if="!embedded && activeCount !== rows.length">{{ activeCount }} / {{ rows.length }} 项启用</small>
        <small v-else>{{ rows.length }} 项</small>
      </header>
      <div ref="taskList" class="task-list-window" :class="{ compact: embedded }">
        <TransitionGroup tag="ol" name="task-order" class="task-order" data-testid="task-order" aria-label="执行顺序">
          <li v-for="(row, index) in rows" :key="row.id" class="task-row" data-testid="task-row"
            :data-task-id="row.id" :data-task-type="row.taskId"
            :data-enabled="embedded ? undefined : row.enabled !== false"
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
              <span class="task-symbol">
                <component :is="goals[row.taskId]?.icon ?? Gamepad2" :size="17"/>
              </span>
              <span class="task-text" :class="{ 'embedded-task-text': embedded }">
                <strong>{{ taskTypes.get(row.taskId)?.name ?? row.taskId }}</strong>
                <small v-if="bindingIssue(row, config)" class="failed">需选择两队</small>
                <small v-else-if="!validParams(row, plugin)" class="failed">参数无效</small>
                <small v-else-if="!embedded && row.enabled === false">已禁用</small>
                <small v-else class="task-summary">{{ goalSummary(row.taskId, row.params) || goalCategory(row.taskId) }}</small>
              </span>
              <ChevronRight class="row-chevron" :size="15"/>
            </button>
            <div class="flex row-actions">
              <button v-if="!embedded" class="icon-btn task-toggle" type="button" role="switch" data-testid="task-toggle"
                :aria-checked="row.enabled !== false" :aria-label="`执行第 ${index + 1} 项`"
                :title="row.enabled === false ? '启用任务' : '禁用任务'" @click="toggleTask(row)">
                <ToggleLeft v-if="row.enabled === false" :size="18"/><ToggleRight v-else :size="18"/>
              </button>
              <button v-if="!embedded" class="icon-btn" type="button" data-testid="task-copy"
                :disabled="rows.length >= maxTasks" :aria-label="`复制第 ${index + 1} 项`"
                title="复制任务" @click="copyTask(row, index + 1)"><Copy/></button>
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
      <p v-else-if="!embedded && !activeCount" class="task-warning failed" role="status">至少启用一项任务后即可保存。</p>
      <div class="task-add">
        <GoalPicker v-if="!embedded" :game-name="plugin.name" :tasks="addableTasks" :full="rows.length >= maxTasks" @add="addTask"/>
        <select v-model="typeToAdd" data-testid="task-type-to-add" aria-label="选择要添加的任务"
          :disabled="rows.length >= maxTasks">
          <optgroup v-for="category in categories" :key="category" :label="category ?? plugin.name">
            <option v-for="task in addableTasks.filter(t => t.category === category)" :key="task.id" :value="task.id">{{ task.name }}</option>
          </optgroup>
        </select>
        <button class="btn outline" type="button" data-testid="task-add" :disabled="!typeToAdd || rows.length >= maxTasks"
          @click="addTask(typeToAdd)"><Plus/>添加任务</button>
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
        <p v-if="['claim-all-mail', 'claim-battle-pass'].includes(selected.taskId)">{{ goals[selected.taskId].summary }}</p>
        <template v-else>
          <div class="task-parameters" :class="{ 'reward-options': selected.taskId === 'claim-daily' }">
            <label v-if="selected.taskId === 'cultivation' && workspace?.training?.length" class="control">关联培养方案
              <select data-testid="training-link" :value="selectedBinding.training ?? ''" @change="linkTraining">
                <option value="">独立配置</option>
                <option v-for="plan in workspace.training" :key="plan.id" :value="plan.id">{{ plan.name }}</option>
              </select>
            </label>
            <p v-if="selectedBinding.training" data-testid="training-summary">
              {{ selected.params.targetCharacter || '当前角色' }} · {{ selected.params.category }}
              {{ selected.params.previewOnly ? '仅查看缺口' : '最多 ' + selected.params.runs + ' 轮，限 ' + selected.params.waveplateLimit + ' 波片，保留 ' + selected.params.reserveWaveplates + ' 波片' }}
              {{ selected.params.selectTarget && !selected.params.previewOnly ? '· 允许切换游戏内目标' : '' }}
              · 随方案更新，切回独立配置可保留副本
            </p>
            <label v-else-if="selected.taskId === 'cultivation' && workspace?.training?.length" class="control">复制参数
              <select data-testid="training-apply" @change="applyTraining">
                <option>套用保存的方案…</option>
                <option v-for="plan in workspace.training" :key="plan.name">{{ plan.name }}</option>
              </select>
            </label>
            <template v-for="(initial, key) in selectedType.defaults" :key="key">
              <template v-if="!showParam(selectedType, key) || (key === 'nestNames' && selected.params.allNests) || (selected.params.previewOnly && !['previewOnly','targetCharacter','category'].includes(key)) || (key === 'guideIndex' && selected.params.dungeonName) || (key === 'approachTarget' && embedded) || (key === 'guideIndex' && selected.taskId === 'farm-echo' && selected.params.approachTarget)" />
              <fieldset v-else-if="key === 'effectiveStats'" class="stats">
                <legend>有效词条</legend>
                <label v-for="stat in stats" :key="stat" class="check-control">
                  <input type="checkbox" :checked="selectedStats(selected.params[key]).includes(stat)" @change="toggleStat(stat)">{{ stat }}
                </label>
              </fieldset>
              <label v-else-if="key === 'guideIndex' && ['tacet', 'forgery'].includes(selected.taskId)" class="control">
                {{ selected.taskId === 'tacet' ? '无音区目标' : '凝素领域目标' }}
                <select data-testid="field-guideIndex" :value="selected.params.guideIndex" @change="assign('guideIndex', Number(($event.target as HTMLSelectElement).value))">
                  <option v-for="n in 30" :key="n" :value="n">指南第 {{ n }} 项</option>
                </select>
              </label>
              <label v-else-if="typeof initial === 'boolean'" class="check-control switch-control">
                <input type="checkbox" role="switch" :data-testid="'field-' + key" :checked="selected.params[key] === true"
                  @change="setParam(key, $event)">
                {{ fields[key]?.label ?? key }}
              </label>
              <label v-else-if="key !== 'accounts' && !(embedded && key === 'heavyAttackMs')" class="control">{{ fields[key]?.label ?? key }}
                <select v-if="fields[key]?.choices" :data-testid="'field-' + key" :value="selected.params[key]"
                  @change="setParam(key, $event)">
                  <option v-for="choice in fields[key].choices" :key="choice">{{ choice }}</option>
                </select>
                <input v-else :type="typeof initial === 'number' ? 'number' : 'text'" :data-testid="'field-' + key"
                  :value="selected.params[key] ?? initial" :min="fields[key]?.min" :max="fields[key]?.max"
                  :aria-invalid="!validField(key, selected.params[key] ?? initial, initial)" @input="setParam(key, $event)">
                <small v-if="fields[key]?.hint">{{ fields[key].hint }}</small>
                <small v-else-if="typeof initial === 'number'">{{ fields[key]?.min }}–{{ fields[key]?.max }}</small>
              </label>
            </template>
          </div>
          <aside v-if="!embedded && echoRoutes.some(r => r.task === selected.taskId)" class="task-advice">
            <strong>接近路线</strong>
            <button v-for="route in echoRoutes.filter(r => r.task === selected.taskId)" :key="route.target" type="button"
              data-testid="fill-route" @click="fillRoute(route)">填入{{ route.page }} · {{ route.target }}</button>
            <small>填入会替换目标，首领沿用当前等级。开启接近后按名称定位，只在传送后目标居中且能读到距离时短按前进，偏离即停。</small>
          </aside>
          <small v-else-if="!embedded && selected.params.approachTarget">只在挑战目标已核对、能读到场地入口或奖励标记与距离时直行。方向或距离异常时停止。</small>
          <fieldset v-if="bindingSlots.length && workspace" class="task-team-binding">
            <legend>出战设置</legend>
            <p v-if="selected.taskId === wastesTaskId">按游戏中的上下半场分别选择队伍。开始挑战前，请在游戏中完成配队。</p>
            <div class="task-parameters">
              <label v-for="slot in bindingSlots" :key="slot.key" class="control">{{ slot.label }}
                <select :data-testid="'task-team-' + slot.key" :value="selectedBinding[slot.key] ?? ''" @change="setBinding(slot.key, $event)">
                  <option value="">{{ slot.key === 'combat' ? '使用任务默认设置' : '选择队伍' }}</option>
                  <option v-for="item in workspace.library.teams" :key="item.id" :value="item.id">{{ item.name }}</option>
                </select>
              </label>
            </div>
            <small v-if="!workspace.library.teams.length">先到队伍管理新建队伍，再回来选择。</small>
            <small v-else-if="selectedBinding.combat">队伍角色和战斗方案在游戏详情中维护。</small>
          </fieldset>
          <details v-if="!embedded && !selected.params.previewOnly && combatSchema && !selectedBinding.combat" class="combat-options">
            <summary data-testid="combat-options">战斗策略 · {{ combatValues.rotateTeam ? '队伍轮换' : '当前角色' }}</summary>
            <div class="task-parameters">
              <template v-for="(initial, key) in combatSchema" :key="key">
                <template v-if="key === 'rotation'"/>
                <label v-else-if="typeof initial === 'boolean'" class="check-control switch-control">
                  <input type="checkbox" role="switch" :data-testid="'combat-' + key" :checked="combatValues[key] === true"
                    @change="setParam(key, $event, true)">
                  {{ fields[key].label }}
                </label>
                <label v-else class="control">{{ fields[key].label }}
                  <input :type="typeof initial === 'number' ? 'number' : 'text'" :data-testid="'combat-' + key"
                    :value="combatValues[key]" :min="fields[key].min" :max="fields[key].max"
                    :aria-invalid="!validField(key, combatValues[key], initial)" @input="setParam(key, $event, true)">
                  <small v-if="fields[key].hint">{{ fields[key].hint }}</small>
                </label>
              </template>
            </div>
          </details>
          <aside v-if="!embedded && !v1 && (combatSchema || 'teamCharacters' in selectedType.defaults)" class="task-advice">
            <strong>角色专属策略</strong>
            <small>未适配的角色填「通用」。以游戏内队伍顺序为准，轮换、解放与重击需单独开启。</small>
            <button type="button" data-testid="fill-team" @click="fillTeam">填入{{ teamExample }} · 治疗位 2</button>
          </aside>
          <AccountCards v-if="!embedded && selected.taskId === 'multi-account-daily'"
            :cards="selected.params.accounts as AccountCard[]" :shared="selected.params" @change="assign('accounts', $event)">
            <template #default="{ rows: tasks, update }">
              <WutheringSettings embedded :plugin="subPlugin" :config="{ tasks }" @update:config="update($event.tasks)"/>
            </template>
          </AccountCards>
          <small v-if="embedded && extraIssue(selected)" class="failed">{{ extraIssue(selected) }}</small>
          <small v-if="selectedIssue" class="failed" role="status">{{ selectedIssue }}</small>
        </template>
      </section>
  </div>
</template>

<style scoped>
.task-advice { display: grid; gap: 7px; margin-top: 12px; padding: 12px; border: 1px solid var(--line); border-radius: 10px; font-size: 12px; line-height: 1.6; }
.task-advice button { justify-self: start; text-align: left; color: #4856bf; background: #eff1ff; border: 0; padding: 6px 9px; border-radius: 7px; }
.task-advice button:hover { background: #e3e7ff; }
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
.task-row[data-enabled=false] .task-select { color: var(--muted); }
.task-row[data-enabled=false] .task-symbol { color: #64748b; background: #edf0f4; }
.task-row[data-dragged=true] { opacity: .5; }
.task-row[data-drop-target=true] { border-color: var(--plugin-accent, var(--accent)); background: #eaedff; }
.task-order-move { transition: transform .16s; }
.task-grip { width: 23px; color: #73809b; cursor: grab; }
.task-grip:active { cursor: grabbing; }
.task-select { gap: 8px; min-width: 0; min-height: 48px; padding: 5px 7px; text-align: left; line-height: 1.35; }
.task-select strong { overflow-wrap: anywhere; font-size: 13px; }
.task-select small { flex-shrink: 0; }
.task-text { display: grid; min-width: 0; gap: 2px; }
.embedded-task-text { display: contents; }
.task-symbol {
  --symbol: #5965a9;
  display: grid; place-items: center; width: 28px; height: 28px; flex: none; border-radius: 7px;
  color: var(--symbol); background: color-mix(in srgb, var(--symbol) 11%, white);
}
.row-chevron { margin-left: auto; color: var(--muted); }
.row-actions .icon-btn { width: 26px; height: 28px; }
.row-actions .task-toggle[aria-checked=true] { color: var(--plugin-accent, var(--accent)); }
.row-actions .icon-btn:not(:disabled):hover { color: #145cc3; background: #dbeaff; }
.row-actions .remove-task:not(:disabled):hover { color: #ad2434; background: #fce9ed; }
.task-empty { padding: 20px 12px; border: 1px dashed var(--line); border-radius: 10px; margin: 0; }
.task-warning { margin: 8px 0 0; font-size: 12px; }
.task-add { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 10px; }
.task-add select { flex: 1 1 135px; font-size: 13px; }
.task-add .btn { padding-inline: 10px; }
.task-details { min-width: 0; padding: 15px 17px; border: 1px solid var(--line); border-radius: 14px; background: #f7f8fc; }
.task-details { animation: enter .16s ease-out; }
.parameter-heading { display: flex; align-items: center; justify-content: space-between; min-width: 0; gap: 8px; }
.parameter-heading .icon-btn { margin-right: -5px; }
.task-details p { margin: 5px 0 11px; color: var(--muted); font-size: 12px; line-height: 1.55; }
.task-parameters { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(150px, 100%), 1fr)); gap: 9px 12px; }
.combat-options { margin-top: 12px; border-top: 1px solid var(--line); }
.combat-options summary { padding: 12px 0 6px; font-size: 13px; color: var(--plugin-accent); font-weight: 600; cursor: pointer; }
.task-parameters.reward-options { grid-template-columns: 1fr; gap: 4px; }
.task-team-binding { display: grid; gap: 8px; min-width: 0; padding: 8px 10px 10px; margin: 13px 0 0; border: 1px solid var(--line); border-radius: 8px; }
.task-team-binding legend { padding: 0 4px; font-size: 13px; font-weight: 600; }
.task-team-binding p { margin: 0; }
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
  .task-row[data-enabled] .row-chevron { display: none; }
}
</style>
