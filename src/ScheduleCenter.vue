<script setup lang="ts">
import { computed, nextTick, reactive, ref, watch } from 'vue'
import { CalendarClock, Check, ChevronRight, GripVertical, Plus, Trash2, X } from '@lucide/vue'
import GameIcon from './GameIcon.vue'
import { game, isActive, itemRules, weekdays, type Group, type Plugin, type Profile, type Rule as ScheduleRule, type Run } from './model'

const props = defineProps<{
  groups: Group[]
  profiles: Profile[]
  plugins: Plugin[]
  runs: Run[]
  busy: boolean
  error: string
  selected: string
  saveGroup: (group: Group) => Promise<Group | undefined>
  removeGroup: (id: string) => Promise<boolean>
}>()
const emit = defineEmits<{ select: [id: string]; games: []; createTable: [gameId: string] }>()

type Rule = ScheduleRule & { key: number }
type GameDraft = { gameId: string; rules: Rule[] }
type Draft = Omit<Group, 'items'> & { items: GameDraft[] }
type DraftEntry = { draft: Draft; original: Group; baseline: string }
type SortTarget = { gameId: string; ruleKey?: number }

const everyDay = 127
const workdays = 31
const drafts = reactive(new Map<string, DraftEntry>())
const editingNew = ref(false)
const pickerOpen = ref(false)
const submitting = ref(false)
const deleting = ref<Draft>()
const nameField = ref<HTMLInputElement>()
const addGameButton = ref<HTMLButtonElement>()
const picker = ref<HTMLElement>()
const editor = ref<HTMLElement>()
const deleteDialog = ref<HTMLDialogElement>()
const drag = ref<SortTarget>()
const dropTarget = ref<SortTarget>()
const orderMessage = ref('')
let nextRuleKey = 0

const entry = computed(() => drafts.get(editingNew.value ? '' : props.selected))
const draft = computed(() => entry.value?.draft)
const working = computed(() => props.busy || submitting.value)
const installed = computed(() => new Map(props.plugins.map(plugin => [plugin.gameId, plugin.name])))
const profilesByGame = computed(() => {
  const grouped = new Map<string, Profile[]>()
  for (const profile of props.profiles) {
    const list = grouped.get(profile.gameId) ?? []
    list.push(profile)
    grouped.set(profile.gameId, list)
  }
  return grouped
})
const profilesFor = (gameId: string) => profilesByGame.value.get(gameId) ?? []
const title = (gameId: string) => installed.value.get(gameId) ?? game(gameId).title
const active = (id: string) => props.runs.some(run => run.group.id === id && isActive(run))
const available = computed(() => props.plugins.filter(plugin => !draft.value?.items.some(item => item.gameId === plugin.gameId)))
const missingPlugins = computed(() => draft.value?.items.filter(item => !installed.value.has(item.gameId)) ?? [])

function asGroup({ items, ...fields }: Draft): Group {
  return { ...fields, items: items.map(({ gameId, rules }) => ({
    gameId, rules: rules.map(({ profileId, days }) => ({ profileId, days })),
  })) }
}

function startDraft(group: Group) {
  const { items, ...fields } = group
  const draft: Draft = { ...fields, items: items.map(item => ({
    gameId: item.gameId, rules: itemRules(item).map(rule => ({ ...rule, key: ++nextRuleKey })),
  })) }
  drafts.set(group.id, { draft, original: group, baseline: JSON.stringify(asGroup(draft)) })
}

function changed(entry: DraftEntry) {
  return JSON.stringify(asGroup(entry.draft)) !== entry.baseline
}

watch(() => [props.selected, props.groups] as const, ([id, groups]) => {
  const group = groups.find(group => group.id === id)
  if (!group) return
  const cached = drafts.get(id)
  if (!cached || (!changed(cached) && JSON.stringify(group) !== JSON.stringify(cached.original))) startDraft(group)
}, { immediate: true })
watch(() => props.selected, id => {
  if (id) editingNew.value = false
  pickerOpen.value = false
  orderMessage.value = ''
})

const unsaved = computed(() => entry.value && (!entry.value.draft.id || changed(entry.value)))
defineExpose({ hasDraft: () => submitting.value || drafts.has('') || Array.from(drafts.values()).some(changed) })
// 下架的旧插件仍可关闭既有定时，保留后台所需的原始配置。
const disablingOnly = computed(() => {
  const current = entry.value
  if (!current?.original.enabled || current.draft.enabled) return false
  return JSON.stringify({ ...asGroup(current.draft), enabled: true }) === current.baseline
})

function availableProfile(item: GameDraft, rule: Rule) {
  return profilesFor(item.gameId).some(profile => profile.id === rule.profileId)
}

function ruleError(item: GameDraft, rule: Rule) {
  if (!rule.profileId) return '请选择任务表。'
  if (!availableProfile(item, rule)) return '此任务表不可用，请重新选择。'
  if (!rule.days || rule.days > everyDay) return '请至少选择一天。'
  if (item.rules.some(other => other.key !== rule.key && other.profileId === rule.profileId && (other.days & rule.days))) {
    return '同一任务表的执行日不能重叠。'
  }
  return ''
}

const canSave = computed(() => {
  const group = draft.value
  if (!group || !unsaved.value || working.value) return false
  if (disablingOnly.value) return true
  if (missingPlugins.value.length) return false
  return Boolean(group.name.trim() && group.time && Number.isInteger(group.retries) && group.retries >= 0 && group.retries <= 5 &&
    group.items.length && group.items.every(item => item.rules.length && item.rules.every(rule => !ruleError(item, rule))))
})

function select(id: string) {
  editingNew.value = !id
  pickerOpen.value = false
  orderMessage.value = ''
  if (id) emit('select', id)
}

async function create() {
  if (!drafts.has('')) {
    const used = new Set(props.groups.map(group => group.name))
    let number = props.groups.length + 1
    while (used.has(`调度表 ${number}`)) number++
    startDraft({ id: '', name: `调度表 ${number}`, time: '06:00', retries: 0, enabled: false, items: [], mode: 'live' })
  }
  select('')
  await nextTick()
  nameField.value?.focus()
  nameField.value?.select()
}

async function togglePicker(open: boolean) {
  pickerOpen.value = open
  await nextTick()
  if (open) {
    const button = picker.value?.querySelector<HTMLButtonElement>('.game-choices button:not(:disabled)')
    button?.focus()
  } else addGameButton.value?.focus()
}

async function addRule(item: GameDraft, days = 0) {
  const key = ++nextRuleKey
  item.rules.push({ key, profileId: '', days })
  await nextTick()
  editor.value?.querySelector<HTMLSelectElement>(`[data-rule-key="${key}"] select`)?.focus()
}

function addGame(gameId: string) {
  if (!draft.value || !available.value.some(plugin => plugin.gameId === gameId)) return
  const item = reactive<GameDraft>({ gameId, rules: [] })
  draft.value.items.push(item)
  pickerOpen.value = false
  if (profilesFor(gameId).length) void addRule(item, everyDay)
  else void nextTick(() => addGameButton.value?.focus())
}

function beginDrag(event: DragEvent, target: SortTarget) {
  if (working.value || !event.dataTransfer) {
    event.preventDefault()
    return
  }
  drag.value = target
  event.dataTransfer.effectAllowed = 'move'
  event.dataTransfer.setData('text/plain', target.gameId)
}

function endDrag() {
  drag.value = dropTarget.value = undefined
}

function matches(a: SortTarget | undefined, b: SortTarget) {
  return a?.gameId === b.gameId && a.ruleKey === b.ruleKey
}

function canDrop(target: SortTarget) {
  const source = drag.value
  if (!source || working.value) return false
  if (source.ruleKey === undefined) return target.ruleKey === undefined
  return target.ruleKey !== undefined && source.gameId === target.gameId
}

function dragOver(event: DragEvent, target: SortTarget) {
  if (!canDrop(target)) return
  event.preventDefault()
  if (event.dataTransfer) event.dataTransfer.dropEffect = 'move'
  dropTarget.value = matches(drag.value, target) ? undefined : target
}

function dragLeave(event: DragEvent, target: SortTarget) {
  if (event.relatedTarget instanceof Node && (event.currentTarget as HTMLElement).contains(event.relatedTarget)) return
  if (matches(dropTarget.value, target)) dropTarget.value = undefined
}

function relocate<T>(list: T[], from: number, to: number) {
  if (working.value || from < 0 || to < 0 || to >= list.length || from === to) return false
  list.splice(to, 0, ...list.splice(from, 1))
  return true
}

function moveGame(gameId: string, offset: number, targetId?: string) {
  const items = draft.value?.items ?? []
  const from = items.findIndex(item => item.gameId === gameId)
  const to = targetId === undefined ? from + offset : items.findIndex(item => item.gameId === targetId)
  if (!relocate(items, from, to)) return false
  orderMessage.value = `${title(gameId)}已移至第 ${to + 1} 位。`
  return true
}

function moveRule(item: GameDraft, key: number, offset: number, targetKey?: number) {
  const from = item.rules.findIndex(rule => rule.key === key)
  const to = targetKey === undefined ? from + offset : item.rules.findIndex(rule => rule.key === targetKey)
  if (!relocate(item.rules, from, to)) return false
  const name = profilesFor(item.gameId).find(profile => profile.id === item.rules[to].profileId)?.name ?? '任务表'
  orderMessage.value = `${title(item.gameId)}的${name}已移至第 ${to + 1} 位。`
  return true
}

function drop(event: DragEvent, target: SortTarget) {
  const source = drag.value
  if (!source || !canDrop(target)) return
  event.preventDefault()
  if (source.ruleKey === undefined) moveGame(source.gameId, 0, target.gameId)
  else {
    const item = draft.value?.items.find(item => item.gameId === source.gameId)
    if (item) moveRule(item, source.ruleKey, 0, target.ruleKey)
  }
  endDrag()
}

async function keyMove(event: KeyboardEvent, target: SortTarget) {
  if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return
  event.preventDefault()
  const button = event.currentTarget as HTMLElement
  const offset = event.key === 'ArrowUp' ? -1 : 1
  const item = draft.value?.items.find(item => item.gameId === target.gameId)
  if (!item) return
  const moved = target.ruleKey === undefined ? moveGame(item.gameId, offset) : moveRule(item, target.ruleKey, offset)
  if (moved) {
    await nextTick()
    button.focus({ preventScroll: true })
  }
}

async function save() {
  const current = entry.value
  if (!canSave.value || !current) return
  // 跨页改名或修改客户端路径会更新旧组缓存，单独关闭定时时保留这些已保存的更改。
  const latest = props.groups.find(group => group.id === current.draft.id)
  const group = disablingOnly.value && latest
    ? { ...latest, enabled: false }
    : { ...asGroup(current.draft), name: current.draft.name.trim() }
  submitting.value = true
  try {
    const saved = await props.saveGroup(group)
    if (saved) {
      drafts.delete(group.id)
      startDraft(saved)
      select(saved.id)
    }
  } finally {
    submitting.value = false
  }
}

async function askDelete(group: Draft) {
  if (working.value || active(group.id)) return
  deleting.value = group
  await nextTick()
  deleteDialog.value?.showModal()
}

function closeDelete() {
  if (working.value) return
  deleteDialog.value?.close()
  deleting.value = undefined
}

async function confirmDelete() {
  const id = deleting.value?.id
  if (id === undefined || working.value || active(id)) return
  submitting.value = true
  try {
    if (id && !(await props.removeGroup(id))) return
    drafts.delete(id)
    const remaining = props.groups.filter(group => group.id !== id)
    const next = remaining.find(group => group.id === props.selected) ?? remaining[0]
    if (next || drafts.has('')) select(next?.id ?? '')
    else {
      editingNew.value = false
      emit('select', '')
    }
    deleteDialog.value?.close()
    deleting.value = undefined
  } finally {
    submitting.value = false
  }
}
</script>

<template>
  <section class="schedule-center" aria-labelledby="schedule-title">
    <header class="heading flex">
      <h1 id="schedule-title">调度中心</h1>
      <button type="button" class="btn secondary push" data-testid="new-schedule" :disabled="working" @click="create">
        <Plus :size="16"/>新建调度表
      </button>
    </header>
    <div v-if="groups.length || drafts.has('')" class="schedule-tabs" aria-label="调度表" role="group">
      <button v-for="group in groups" :key="group.id" type="button" data-testid="group-link"
        :aria-pressed="!editingNew && group.id === selected" :disabled="working" @click="select(group.id)">
        <span class="truncate">{{ drafts.get(group.id)?.draft.name || group.name }}</span>
        <span v-if="drafts.has(group.id) && changed(drafts.get(group.id)!)" class="draft-mark">未保存</span>
      </button>
      <button v-if="drafts.has('')" type="button" :aria-pressed="editingNew" :disabled="working" @click="select('')">
        <span class="truncate">{{ drafts.get('')?.draft.name || '未命名调度表' }}</span>
        <span class="draft-mark">草稿</span>
      </button>
    </div>
    <p v-if="error && !deleting" role="alert" class="alert">{{ error }}</p>
    <form v-if="draft" :key="draft.id" ref="editor" class="editor" @submit.prevent="save">
      <fieldset class="settings" :disabled="working">
        <label>名称
          <input ref="nameField" v-model="draft.name" data-testid="group-name" maxlength="24" placeholder="调度表名称" required>
        </label>
        <label>开始
          <input v-model="draft.time" type="time" data-testid="group-time" required>
        </label>
        <label>额外重试
          <input v-model.number="draft.retries" type="number" min="0" max="5" step="1" data-testid="retry-value" required>次
        </label>
        <label class="schedule-switch">定时
          <input v-model="draft.enabled" type="checkbox" role="switch" data-testid="schedule-enabled" aria-label="启用定时">
        </label>
      </fieldset>

      <div class="game-heading flex">
        <h2>游戏执行顺序</h2>
        <button ref="addGameButton" type="button" class="btn secondary push" data-testid="add-schedule-game"
          :disabled="working" :aria-expanded="pickerOpen" aria-controls="schedule-game-picker" @click="togglePicker(!pickerOpen)">
          <Plus :size="16"/>添加游戏
        </button>
      </div>
      <section v-if="pickerOpen" id="schedule-game-picker" ref="picker" class="picker" aria-labelledby="game-picker-title" @keydown.esc.stop="togglePicker(false)">
        <header class="flex">
          <h3 id="game-picker-title">选择已安装的游戏</h3>
          <button type="button" class="icon-btn push" aria-label="关闭游戏选择" @click="togglePicker(false)"><X :size="16"/></button>
        </header>
        <div class="game-choices">
          <button v-for="plugin in available" :key="plugin.gameId" type="button" class="btn secondary"
            :data-testid="`pick-${plugin.gameId}`" :disabled="working" @click="addGame(plugin.gameId)">
            <GameIcon :id="plugin.gameId" :title="plugin.name"/>{{ plugin.name }}
            <small v-if="!profilesFor(plugin.gameId).length">暂无任务表</small><Plus :size="14"/>
          </button>
          <p v-if="!available.length" class="muted">{{ plugins.length ? '已安装的游戏都已添加。' : '还没有安装游戏插件。' }}</p>
          <button type="button" class="text-action" data-testid="schedule-game-catalog" @click="emit('games')">去游戏中心<ChevronRight :size="15"/></button>
        </div>
      </section>
      <div v-if="!draft.items.length && !pickerOpen" class="blank-games">添加游戏后，选择要执行的任务表和星期。</div>
      <p id="schedule-sort-help" class="visually-hidden">拖动手柄排序，或聚焦手柄后按向上或向下键移动。</p>
      <p class="visually-hidden" role="status">{{ orderMessage }}</p>
      <TransitionGroup name="sort" tag="div" class="game-list">
        <section v-for="(item, index) in draft.items" :key="item.gameId" class="game-block" data-testid="game-row" :data-game-id="item.gameId"
          :class="{ dragging: matches(drag, { gameId: item.gameId }), 'drop-target': matches(dropTarget, { gameId: item.gameId }) }"
          @dragover="dragOver($event, { gameId: item.gameId })" @dragleave="dragLeave($event, { gameId: item.gameId })"
          @drop="drop($event, { gameId: item.gameId })">
          <header class="game-row flex">
            <button type="button" class="grip" data-testid="move-game" :aria-label="`调整${title(item.gameId)}的游戏顺序`"
              aria-describedby="schedule-sort-help" title="拖动排序，或按 ↑ / ↓" :disabled="working || draft.items.length < 2"
              :draggable="!working && draft.items.length > 1" @dragstart="beginDrag($event, { gameId: item.gameId })"
              @dragend="endDrag" @keydown="keyMove($event, { gameId: item.gameId })"><GripVertical :size="17"/></button>
            <span class="position">{{ index + 1 }}</span>
            <GameIcon :id="item.gameId" :title="title(item.gameId)"/>
            <h3 class="truncate">{{ title(item.gameId) }}</h3>
            <span v-if="!installed.has(item.gameId)" class="unavailable">插件未安装</span>
            <button v-if="!installed.has(item.gameId)" type="button" class="text-action push" data-testid="schedule-game-catalog"
              :disabled="working" @click="emit('games')">去游戏中心<ChevronRight :size="15"/></button>
            <button v-else-if="!profilesFor(item.gameId).length" type="button" class="text-action push" data-testid="schedule-create-table"
              :disabled="working" @click="emit('createTable', item.gameId)"><Plus :size="15"/>创建任务表</button>
            <button v-else type="button" class="text-action push" data-testid="add-schedule-rule" :disabled="working"
              @click="addRule(item)"><Plus :size="15"/>任务表</button>
            <button type="button" class="icon-btn remove" :aria-label="`移除${title(item.gameId)}`" :disabled="working"
              @click="draft.items.splice(index, 1)"><X :size="16"/></button>
          </header>
          <p v-if="installed.has(item.gameId) && !profilesFor(item.gameId).length" class="rule-message" data-testid="schedule-no-tables">此游戏暂无已保存的任务表。创建后可返回继续配置。</p>
          <p v-else-if="installed.has(item.gameId) && !item.rules.length" class="rule-message">请添加任务表。</p>
          <TransitionGroup name="sort" tag="div">
            <div v-for="(rule, order) in item.rules" :key="rule.key" class="rule-row" data-testid="schedule-rule" :data-rule-key="rule.key"
              :class="{ dragging: matches(drag, { gameId: item.gameId, ruleKey: rule.key }), 'drop-target': matches(dropTarget, { gameId: item.gameId, ruleKey: rule.key }) }"
              @dragover="dragOver($event, { gameId: item.gameId, ruleKey: rule.key })"
              @dragleave="dragLeave($event, { gameId: item.gameId, ruleKey: rule.key })"
              @drop="drop($event, { gameId: item.gameId, ruleKey: rule.key })">
              <div class="rule-choice flex">
                <button type="button" class="grip" data-testid="move-rule" :aria-label="`调整第 ${order + 1} 张任务表的顺序`"
                  aria-describedby="schedule-sort-help" title="拖动排序，或按 ↑ / ↓" :disabled="working || item.rules.length < 2"
                  :draggable="!working && item.rules.length > 1" @dragstart="beginDrag($event, { gameId: item.gameId, ruleKey: rule.key })"
                  @dragend="endDrag" @keydown="keyMove($event, { gameId: item.gameId, ruleKey: rule.key })"><GripVertical :size="17"/></button>
                <select v-model="rule.profileId" data-testid="group-profile" :disabled="working || !profilesFor(item.gameId).length" required
                  :aria-label="`${title(item.gameId)}任务表 ${order + 1}`">
                  <option value="" disabled>选择任务表</option>
                  <option v-if="rule.profileId && !availableProfile(item, rule)" :value="rule.profileId" disabled>任务表不可用</option>
                  <option v-for="profile in profilesFor(item.gameId)" :key="profile.id" :value="profile.id">{{ profile.name }}</option>
                </select>
              </div>
              <div class="days" role="group" aria-label="执行星期">
                <button v-for="(day, i) in weekdays" :key="day" type="button" class="day" :data-testid="`schedule-day-${i + 1}`"
                  :aria-pressed="Boolean(rule.days & (1 << i))" :disabled="working" @click="rule.days ^= 1 << i">
                  <Check v-if="rule.days & (1 << i)" :size="12"/>{{ day }}
                </button>
              </div>
              <div class="quick-days flex">
                <button type="button" class="text-action" data-testid="schedule-every-day" :disabled="working" @click="rule.days = everyDay">每天</button>
                <button type="button" class="text-action" data-testid="schedule-weekdays" :disabled="working" @click="rule.days = workdays">工作日</button>
              </div>
              <button type="button" class="icon-btn remove remove-rule" :aria-label="`移除第 ${order + 1} 张任务表`" :disabled="working"
                @click="item.rules.splice(order, 1)"><X :size="16"/></button>
              <p v-if="ruleError(item, rule)" class="rule-message failed">{{ ruleError(item, rule) }}</p>
            </div>
          </TransitionGroup>
        </section>
      </TransitionGroup>
      <p v-if="missingPlugins.length" class="alert">{{ missingPlugins.map(item => title(item.gameId)).join('、') }}的插件未安装。可关闭现有定时，或调整游戏后再保存。</p>
      <footer class="savebar flex">
        <button type="button" class="text-action delete" data-testid="delete-schedule" :disabled="working || active(draft.id)"
          :title="active(draft.id) ? '调度表正在排队或运行' : ''" @click="askDelete(draft)">
          <Trash2 :size="15"/>{{ draft.id ? '删除调度表' : '放弃草稿' }}
        </button>
        <span v-if="active(draft.id)" class="muted run-note">本轮按原安排执行，结束后可删除。</span>
        <span class="push muted" role="status">{{ unsaved ? '有未保存的更改' : '已保存' }}</span>
        <button class="btn primary" data-testid="save-group" :disabled="!canSave">保存调度表</button>
      </footer>
    </form>
    <div v-else class="empty-schedule">
      <CalendarClock :size="36"/>
      <h2>还没有调度表</h2>
      <p class="muted">新建调度表后，添加游戏并安排执行顺序与星期。</p>
    </div>

    <dialog ref="deleteDialog" class="delete-dialog" aria-labelledby="delete-title" @cancel.prevent="closeDelete">
      <template v-if="deleting">
        <h2 id="delete-title">{{ deleting.id ? `删除「${groups.find(group => group.id === deleting?.id)?.name ?? deleting.name}」？` : '放弃这张调度表的草稿？' }}</h2>
        <p v-if="deleting.id">调度安排将被删除，已保存的运行报告会保留。</p>
        <p v-if="active(deleting.id)" class="failed">调度表正在排队或运行，暂时无法删除。</p>
        <p v-if="error" class="failed" role="alert">{{ error }}</p>
        <footer class="flex">
          <button type="button" class="btn secondary push" autofocus :disabled="working" @click="closeDelete">返回</button>
          <button type="button" class="btn danger" data-testid="confirm-delete-schedule" :disabled="working || active(deleting.id)" @click="confirmDelete">
            {{ deleting.id ? '确认删除' : '放弃草稿' }}
          </button>
        </footer>
      </template>
    </dialog>
  </section>
</template>

<style scoped>
.schedule-center { --schedule-accent: #494dc4; --schedule-border: #dbe1f0; padding: 22px 0 18px; }
.heading { gap: 12px; margin-bottom: 12px; }
.heading h1 { color: inherit; font-size: 23px; }
.secondary { border-color: var(--schedule-border); }
.schedule-tabs { display: flex; flex-wrap: wrap; gap: 8px; margin-bottom: 12px; }
.schedule-tabs button { min-width: 0; max-width: 100%; min-height: 34px; padding: 5px 12px; gap: 6px; border: 1px solid var(--schedule-border); border-radius: 8px; color: #485675; font-size: 13px; }
.schedule-tabs button[aria-pressed=true] { background: #ebeaff; border-color: #cbcbff; color: var(--schedule-accent); font-weight: 600; }
.draft-mark { font-size: 11px; flex: none; }
.editor { display: grid; gap: 12px; }
.settings { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 12px; padding: 10px 13px; margin: 0; min-width: 0; border: 0; border-radius: 12px; background: #f4f5fb; }
.settings label { display: flex; align-items: center; gap: 7px; color: #334362; font-size: 13px; }
.settings input:not([type=checkbox]), .rule-choice select { height: 34px; min-width: 0; background: white; border: 1px solid var(--schedule-border); border-radius: 8px; padding: 0 8px; color: #263757; }
.settings input[type=time] { width: 112px; }
.settings input[type=number] { width: 59px; }
.settings input[data-testid=group-name] { width: clamp(140px, 16vw, 220px); }
.settings .schedule-switch { margin-left: auto; cursor: pointer; }
.schedule-switch input { appearance: none; cursor: pointer; margin: 0; width: 32px; height: 18px; padding: 3px; border-radius: 10px; background: #adb8cc; transition: background .16s; }
.schedule-switch input::before { content: ''; display: block; width: 12px; height: 12px; border-radius: 50%; background: #fff; transition: transform .16s; }
.schedule-switch input:checked { background: var(--schedule-accent); }
.schedule-switch input:checked::before { transform: translateX(14px); }
.game-heading h2 { font-size: 15px; }
.blank-games, .empty-schedule { text-align: center; padding: 36px 12px; color: var(--muted); border: 1px dashed var(--schedule-border); border-radius: 12px; }
.empty-schedule h2 { color: var(--white); margin-top: 8px; }
.empty-schedule p, .picker p { margin: 0; }
.empty-schedule h2 + p { margin-top: 8px; }
.picker, .game-block { min-width: 0; border: 1px solid var(--schedule-border); border-radius: 12px; padding: 0 10px; background: #fff; }
.picker { padding: 10px 12px; }
.picker h3, .game-row h3 { margin: 0; font-size: 14px; }
.game-choices { display: flex; flex-wrap: wrap; align-items: center; gap: 9px; padding-top: 7px; }
.game-choices .game-icon { width: 22px; border-radius: 5px; --game-monogram-size: 10px; }
.game-list { display: grid; gap: 12px; }
.game-list:empty { display: none; }
.game-row { gap: 7px; min-height: 51px; }
.game-row .game-icon { width: 32px; border-radius: 8px; }
.grip { min-width: 23px; min-height: 32px; color: #7584a2; justify-content: center; }
.grip[draggable=true] { cursor: grab; }
.grip[draggable=true]:active { cursor: grabbing; }
.grip:hover:not(:disabled) { color: var(--schedule-accent); }
.position { min-width: 13px; color: var(--muted); font-size: 12px; font-variant-numeric: tabular-nums; }
.text-action { gap: 5px; color: var(--schedule-accent); font-size: 13px; white-space: nowrap; min-height: 30px; }
.text-action:hover:not(:disabled) { text-decoration: underline; }
.remove { flex: none; }
.remove:hover:not(:disabled) { color: #a92940; background: #fff0f2; }
.unavailable { color: #a92940; font-size: 12px; }
.rule-row { display: grid; grid-template-columns: minmax(142px, .95fr) minmax(0, 4.2fr) auto 28px; align-items: center; gap: 5px 9px; padding: 9px 0; border-top: 1px solid #e8ecf4; }
.rule-choice { gap: 4px; min-width: 0; }
.rule-choice select { width: 100%; }
.days { display: grid; grid-template-columns: repeat(7, minmax(0, 1fr)); gap: 4px; }
.day { min-width: 0; min-height: 32px; justify-content: center; gap: 3px; font-size: 12px; white-space: nowrap; color: #536279; border-radius: 7px; border: 1px solid transparent; background: #f2f4fa; }
.day:hover:not(:disabled) { border-color: #c0c4f9; }
.day[aria-pressed=true] { background: #e9eaff; border-color: #cacdff; color: #3539a0; font-weight: 600; }
.quick-days { gap: 8px; }
.rule-message { grid-column: 1 / -1; margin: 0 0 0 27px; font-size: 12px; }
.game-row + .rule-message { margin-bottom: 9px; color: var(--muted); }
.sort-move { transition: transform .18s ease; }
.dragging { opacity: .56; }
.drop-target { box-shadow: inset 0 0 0 2px #9498ed; }
.savebar { gap: 10px; flex-wrap: wrap; }
.savebar .primary { background: var(--schedule-accent); }
.savebar .primary:hover:not(:disabled) { background: #5b5fd2; }
.delete { color: #ad2b40; }
.alert { padding: 9px 12px; margin: 0; border-radius: 8px; background: #fff1f0; color: #a92940; font-size: 13px; }
.delete-dialog { width: min(420px, calc(100vw - 32px)); }
.delete-dialog p { line-height: 1.5; }
.delete-dialog footer { gap: 8px; margin-top: 20px; }
.visually-hidden { position: absolute; width: 1px; height: 1px; padding: 0; margin: -1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
@media (max-width: 790px) {
  .rule-row { grid-template-columns: minmax(135px, 1fr) auto 28px; }
  .days { grid-column: 1 / -1; grid-row: 2; margin-left: 27px; }
  .quick-days { grid-column: 2; grid-row: 1; }
  .remove-rule { grid-column: 3; grid-row: 1; }
}
@media (max-width: 480px) {
  .settings .schedule-switch { margin-left: 0; }
  .days { margin-left: 0; }
  .day { gap: 1px; }
  .day svg { width: 9px; }
  .rule-message { margin-left: 0; }
  .run-note { flex-basis: 100%; }
}
</style>
