<script setup lang="ts">
import { computed, nextTick, onUnmounted, ref, shallowRef, watch } from 'vue'
import {
  CircleAlert, Clock3, History, Layers3, Pencil, Play, Plus,
  RotateCcw, Square, X, LoaderCircle, CalendarClock, ChevronRight, Puzzle,
} from '@lucide/vue'
import { game, isActive, profileItem, resolveGroup, weekdays, period, runLabel, type Group, type Item, type Profile } from './model'
import { useScheduler } from './useScheduler'
import GroupDialog from './GroupDialog.vue'
import HistoryView from './HistoryView.vue'
import PluginView from './PluginView.vue'
import QueueList from './QueueList.vue'
import RunPlan from './RunPlan.vue'
import brand from './assets/brand.svg'

const { data, busy, ready, error, clockError, plugins, pluginsLoading, pluginsError, refreshPlugins,
  save, saveProfile, deleteProfile, remove, run, cancel } = useScheduler()
const selected = ref('')
const page = ref<'groups' | 'history' | 'plugins'>('groups')
const historyTarget = ref<string>()
const editor = shallowRef<Group>()
const groups = computed(() => data.value.groups)
watch(ready, (loaded) => {
  if (loaded && page.value === 'groups' && !groups.value.length && !data.value.profiles.length) page.value = 'plugins'
}, { once: true })
const current = computed(() => groups.value.find(g => g.id === selected.value) ?? groups.value[0])
const latest = computed(() => data.value.runs.find(r => r.group.id === current.value?.id))
const active = computed(() => isActive(latest.value))
const scheduleActive = (id: string) => data.value.runs.some(r => r.group.id === id && isActive(r))
const today = ref(new Date().getDay() || 7)
const dayTimer = setInterval(() => { today.value = new Date().getDay() || 7 }, 15000)
onUnmounted(() => clearInterval(dayTimer))
const display = computed(() => {
  if (active.value && latest.value) return latest.value.group
  const group = current.value
  return group && (resolveGroup(group, data.value.profiles, today.value) ?? group)
})
const confirmation = ref<HTMLDialogElement>()
interface Confirmation {
  kind: 'run' | 'schedule'
  group: Group
  fromEditor?: boolean
  selections: Group[]
  day: number
}
const pending = shallowRef<Confirmation>()
const confirmedPlans = computed(() => {
  const entries = new Map<string, { key: string; items: Item[]; days: string[] }>()
  const action = pending.value
  if (!action) return []
  action.selections.forEach((group, i) => {
    const key = JSON.stringify(group.items.map(item => [item.gameId, item.profileId]))
    const entry = entries.get(key) ?? { key, items: group.items, days: [] }
    entry.days.push(weekdays[action.kind === 'run' ? action.day - 1 : i])
    entries.set(key, entry)
  })
  return [...entries.values()]
})
const canConfirm = computed(() => !busy.value && !pluginsLoading.value && !pluginsError.value &&
  confirmedPlans.value.length > 0 && pending.value?.selections.every(group => group.items.length > 0 && group.items.every(item =>
    plugins.value.some(p => p.gameId === item.gameId && p.taskId === item.taskId))))

function dayProfile(item: Item, day: number) {
  const id = item.overrides?.[day] || item.profileId
  return data.value.profiles.find(p => p.id === id && p.gameId === item.gameId)?.name ?? '请重新选择'
}
function selectGroup(id: string) {
  selected.value = id
  page.value = 'groups'
}
function showHistory(id?: string) {
  historyTarget.value = id
  page.value = 'history'
}
function edit(group: Group) {
  error.value = ''
  editor.value = group
}
function createGroup(profile: Profile) {
  edit({ id: '', name: game(profile.gameId).title + '任务', time: '06:00', retries: 0, enabled: false,
    items: [profileItem(profile)], mode: 'live' })
}
async function persistGroup(group: Group, fromEditor: boolean, week?: Group[]) {
  const response = await save(group, week)
  if (response && fromEditor) {
    selectGroup(response.result.id)
    editor.value = undefined
  }
}
function requestSave(group: Group, fromEditor = false) {
  if (group.enabled) {
    void showConfirmation({ kind: 'schedule', group, fromEditor })
  } else {
    void persistGroup(group, fromEditor)
  }
}
function saveOrder(ordered: Group) {
  // 列表预览当日选中的表。重新排序时应保留原来的默认表和每周例外。
  const original = current.value
  if (!original || original.id !== ordered.id) return
  requestSave({ ...original, items: ordered.items.map(item =>
    original.items.find(i => i.gameId === item.gameId)!) })
}
function requestRun(group: Group) {
  void showConfirmation({ kind: 'run', group })
}
async function showConfirmation(action: Omit<Confirmation, 'selections' | 'day'>) {
  error.value = ''
  const day = new Date().getDay() || 7
  today.value = day
  const days = action.kind === 'run' ? [day] : [1, 2, 3, 4, 5, 6, 7]
  const selections = days.map(n => resolveGroup(action.group, data.value.profiles, n))
  if (!selections.every((g): g is Group => Boolean(g))) {
    error.value = '任务表不可用。请先到游戏插件页创建任务表，再编辑分组。'
    return
  }
  pending.value = { ...action, selections, day }
  await nextTick()
  confirmation.value?.showModal()
}
function closeConfirmation() {
  confirmation.value?.close()
  pending.value = undefined
}
function confirmExecution() {
  const action = pending.value
  if (!action || !canConfirm.value) return
  closeConfirmation()
  if (action.kind === 'run') void run(action.group.id, action.group, action.selections[0])
  else void persistGroup(action.group, Boolean(action.fromEditor), action.selections)
}
async function removeGroup(id: string) {
  if (await remove(id)) {
    selected.value = ''
    editor.value = undefined
  }
}
</script>

<template>
  <div class="layout">
    <aside>
      <div class="brand flex"><img :src="brand" alt="">OneManager</div>
      <nav>
        <button data-testid="groups-nav" :class="{ selected: page === 'groups' }" @click="page = 'groups'">
          <Layers3/>任务分组
        </button>
        <button data-testid="plugins-nav" :class="{ selected: page === 'plugins' }" @click="page = 'plugins'">
          <Puzzle/>游戏插件
        </button>
        <button data-testid="history-nav" :class="{ selected: page === 'history' }" @click="showHistory()">
          <History/>运行记录
          <span v-if="data.runs.some(isActive)" class="pulse push"></span>
        </button>
      </nav>
      <div class="my-groups flex">我的分组 <span>{{ groups.length }}</span></div>
      <div class="links">
        <button v-for="group in groups" :key="group.id" data-testid="group-link" class="link"
          :class="{ chosen: current?.id === group.id && page === 'groups' }" @click="selectGroup(group.id)">
          <component :is="period(group.time).icon" :size="18"/>
          <span class="truncate" :title="group.name">{{ group.name }}</span>
          <LoaderCircle v-if="scheduleActive(group.id)" :size="14" class="spin push"/>
          <small v-else class="push">{{ group.enabled ? group.time : '已关' }}</small>
        </button>
      </div>
      <small class="version">OneManager <span>v0.3.5</span></small>
    </aside>
    <main>
      <div class="inner">
        <div v-if="(error && !editor && page !== 'plugins') || clockError" class="warning flex" role="alert">
          <CircleAlert/>{{ clockError || error }}
          <button v-if="!clockError" class="push" aria-label="关闭提示" @click="error=''"><X/></button>
        </div>
        <div v-show="page === 'plugins'">
          <PluginView :plugins="plugins" :profiles="data.profiles" :groups="groups" :loading="pluginsLoading"
            :error="pluginsError || (editor ? '' : error)" :disabled="!ready || busy" :save-profile="saveProfile"
            :delete-profile="deleteProfile" @create="createGroup" @refresh="refreshPlugins"/>
        </div>
        <HistoryView v-if="page === 'history'" :target="historyTarget" :runs="data.runs" :plugins="plugins"
          :busy="busy" @cancel="cancel"/>
        <template v-if="page === 'groups'">
          <header class="top">
            <h1>任务分组</h1>
            <button v-if="data.profiles.length" class="btn primary" data-testid="new-live-group" :disabled="!ready || busy"
              @click="createGroup(data.profiles[0])"><Plus/>新建任务组</button>
          </header>
          <div v-if="!ready" class="empty">{{ error ? '无法读取任务组，请检查本地数据后重启。' : '正在读取任务组…' }}</div>
          <div v-else-if="!current" class="empty">
            <Layers3 :size="38"/><h2>还没有任务组</h2>
            <template v-if="!data.profiles.length">
              <p>先为游戏创建一张任务表，再把它加入任务组。</p>
              <button class="btn primary" data-testid="create-table-cta" @click="page = 'plugins'"><Plus/>创建插件任务表</button>
            </template>
            <p v-else>新建任务组，将保存的任务表安排到每周执行计划。</p>
          </div>
          <div v-else :key="current.id" class="group-page">
            <section class="hero" :class="period(current.time).name">
              <div class="heading flex">
                <h2 data-testid="group-title" class="truncate" :title="current.name">{{ current.name }}</h2>
                <button class="icon-btn" aria-label="编辑分组" title="编辑时间、重试次数和游戏" @click="edit(current)"><Pencil/></button>
              </div>
              <div class="facts flex">
                <span data-testid="group-clock" class="flex"><Clock3/>每天 {{ current.time }}</span>
                <span data-testid="group-retries" class="flex"><RotateCcw/>失败重试 {{ current.retries }} 次</span>
              </div>
              <div class="actions flex">
                <button v-if="active && latest" class="btn stop" data-testid="cancel-run"
                  :disabled="busy" @click="cancel(latest.id)"><Square :size="13" fill="currentColor"/>取消运行</button>
                <button v-else class="btn primary" data-testid="run-group" :disabled="busy"
                  @click="requestRun(current)"><Play :size="15" fill="currentColor"/>开始运行</button>
                <button v-if="latest" class="run-result" data-testid="run-status" aria-live="polite" @click="showHistory(latest.id)">
                  {{ active ? '' : '上次 · ' }}{{ runLabel(latest) }}<ChevronRight :size="14"/>
                </button>
              </div>
              <button role="switch" class="switch" data-testid="group-enabled" :aria-checked="current.enabled"
                :disabled="busy" aria-label="每日定时" @click="requestSave({ ...current, enabled: !current.enabled })">
                {{ current.enabled ? '定时已启用' : '定时已关闭' }}<i></i>
              </button>
            </section>
            <div v-if="!active" class="week-preview">
                <div class="flex"><CalendarClock/><h2>每周安排</h2><small class="push">点击日期调整任务表</small></div>
              <div class="week">
                <button v-for="(day, i) in weekdays" :key="day" :data-testid="'day-' + (i+1)"
                  :class="{today: i + 1 === today, special: current.items.some(t => t.overrides?.[i + 1])}"
                  @click="edit(current)">
                  <b>{{ day }}{{ i + 1 === today ? ' · 今天' : '' }}</b>
                  <span class="truncate" v-for="item in current.items" :key="item.gameId"
                    :title="game(item.gameId).title + ' · ' + dayProfile(item, i + 1)">{{ dayProfile(item, i + 1) }}</span>
                </button>
              </div>
            </div>
            <QueueList v-if="display" :group="display" :plugins="plugins" :disabled="busy || active" :run="latest" :weekday="today" @save="saveOrder"/>
          </div>
        </template>
      </div>
    </main>
  </div>
  <GroupDialog v-if="editor" :group="editor" :profiles="data.profiles" :plugins="plugins" :busy="busy" :active="scheduleActive(editor.id)"
    :error="error" @close="editor = undefined; error = ''" @save="requestSave($event, true)" @remove="removeGroup"/>
  <dialog ref="confirmation" aria-labelledby="confirmation-title" class="confirmation" @cancel.prevent="closeConfirmation">
    <template v-if="pending">
      <header class="flex"><CircleAlert/><h2 id="confirmation-title">
        {{ pending.kind === 'run' ? '确认真实运行' : '确认启用真实定时' }}
      </h2></header>
      <p v-if="pending.kind === 'run'">开始后将运行「{{ pending.group.name }}」中的游戏任务。</p>
      <p v-else>应用运行时，「{{ pending.group.name }}」将在本地时间每天 {{ pending.group.time }} 自动运行，无需再次确认。</p>
      <p class="window-scope" data-testid="execution-risk">请核对以下任务的顺序和参数。操作类任务可向游戏窗口发送输入，可能领取奖励、进入战斗或消耗游戏资源。</p>
      <div class="confirmed-plans">
        <section v-for="plan in confirmedPlans" :key="plan.key" class="plan">
          <h3>{{ plan.days.length === 7 ? '每天' : plan.days.join('、') }}</h3>
          <RunPlan :items="plan.items" :plugins="plugins"/>
        </section>
      </div>
      <p v-if="!canConfirm && !busy" class="failed">正在读取插件或插件不可用，请检查游戏插件页面。</p>
      <footer class="flex confirm-actions">
        <button type="button" class="btn secondary push" autofocus @click="closeConfirmation">返回</button>
        <button type="button" class="btn primary" :data-testid="pending.kind === 'run' ? 'confirm-live' : 'confirm-schedule'"
          :disabled="!canConfirm" @click="confirmExecution">{{ pending.kind === 'run' ? '确认并运行' : '保存并启用定时' }}</button>
      </footer>
    </template>
  </dialog>
</template>

<style scoped>
.layout { display: grid; grid-template-columns: clamp(184px, 17vw, 238px) minmax(0,1fr); height: 100vh; }
aside { background: white; border-right: 1px solid var(--line); display: flex; flex-direction: column; padding: 0 13px 18px; min-width: 0; }
.brand { height: 78px; padding-left: 8px; gap: 10px; font-weight: 700; font-size: 19px; letter-spacing: -.55px; }
.brand img { width: 31px; }
nav { border-bottom: 1px solid var(--line); padding-bottom: 16px; }
nav button, .link { width: 100%; gap: 12px; padding: 0 14px; height: 43px; border-radius: 8px; margin: 3px 0; font-weight: 500; color: #37465e; }
nav button:hover, .link:hover { background: #f3f7fc; }
nav button.selected { color: #0c65cb; background: #e6f4ff; font-weight: 600; }
nav svg { width: 19px; height: 19px; }
.pulse { height: 7px; width: 7px; background: var(--accent); border-radius: 50%; }
.my-groups { padding: 22px 12px 8px; gap: 8px; color: var(--muted); font-size: 12px; }
.my-groups span { font-size: 11px; background: #f1f4f9; padding: 1px 6px; border-radius: 5px; }
.links { flex: 1; min-height: 0; overflow-y: auto; }
.link { font-size: 13px; gap: 7px; padding: 0 10px; }
.link.chosen { background: #f1f7ff; color: #125fbe; }
.link.chosen svg { color: var(--accent); }
.link small { font-variant-numeric: tabular-nums; flex-shrink: 0; }
.window-scope { border-left: 3px solid var(--accent); background: #f3f8ff; padding: 8px 12px; }
.version { margin: 16px 8px 0; font-size: 11px; }
.version span { float: right; }
main { min-width: 0; overflow-y: auto; }
.inner { max-width: 1340px; margin-inline: auto; padding: 0 clamp(18px, 2.65vw, 42px) 28px; }
.group-page { animation: enter .18s ease-out; }
.hero, .week-preview { position: relative; padding: 21px 24px; border-radius: 13px; background: white; border: 1px solid var(--line); box-shadow: var(--shadow); }
.heading { gap: 8px; padding-right: 115px; }
.heading h2 { font-size: 21px; }
.heading button { flex-shrink: 0; }
.facts { margin-top: 13px; color: #4f5f77; font-size: 14px; font-variant-numeric: tabular-nums; }
.facts span { gap: 7px; }
.facts svg { color: var(--accent); }
.facts span + span { border-left: 1px solid var(--line); padding-left: 16px; margin-left: 16px; }
.actions { gap: 16px; margin-top: 22px; }
.actions .btn { padding: 0 20px; }
.run-result { gap: 4px; font-size: 13px; color: #166ace; }
.switch { position: absolute; top: 19px; right: 20px; padding: 7px; gap: 10px; font-size: 13px; color: #47566b; }
.switch i { background: #b6c1d1; border-radius: 12px; width: 34px; padding: 3px; transition: background .2s; }
.switch i::after { content: ''; display: block; width: 14px; height: 14px; border-radius: 50%; background: white; transition: transform .18s; }
.switch[aria-checked=true] i { background: var(--accent); }
.switch[aria-checked=true] i::after { transform: translateX(14px); }
.week-preview { margin-top: 18px; }
.week-preview .flex { gap: 9px; margin-bottom: 15px; }
.week-preview svg { color: var(--accent); }
.week { display: grid; grid-template-columns: repeat(7, minmax(0, 1fr)); gap: 8px; }
.week button { display: grid; grid-template-columns: minmax(0,1fr); gap: 7px; padding: 12px 7px; background: #f6f8fb; border: 1px solid transparent; border-radius: 8px; text-align: left; font-size: 13px; }
.week b { font-size: 12px; font-weight: 500; color: var(--muted); }
.week button.special { background: #eff9f6; color: #087255; }
.week button:hover, .week button.today { border-color: #91caff; background: #eaf4ff; color: #0958d9; }
.week button.today b { color: #0969da; font-weight: 600; }
.warning { margin-top: 16px; background: #fff1ed; padding: 10px 14px; border-radius: 9px; gap: 10px; color: #ba3145; }
.confirmation { width: min(680px, 94vw); max-height: calc(100vh - 36px); flex-direction: column; }
.confirmation[open] { display: flex; }
.confirmation header, .confirm-actions { gap: 10px; flex-shrink: 0; }
.confirmation p { line-height: 1.6; color: #435673; }
.confirmed-plans { min-height: 0; overflow-y: auto; }
.plan + .plan { margin-top: 16px; }
.plan h3 { margin: 0 0 8px; color: var(--accent); font-size: 13px; }
.confirm-actions { padding-top: 14px; }
@media(max-width: 1000px) {
  aside { padding-inline: 10px; }
  .brand { font-size: 18px; }
  .hero, .week-preview { padding: 18px; }
  .week { gap: 4px; }
  .week button { padding-inline: 4px; }
}
</style>
