<script setup lang="ts">
import { computed, nextTick, onUnmounted, ref, shallowRef, watch } from 'vue'
import { CircleAlert, Clock3, LayoutGrid, SquareTerminal, X, LoaderCircle } from '@lucide/vue'
import { attemptIndex, game, isActive, profileItem, resolveGroup, stepRows, weekdays, type Group, type Item, type Profile } from './model'
import { useScheduler } from './useScheduler'
import ScheduleCenter from './ScheduleCenter.vue'
import Dashboard from './Dashboard.vue'
import PluginView from './PluginView.vue'
import RunPlan from './RunPlan.vue'
import brand from './assets/maid.png'

const { data, busy, ready, error, clockError, plugins, pluginsLoading, pluginsError, refreshPlugins,
  settings, installGame, disableGame, savePath, orderProfiles, save, saveProfile, deleteProfile,
  remove, run, runProfile, cancel } = useScheduler()
const pages = [
  { id: 'dashboard', name: '控制台', icon: SquareTerminal },
  { id: 'plugins', name: '游戏中心', icon: LayoutGrid },
  { id: 'groups', name: '调度中心', icon: Clock3 },
] as const
const page = ref<typeof pages[number]['id']>('dashboard')
const selected = ref('')
const installed = computed(() => plugins.value.filter(p => settings.value.some(s => s.gameId === p.gameId)))
const groups = computed(() => data.value.groups)
const active = computed(() => data.value.runs.find(r => r.status === 'running') ?? data.value.runs.find(isActive))
const activeTitle = computed(() => {
  const r = active.value
  if (!r) return ''
  const attempt = r.attempts.at(-1)
  if (!attempt) return r.group.name + ' · 排队中'
  const item = r.group.items[attemptIndex(r, attempt)]
  if (!item) return r.group.name
  const rows = stepRows(plugins.value, item, attempt)
  const index = rows.findIndex(row => row.result?.status === 'running')
  const next = rows[index + 1]?.name ?? r.group.items[attemptIndex(r, attempt) + 1]?.profileName
  return [r.group.name, game(item.gameId).title, item.profileName, rows[index]?.name || '执行中',
    next && '下一步 ' + next].filter(Boolean).join(' · ')
})
const pluginView = ref<InstanceType<typeof PluginView>>()
function locate(gameId: string, profileId?: string) {
  navigate('plugins')
  pluginView.value?.locate(gameId, profileId)
}
watch(groups, rows => {
  if (!rows.some(g => g.id === selected.value)) selected.value = rows[0]?.id ?? ''
})
const current = computed(() => groups.value.find(g => g.id === selected.value) ?? groups.value[0])
const today = ref(new Date().getDay() || 7)
const dayTimer = setInterval(() => { today.value = new Date().getDay() || 7 }, 15000)
onUnmounted(() => clearInterval(dayTimer))
const main = ref<HTMLElement>()
function navigate(id: typeof page.value) {
  error.value = ''
  page.value = id
  main.value?.scrollTo(0, 0)
}
const confirmation = ref<HTMLDialogElement>()
interface Confirmation {
  kind: 'run' | 'schedule' | 'profile'
  group: Group
  selections: Group[]
  day: number
  done?: (group?: Group) => void
}
const pending = shallowRef<Confirmation>()
const confirmedPlans = computed(() => {
  const entries = new Map<string, { key: string; items: Item[]; days: string[] }>()
  const action = pending.value
  if (!action) return []
  action.selections.forEach((group, i) => {
    const key = JSON.stringify(group.items.map(item => [item.gameId, item.profileId]))
    const entry = entries.get(key) ?? { key, items: group.items, days: [] }
    entry.days.push(weekdays[action.kind === 'schedule' ? i : action.day - 1])
    entries.set(key, entry)
  })
  return [...entries.values()]
})

const canConfirm = computed(() => !busy.value && !pluginsLoading.value && !pluginsError.value &&
  pending.value?.selections.some(g => g.items.length > 0) &&
  pending.value?.selections.every(g => g.items.every(item =>
    installed.value.some(p => p.gameId === item.gameId && p.taskId === item.taskId))))

async function saveGroup(group: Group): Promise<Group | undefined> {
  if (!group.enabled) return (await save(group))?.result
  return new Promise(resolve => { void showConfirmation('schedule', group, resolve) })
}

function confirmProfile(profile: Profile) {
  void showConfirmation('profile', {
    id: '', name: profile.name, enabled: false, time: '', retries: 0, mode: 'live', items: [profileItem(profile)],
  })
}

async function showConfirmation(kind: Confirmation['kind'], group: Group, done?: Confirmation['done']) {
  if (pending.value || busy.value) return done?.()
  error.value = ''
  const day = new Date().getDay() || 7
  today.value = day
  const selections = (kind === 'schedule' ? [1,2,3,4,5,6,7] : [day]).map(n => resolveGroup(group, data.value.profiles, n, settings.value))
  if (!selections.every((g): g is Group => Boolean(g)) || !selections.some(g => g.items.length)) {
    error.value = '没有可执行的任务表，请检查调度中心的游戏、任务表及星期。'
    return done?.()
  }
  pending.value = { kind, group, selections, day, done }
  await nextTick()
  confirmation.value?.showModal()
}
function closeConfirmation() {
  confirmation.value?.close()
  pending.value?.done?.()
  pending.value = undefined
}
async function confirmExecution() {
  const action = pending.value
  if (!action || !canConfirm.value) return
  confirmation.value?.close()
  pending.value = undefined
  if (action.kind === 'profile') {
    if (await runProfile(action.selections[0].items[0])) navigate('dashboard')
  } else if (action.kind === 'run') await run(action.group.id, action.group, action.selections[0])
  else action.done?.((await save(action.group, action.selections))?.result)
}
</script>

<template>
  <div class="layout">
    <div class="nav-shell">
      <div class="bar flex">
        <button class="brand" aria-label="OneManager 控制台" @click="navigate('dashboard')"><img :src="brand" alt="">OneManager</button>
        <nav class="flex">
          <button v-for="tab in pages" :key="tab.id" :data-testid="tab.id + '-nav'"
            :aria-current="page === tab.id ? 'page' : undefined" @click="navigate(tab.id)">
            <component :is="tab.icon"/>{{ tab.name }}
          </button>
        </nav>
        <button v-if="active" class="live push truncate" :title="activeTitle" @click="navigate('dashboard')">
          <LoaderCircle class="spin"/><span class="truncate">{{ activeTitle }}</span>
        </button>
        <small v-else class="push">v0.3.10</small>
      </div>
    </div>
    <main ref="main">
      <div class="inner">
        <div v-if="clockError || (error && page === 'dashboard')" class="warning flex" role="alert">
          <CircleAlert/>{{ clockError || error }}
          <button v-if="!clockError" class="push" aria-label="关闭提示" @click="error=''"><X/></button>
        </div>
        <Dashboard v-show="page === 'dashboard'" :plugins="plugins" :groups="groups" :profiles="data.profiles"
          :today="today" :current="current" :runs="data.runs" :ready="ready" :busy="busy" :active="active"
          :has-games="!!installed.length" @select="selected=$event" @games="navigate('plugins')" @schedule="navigate('groups')"
          @cancel="cancel" @locate="locate" @run="showConfirmation('run', $event)"/>
        <div v-show="page === 'plugins'">
          <PluginView ref="pluginView" :plugins="plugins" :profiles="data.profiles" :groups="groups" :loading="pluginsLoading"
            :error="pluginsError || error" :disabled="!ready || busy" :save-profile="saveProfile" :active-run="!!active"
            :settings="settings" :install-game="installGame" :disable-game="disableGame" :save-path="savePath"
            :order-profiles="orderProfiles" :delete-profile="deleteProfile" @refresh="refreshPlugins" @run-profile="confirmProfile"/>
        </div>
        <div v-show="page === 'groups'">
          <ScheduleCenter v-if="ready" :groups="groups" :profiles="data.profiles" :runs="data.runs" :plugins="installed"
            :busy="busy" :error="error || pluginsError" :selected="selected" :save-group="saveGroup"
            :remove-group="async id => Boolean(await remove(id))" @select="selected=$event" @games="navigate('plugins')"/>
        </div>
      </div>
    </main>
  </div>
  <dialog ref="confirmation" aria-labelledby="confirmation-title" class="confirmation" @cancel.prevent="closeConfirmation">
    <template v-if="pending">
      <header class="flex"><CircleAlert/><h2 id="confirmation-title">
        {{ pending.kind === 'profile' ? '确认单表运行' : pending.kind === 'run' ? '确认真实运行' : '确认启用真实定时' }}
      </h2></header>
      <p v-if="pending.kind === 'profile'">本次只运行「{{ pending.group.name }}」一次，不改变定时安排。{{ active ? '已在运行的任务结束后按队列执行。' : '' }}</p>
      <p v-else-if="pending.kind === 'run'">开始后将运行「{{ pending.group.name }}」中的游戏任务。</p>
      <p v-else>应用运行时，「{{ pending.group.name }}」将在本地时间按所选星期在 {{ pending.group.time }} 自动运行，无需再次确认。</p>
      <p class="window-scope" data-testid="execution-risk">请核对以下任务的顺序和参数。操作类任务可向游戏窗口发送输入，可能领取奖励、进入战斗或消耗游戏资源。</p>
      <div class="confirmed-plans">
        <section v-for="plan in confirmedPlans" :key="plan.key" class="plan">
          <h3>{{ plan.days.length === 7 ? '每天' : plan.days.join('、') }}</h3>
          <p v-if="!plan.items.length">当天不执行</p>
          <RunPlan v-else :items="plan.items" :plugins="plugins"/>
        </section>
      </div>
      <p v-if="!canConfirm && !busy" class="failed">正在读取插件或插件不可用，请检查游戏中心和星期安排。</p>
      <footer class="flex confirm-actions">
        <button type="button" class="btn secondary push" autofocus @click="closeConfirmation">返回</button>
        <button type="button" class="btn primary" :data-testid="pending.kind === 'schedule' ? 'confirm-schedule' : 'confirm-live'"
          :disabled="!canConfirm" @click="confirmExecution">{{ pending.kind === 'schedule' ? '保存并启用定时' : '确认并运行' }}</button>
      </footer>
    </template>
  </dialog>
</template>


<style scoped>
.layout { height: 100vh; display: grid; grid-template-rows: auto minmax(0,1fr); }
.nav-shell { border-bottom: 1px solid var(--line); }
.bar, .inner { max-width: 1340px; margin-inline: auto; padding-inline: clamp(20px, 2.5vw, 38px); }
.bar { gap: 30px; height: 64px; }
.brand { gap: 9px; font-size: 18px; font-weight: 700; color: #232952; letter-spacing: -.45px; }
.brand img { width: 43px; }
nav { height: 100%; gap: 23px; flex-shrink: 0; }
nav button { position: relative; height: 100%; color: #536078; font-weight: 550; padding-inline: 5px; gap: 8px; }
nav button:hover, nav button[aria-current], .live { color: var(--accent); }
nav button[aria-current]::after { content: ''; position: absolute; inset: auto 4px -1px; height: 3px; border-radius: 3px; background: currentColor; }
.live { max-width: 480px; gap: 7px; font-size: 12px; }
main { overflow: auto; }
.inner { padding-bottom: 28px; }
.window-scope { border-left: 3px solid var(--accent); background: #f3f5ff; padding: 8px 12px; }
.warning { margin-top: 16px; background: #fff1ed; padding: 10px 14px; border-radius: 9px; gap: 10px; color: #ba3145; }
.confirmation { width: min(680px, 94vw); max-height: calc(100vh - 36px); flex-direction: column; }
.confirmation[open] { display: flex; }
.confirmation header, .confirm-actions { gap: 10px; flex-shrink: 0; }
.confirmation p { line-height: 1.6; color: #435673; }
.confirmed-plans { min-height: 0; overflow-y: auto; }
.plan + .plan { margin-top: 16px; }
.plan h3 { margin: 0 0 8px; color: var(--accent); font-size: 13px; }
.confirm-actions { padding-top: 14px; }

</style>
