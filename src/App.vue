<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, reactive, ref, shallowRef, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { CircleAlert, Settings, Clock3, LayoutGrid, SquareTerminal, ScrollText, X, LoaderCircle, Download, Wrench } from '@lucide/vue'
import { attemptIndex, game, isActive, profileItem, resolveGroup, stepRows, weekdays, type Group, type InstallImpact, type Item, type Profile } from './model'
import { useScheduler, type FeedEntry } from './useScheduler'
import ScheduleCenter from './ScheduleCenter.vue'
import RepositorySettings from './RepositorySettings.vue'
import DevWorkbench from './DevWorkbench.vue'
import packageInfo from '../package.json'
import Dashboard from './Dashboard.vue'
import LogsView from './LogsView.vue'
import PluginView from './PluginView.vue'
import RunPlan from './RunPlan.vue'
import ArchiveConfirm from './plugins/ArchiveConfirm.vue'
import brand from './assets/maid.png'
import { isNewer, type UpdatePolicy } from './updatePolicy'

const { data, busy, cancelling, ready, error, clockError, plugins, pluginsLoading, pluginsError, refreshPlugins, refresh,
  settings, repository, reloadNeeded, checkingUpdates, checkedUpdates, loadingArtwork, startupUpdates, updatingPlugin, updatePlugin,
  installPackage, runManual, startResident, saveWorkspace, disableGame, savePath, orderProfiles, save, saveProfile, deleteProfile,
  remove, run, runProfile, cancel, setPaused, live, pauseRun, setLivePreview, clearLive } = useScheduler()
const pages = [
  { id: 'dashboard', name: '控制台', icon: SquareTerminal },
  { id: 'plugins', name: '游戏中心', icon: LayoutGrid },
  { id: 'groups', name: '调度中心', icon: Clock3 },
  { id: 'logs', name: '运行日志', icon: ScrollText },
  { id: 'settings', name: '设置', icon: Settings },
] as const
type PageId = typeof pages[number]['id'] | 'devtools'
const page = ref<PageId>('dashboard')
function readDevToolsEnabled(): boolean {
  try {
    const raw = localStorage.getItem('om_dev_tools_enabled')
    return raw === 'true' || raw === '1'
  } catch {
    return false
  }
}
const devToolsEnabled = ref(readDevToolsEnabled())
function setDevToolsEnabled(enabled: boolean) {
  devToolsEnabled.value = enabled
  try {
    localStorage.setItem('om_dev_tools_enabled', enabled ? 'true' : 'false')
  } catch {
    // 忽略存储受限场景
  }
  if (!enabled && page.value === 'devtools') navigate('settings')
}
const selected = ref('')
const installed = computed(() => plugins.value.filter(p => p.tasks.length && settings.value.some(s => s.gameId === p.gameId)))
const missing = computed(() => settings.value.filter(s => !installed.value.some(p => p.gameId === s.gameId))
  .map(s => plugins.value.find(p => p.gameId === s.gameId)?.name || game(s.gameId).title))
const groups = computed(() => data.value.groups)
const active = computed(() => data.value.runs.find(r => r.status === 'running') ?? data.value.runs.find(isActive))
const liveErrorCount = computed(() => live.value.logs.filter(item => {
  const lv = item.level.toLowerCase()
  return lv.startsWith('err') || lv === 'fatal'
}).length)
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
const scheduleCenter = ref<InstanceType<typeof ScheduleCenter>>()
const repositorySettings = ref<InstanceType<typeof RepositorySettings>>()
function locate(gameId: string, profileId?: string) {
  if (gameId && updatingPlugin.value === gameId) return
  navigate('plugins')
  pluginView.value?.locate(gameId, profileId)
}
function createTable(gameId: string) {
  if (updatingPlugin.value === gameId) return
  navigate('plugins')
  pluginView.value?.createTable(gameId)
}
const trustDialog = ref<HTMLDialogElement>()
const thirdParty = shallowRef<FeedEntry>()
let decide: ((approved: boolean) => void) | undefined
function decideTrust(approved: boolean) {
  trustDialog.value?.close()
  decide?.(approved)
  decide = undefined
  thirdParty.value = undefined
}
async function installGame(id: string) {
  const entry = repository.value.plugins.find(item => item.id === id)
  if (!entry || thirdParty.value || active.value || updatingPlugin.value === id) return false
  if (pluginView.value?.hasDraft(id)) {
    error.value = '此游戏还有未保存的更改，请先保存或取消再更新插件。'
    return false
  }
  if (!entry.official && entry.repo !== 'azathrix/OneManager') {
    thirdParty.value = entry
    await nextTick()
    trustDialog.value?.showModal()
    if (!await new Promise<boolean>(resolve => { decide = resolve })) return undefined
  }
  return installPackage(entry, confirmArchive)
}
const archiveConfirm = ref<InstanceType<typeof ArchiveConfirm>>()
// 后端可能返回 ID 或名称，能对应到本地数据时显示名称。
async function confirmArchive(impact: InstallImpact, entry: FeedEntry) {
  if (!archiveConfirm.value) return false
  const profiles = impact.incompatibleProfiles.map(id => data.value.profiles.find(p => p.id === id)?.name ?? id)
  const affected = impact.affectedGroups.map(id => groups.value.find(g => g.id === id)?.name ?? id)
  return archiveConfirm.value.confirm(entry.name, entry.version, profiles, affected)
}
const pausing = ref(false)
async function pauseActive(id: string, paused: boolean) {
  if (pausing.value) return
  pausing.value = true
  try { await pauseRun(id, paused) } finally { pausing.value = false }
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
  kind: 'run' | 'schedule' | 'profile' | 'manual'
  group: Group
  selections: Group[]
  day: number
  done?: (group?: Group) => void
}
const pending = shallowRef<Confirmation>()

const managerRelease = computed(() => {
  const release = repository.value.app
  return release && isNewer(release.version, packageInfo.version) ? release : undefined
})
const downloaded = shallowRef<{ sha256: string; path: string }>()
const downloadPath = computed(() => downloaded.value?.sha256 === managerRelease.value?.sha256 ? downloaded.value?.path ?? '' : '')
const downloading = ref(false)
const downloadError = ref('')
const applying = ref(false)
const applyError = ref('')
const startupWarning = ref('')
const restartBlock = computed(() => {
  if (active.value) return '调度结束后可重启更新。'
  if (pluginView.value?.hasDraft() || scheduleCenter.value?.hasDraft() || repositorySettings.value?.hasDraft()) {
    return '请先保存或取消未保存的更改。'
  }
  if (!ready.value || busy.value || cancelling.value || updatingPlugin.value || thirdParty.value || pending.value) {
    return '当前操作完成后可重启更新。'
  }
  return ''
})

onMounted(async () => {
  try {
    startupWarning.value = await invoke<string | null>('update_ready') ?? ''
  } catch (error) {
    startupWarning.value = String(error)
  }
  try {
    const status = await invoke<{ enabled: boolean; port: number; skipClaimDebug: boolean }>('dev_debug_bridge_status')
    if (!status.enabled && !status.skipClaimDebug) {
      const wantBridge = localStorage.getItem('om_debug_bridge_enabled') === 'true'
      const wantSkipClaim = localStorage.getItem('om_debug_skip_claim') === 'true'
      if (wantBridge || wantSkipClaim) {
        await invoke('dev_set_debug_bridge', {
          enabled: wantBridge,
          port: status.port || 17420,
          skipClaimDebug: wantSkipClaim,
        })
      }
    } else {
      localStorage.setItem('om_debug_bridge_enabled', status.enabled ? 'true' : 'false')
      localStorage.setItem('om_debug_skip_claim', status.skipClaimDebug ? 'true' : 'false')
    }
  } catch {
    // 旧宿主或受限环境静默忽略
  }
})

async function downloadManager() {
  const release = managerRelease.value
  if (!release || downloading.value || downloadPath.value) return
  downloadError.value = ''
  applyError.value = ''
  downloading.value = true
  try {
    const path = await invoke<string>('download_manager', { sha256: release.sha256 })
    downloaded.value = { sha256: release.sha256, path }
  } catch (error) {
    downloadError.value = String(error)
  } finally { downloading.value = false }
}

async function restartToUpdate() {
  const release = managerRelease.value
  if (!release || !downloadPath.value || applying.value || restartBlock.value || document.querySelector('dialog[open]')) return
  applying.value = true
  applyError.value = ''
  try {
    await invoke('apply_manager_update', { sha256: release.sha256 })
  } catch (error) {
    downloaded.value = undefined
    applyError.value = String(error) + ' 可在设置中重新下载。'
    applying.value = false
  }
}

watch(startupUpdates, status => {
  if (status?.app && status.app.sha256 === managerRelease.value?.sha256) void downloadManager()
})

const attemptedUpdates = reactive(new Set<string>())
const nextPluginUpdate = computed(() => {
  if (!ready.value || active.value || busy.value || checkingUpdates.value || pluginsLoading.value ||
      applying.value || pending.value || thirdParty.value || updatingPlugin.value) return
  return startupUpdates.value?.plugins.find(entry => (entry.official || entry.repo === 'azathrix/OneManager') && entry.installedVersion &&
    (entry.installedRepo === entry.repo || entry.installedRepo === 'azathrix/OneManager') &&
    isNewer(entry.version, entry.installedVersion) && !attemptedUpdates.has(entry.id) &&
    !pluginView.value?.isEditing(entry.id))
})
watch(nextPluginUpdate, entry => {
  if (!entry) return
  attemptedUpdates.add(entry.id)
  void updatePlugin(entry)
})

function repositorySaved(policy: UpdatePolicy, sourcesChanged: boolean) {
  if (policy !== 'auto') startupUpdates.value = undefined
  if (!sourcesChanged) return
  if (policy === 'manual') void refreshPlugins(true, false, true)
  else void refreshPlugins()
}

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

function confirmManual(profiles: Profile[]) {
  void showConfirmation('manual', {
    id: '', name: '手动调度', enabled: false, time: '', retries: 0, mode: 'live', items: profiles.map(profileItem),
  })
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
  } else if (action.kind === 'manual') await runManual(action.selections[0].items)
  else if (action.kind === 'run') await run(action.group.id, action.group, action.selections[0])
  else action.done?.((await save(action.group, action.selections))?.result)
}
</script>

<template>
  <div class="layout" :inert="applying" :aria-busy="applying">
    <div class="nav-shell">
      <div class="bar flex">
        <button class="brand" aria-label="OneManager 控制台" @click="navigate('dashboard')"><img :src="brand" alt="">OneManager</button>
        <nav class="flex">
          <button v-for="tab in pages" :key="tab.id" :data-testid="tab.id + '-nav'"
            :aria-current="page === tab.id ? 'page' : undefined" @click="navigate(tab.id)">
            <component :is="tab.icon"/>{{ tab.name }}
            <small v-if="tab.id === 'logs' && liveErrorCount > 0" class="nav-badge err">{{ liveErrorCount }}</small>
            <small v-else-if="tab.id === 'logs' && live.logs.length > 0" class="nav-badge">{{ live.logs.length > 99 ? '99+' : live.logs.length }}</small>
          </button>
          <button v-if="devToolsEnabled" data-testid="nav-devtools"
            :aria-current="page === 'devtools' ? 'page' : undefined" @click="navigate('devtools')">
            <Wrench/>调试工具
          </button>
        </nav>
        <button v-if="active" class="live push truncate" :title="activeTitle" @click="navigate('dashboard')">
          <LoaderCircle class="spin"/><span class="truncate">{{ activeTitle }}</span>
        </button>
        <small v-else class="push">{{ data.paused ? '调度已暂停' : 'v' + packageInfo.version }}</small>
        <button v-if="ready" class="btn dispatch-switch" data-testid="pause-all" :class="data.paused ? 'primary' : 'danger'"
          :title="data.paused ? '恢复手动与定时调度，已取消的任务不会重启' : '取消当前运行和排队任务，暂停定时与手动调度'"
          @click="setPaused(!data.paused)">{{ data.paused ? '恢复调度' : '全部停止' }}</button>
      </div>
      <div v-if="startupWarning" class="update-message flex" role="status">
        <CircleAlert/><span>{{ startupWarning }}</span>
        <button class="push" type="button" aria-label="关闭更新提示" @click="startupWarning = ''"><X/></button>
      </div>
      <div v-if="managerRelease && (downloadPath || checkedUpdates)" class="update-message flex" data-testid="manager-update-banner">
        <Download/><span role="status">管理器 v{{ managerRelease.version }}{{ downloadPath ? ' 已下载' : ' 可更新' }}<template v-if="downloadPath && restartBlock"> · {{ restartBlock }}</template></span>
        <button v-if="downloadPath" type="button" class="btn primary push" data-testid="manager-update-restart"
          :disabled="applying || !!restartBlock" @click="restartToUpdate">{{ applying ? '正在重启' : '立即重启更新' }}</button>
        <button v-else type="button" class="btn secondary push" @click="navigate('settings')">查看更新</button>
      </div>
      <div v-if="applyError" class="update-message flex failed" role="alert"><CircleAlert/>{{ applyError }}</div>
    </div>
    <main ref="main">
      <div class="inner">
        <div v-if="clockError || (error && page === 'dashboard')" class="warning flex" role="alert">
          <CircleAlert/>{{ clockError || error }}
          <button v-if="!clockError" class="push" aria-label="关闭提示" @click="error=''"><X/></button>
        </div>
        <div v-if="page === 'dashboard' && !pluginsLoading && missing.length" class="warning flex" role="alert">
          <CircleAlert/>{{ missing.join('、') }} 的配置已保留，请先安装独立插件。相关定时任务在安装前无法执行。
          <button class="push" @click="locate('')">去游戏中心</button>
        </div>
        <Dashboard v-show="page === 'dashboard'" :cancelling="cancelling" :plugins="plugins" :groups="groups" :profiles="data.profiles"
          :today="today" :current="current" :runs="data.runs" :ready="ready" :busy="busy" :active="active"
          :installed="installed" @manual="confirmManual" @create-table="createTable" @select="selected=$event" @games="locate('')" @schedule="navigate('groups')"
          @cancel="cancel" @locate="locate" @run="showConfirmation('run', $event)" @reports-cleared="refresh"
          :live="live" :pausing="pausing" @pause="pauseActive" @preview="setLivePreview" @clear-live="clearLive"
          @open-logs="navigate('logs')"/>
        <div v-show="page === 'logs'">
          <LogsView :live="live" :running="Boolean(active && active.status === 'running')"
            :active-title="activeTitle" :pausing="pausing"
            @pause="active && pauseActive(active.id, $event)"
            @clear="clearLive"/>
        </div>
        <div v-show="page === 'plugins'">
          <PluginView ref="pluginView" :reload-needed="reloadNeeded" :plugins="plugins" :profiles="data.profiles" :groups="groups" :loading="pluginsLoading"
            :checking="checkingUpdates" :loading-artwork="loadingArtwork" :updating-plugin="updatingPlugin"
            :error="error" :disabled="!ready || busy" :save-profile="saveProfile" :active-run="!!active"
            :settings="settings" :start-resident="startResident" :save-workspace="saveWorkspace"
            :active="active" :feed="repository.plugins" @stop="cancel" :install-game="installGame" :disable-game="disableGame" :save-path="savePath"
            :order-profiles="orderProfiles" :delete-profile="deleteProfile" @refresh="refreshPlugins" @run-profile="confirmProfile"/>
        </div>
        <div v-show="page === 'groups'">
          <ScheduleCenter v-if="ready" ref="scheduleCenter" @create-table="createTable" :groups="groups" :profiles="data.profiles" :runs="data.runs" :plugins="installed"
            :busy="busy" :error="error || pluginsError" :selected="selected" :save-group="saveGroup"
            :remove-group="async id => Boolean(await remove(id))" @select="selected=$event" @games="locate('')"/>
        </div>
        <div v-show="page === 'settings'">
          <p v-if="error || pluginsError" class="warning" role="alert">{{ error || pluginsError }}</p>
          <RepositorySettings ref="repositorySettings" :active="page === 'settings'" :status="repository" :loading="pluginsLoading || checkingUpdates" :busy="busy || !!active"
            :updating-plugin="updatingPlugin" :downloading="downloading" :download-path="downloadPath" :download-error="downloadError"
            :dev-tools-enabled="devToolsEnabled"
            @refresh="refreshPlugins" @saved="repositorySaved" @download="downloadManager" @update="installGame"
            @toggle-dev-tools="setDevToolsEnabled"/>
        </div>
        <div v-if="devToolsEnabled" v-show="page === 'devtools'">
          <DevWorkbench/>
        </div>
      </div>
    </main>
  </div>
  <dialog ref="trustDialog" class="confirmation" aria-label="确认第三方插件来源" @cancel.prevent="decideTrust(false)">
    <template v-if="thirdParty">
      <h2>信任并运行第三方插件？</h2>
      <p>{{ thirdParty.name }} v{{ thirdParty.version }} · {{ thirdParty.repo }}</p>
      <p class="window-scope">安装时会立即运行此仓库提供的 Windows 程序，它拥有当前账户权限。插件界面代码在管理器中运行。文件校验无法证明代码安全，请仅安装你信任的插件。</p>
      <small style="overflow-wrap:anywhere">SHA-256 {{ thirdParty.sha256 }}</small>
      <small v-if="thirdParty.uiSha256" style="overflow-wrap:anywhere">界面 SHA-256 {{ thirdParty.uiSha256 }}</small>
      <footer class="flex confirm-actions">
        <button type="button" class="btn secondary push" autofocus @click="decideTrust(false)">取消</button>
        <button type="button" class="btn primary" @click="decideTrust(true)">信任并安装</button>
      </footer>
    </template>
  </dialog>
  <dialog ref="confirmation" aria-labelledby="confirmation-title" class="confirmation" @cancel.prevent="closeConfirmation">
    <template v-if="pending">
      <header class="flex"><CircleAlert/><h2 id="confirmation-title">
        {{ pending.kind === 'manual' ? '确认手动调度' : pending.kind === 'profile' ? '确认单表运行' : pending.kind === 'run' ? '确认真实运行' : '确认启用真实定时' }}
      </h2></header>
      <p v-if="pending.kind === 'profile'">本次只运行「{{ pending.group.name }}」一次，不改变定时安排。{{ active?.group.id.startsWith('resident:') ? '本次运行会先停止常驻辅助。' : active ? '已在运行的任务结束后按队列执行。' : '' }}</p>
      <p v-else-if="pending.kind === 'manual'">按下列顺序执行一次，不改变定时安排。</p>
      <p v-else-if="pending.kind === 'run'">开始后将运行「{{ pending.group.name }}」中的游戏任务。</p>
      <p v-else>应用运行时，「{{ pending.group.name }}」将在本地时间按所选星期在 {{ pending.group.time }} 自动运行，无需再次确认。</p>
      <p v-if="active?.group.id.startsWith('resident:') && (pending.kind === 'manual' || pending.kind === 'run')">本次调度会先停止常驻辅助。</p>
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
  <ArchiveConfirm ref="archiveConfirm"/>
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
.nav-badge { padding: 0 6px; border-radius: 999px; background: #eef1fa; color: #4f5f7b; font-size: 11px; font-weight: 600; line-height: 18px; font-variant-numeric: tabular-nums; }
.nav-badge.err { background: #ffe4e8; color: #b4233b; }
.dispatch-switch { flex: none; height:32px; margin-left:-14px; padding:0 12px; font-size:12px; border-radius:9px }
.dispatch-switch.danger { color:#b82741; background:#fff3f5; border:1px solid #f6cbd3 }
.dispatch-switch.danger:hover { color:white; background:#c73650 }
.live { min-width:0; max-width: 400px; gap: 7px; font-size: 12px; }
main { overflow: auto; }
.inner { padding-bottom: 28px; }
.window-scope { border-left: 3px solid var(--accent); background: #f3f5ff; padding: 8px 12px; }
.warning { margin-top: 16px; background: #fff1ed; padding: 10px 14px; border-radius: 9px; gap: 10px; color: #ba3145; }
.update-message { gap: 9px; padding: 7px clamp(20px, 2.5vw, 38px); background: #f0f2ff; color: #384279; font-size: 13px; overflow-wrap: anywhere; }
.update-message .btn { flex: none; height: 30px; }
.update-message svg { flex: none; width: 16px; height: 16px; }
.confirmation { width: min(680px, 94vw); max-height: calc(100vh - 36px); flex-direction: column; }
.confirmation[open] { display: flex; }
.confirmation header, .confirm-actions { gap: 10px; flex-shrink: 0; }
.confirmation p { line-height: 1.6; color: #435673; }
.confirmed-plans { min-height: 0; overflow-y: auto; }
.plan + .plan { margin-top: 16px; }
.plan h3 { margin: 0 0 8px; color: var(--accent); font-size: 13px; }
.confirm-actions { padding-top: 14px; }

</style>
