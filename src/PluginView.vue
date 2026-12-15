<script setup lang="ts">
import { computed, nextTick, ref, watch, type Component } from 'vue'
import { Activity, Swords, SlidersHorizontal, Users, BookOpen, Check, ChevronLeft, Copy, GripVertical, LayoutTemplate, Monitor, Play, Plus, RotateCw, Trash2 } from '@lucide/vue'
import { coverFor, game, profileItem, type GameSettings, type Item, type Run, type Group, type Plugin, type Profile } from './model'
import RunPlan from './RunPlan.vue'
import GenericSettings, { validGenericConfig } from './plugins/GenericSettings.vue'
import GameCatalog from './plugins/GameCatalog.vue'
import WindowDiagnosis from './plugins/WindowDiagnosis.vue'
import WutheringSettings, { validWutheringConfig } from './plugins/WutheringSettings.vue'
import { moveTo, useSortable } from './plugins/sortable'
import ZenlessSettings, { validZenlessConfig } from './plugins/ZenlessSettings.vue'
import { zenlessPresets } from './plugins/zenlessPresets'
import type { FeedEntry } from './useScheduler'
import WutheringCombat from './plugins/WutheringCombat.vue'
import WutheringOptions from './plugins/WutheringOptions.vue'
import { assistOptions, bindTeams, equalConfig, initialWorkspace, isFunctionalTask, newParams, residentParams, supportsWorkspace, workspaceIssue, type WutheringWorkspace } from './plugins/wutheringWorkspace'
import { functionalPresets, wutheringPresets, type TablePreset } from './plugins/wutheringPresets'

const props = defineProps<{
  plugins: Plugin[]
  reloadNeeded: boolean
  profiles: Profile[]
  groups: Group[]
  settings: GameSettings[]
  loading: boolean
  error: string
  disabled: boolean
  activeRun?: boolean
  active?: Run
  feed: FeedEntry[]
  startResident: (item: Item) => Promise<boolean>
  saveWorkspace: (params: Record<string, unknown>) => Promise<boolean>
  installGame: (id: string) => Promise<boolean | undefined>
  disableGame: (id: string) => Promise<boolean>
  savePath: (id: string, path: string, confirmedGroups: string[], launchOnDemand: boolean) => Promise<boolean>
  orderProfiles: (id: string, ids: string[]) => Promise<boolean>
  saveProfile: (profile: Profile, confirmedGroups: string[]) => Promise<Profile | undefined>
  deleteProfile: (id: string) => Promise<boolean>
}>()
const emit = defineEmits<{ stop: [id: string]; refresh: [cached?: boolean]; runProfile: [profile: Profile] }>()

const editors = new Map<string, {
  component: Component
  presets: TablePreset[]
  validate: (config: Profile['config'], plugin: Plugin) => boolean
}>([
  ['wuthering-waves', { component: WutheringSettings, validate: validWutheringConfig, presets: wutheringPresets }],
  ['zenless-zone-zero', { component: ZenlessSettings, validate: validZenlessConfig, presets: zenlessPresets }],
])

const gameId = ref('')
const selectedGame = computed(() => game(gameId.value, plugin.value?.name))
const cover = computed(() => coverFor(gameId.value))
const installed = computed(() => props.plugins.filter(p => p.tasks.length && props.settings.some(s => s.gameId === p.gameId)).map(p => p.gameId))
const plugin = computed(() => props.plugins.find(entry => entry.gameId === gameId.value))
const gameSettings = computed(() => props.settings.find(entry => entry.gameId === gameId.value))
const gameGroups = computed(() => props.groups.filter(group => group.items.some(item => item.gameId === gameId.value)))
const scheduledGameGroups = computed(() => gameGroups.value.filter(group => group.enabled))
const detectedPath = computed(() => getDetectedPath(plugin.value))
const editor = computed(() => editors.get(gameId.value) ?? { component: GenericSettings, validate: validGenericConfig, presets: [] })
const profiles = computed(() => {
  const entries = props.profiles.filter(profile => profile.gameId === gameId.value)
  const positions = new Map(gameSettings.value?.profileOrder.map((id, index) => [id, index]))
  return entries.sort((a, b) => (positions.get(a.id) ?? Infinity) - (positions.get(b.id) ?? Infinity))
})
const onlyInstalled = ref(false)
const icons = ref(false)
const tab = ref<DetailTab>('tasks')
const draft = ref<Profile>()
const original = ref<Profile>()
const editorKey = ref(0)
const storedProfile = computed(() => profiles.value.find(profile => profile.id === draft.value?.id))
const dirty = computed(() => JSON.stringify(draft.value) !== JSON.stringify(original.value))
const path = ref('')
const savedPath = computed(() => gameSettings.value?.gamePath ?? '')
const launch = ref(false)
const savedLaunch = computed(() => gameSettings.value?.launchOnDemand ?? false)
const pathDirty = computed(() => path.value !== savedPath.value || launch.value !== savedLaunch.value)
function resetSettings() {
  path.value = savedPath.value
  launch.value = savedLaunch.value
}
const pathValid = computed(() => new TextEncoder().encode(path.value.trim()).length <= 1024 && !/\p{Cc}/u.test(path.value))
const busy = ref(false)
const requestError = ref('')
const status = ref('')

const pluginTabs = [
  { id: 'resident', label: '常驻辅助', icon: Activity },
  { id: 'combat', label: '战斗配置', icon: Swords },
  { id: 'teams', label: '队伍管理', icon: Users },
  { id: 'options', label: '插件设置', icon: SlidersHorizontal },
] as const
type DetailTab = 'tasks' | 'settings' | typeof pluginTabs[number]['id']
const enhanced = computed(() => supportsWorkspace(plugin.value))
const update = computed(() => props.feed.find(row => row.id === gameId.value && row.installedVersion
  && row.version.localeCompare(row.installedVersion, 'en', { numeric: true }) > 0))
const workspace = ref(initialWorkspace())
const expected = ref<unknown>(null)
const savedWorkspace = computed(() => (expected.value ?? initialWorkspace()) as WutheringWorkspace)
const workspaceDirty = computed(() => enhanced.value && !equalConfig(savedWorkspace.value, workspace.value))
const running = computed(() => props.active?.group.id.startsWith('resident:') && props.active.group.items[0]?.gameId === gameId.value)
const blocked = computed(() => props.active ? '请等待当前调度结束。' : pathDirty.value || !savedPath.value
  ? '请先在游戏设置中保存客户端路径。' : workspaceDirty.value ? '请先保存插件配置。' : '')
function resetWorkspace() {
  expected.value = gameSettings.value?.workspace ?? null
  workspace.value = JSON.parse(JSON.stringify(savedWorkspace.value))
}
function changesForWorkspace(): [Profile, Profile['config']][] {
  const changes: [Profile, Profile['config']][] = []
  for (const profile of profiles.value) {
    if (!profile.config.teamBindings) continue
    try {
      const config = bindTeams(profile.config, workspace.value.library)
      if (!equalConfig(profile.config, config)) changes.push([profile, config])
    } catch (error) {
      throw Error('「' + profile.name + '」' + (error as Error).message)
    }
  }
  return changes
}
const issue = computed(() => {
  if (!enhanced.value) return ''
  const error = workspaceIssue(workspace.value)
  if (error) return error
  try {
    changesForWorkspace()
    if (draft.value) bindTeams(draft.value.config, workspace.value.library)
  } catch (error) { return (error as Error).message }
  return ''
})
function requestWorkspaceSave() {
  if (issue.value || !workspaceDirty.value) return
  const changes = changesForWorkspace()
  const ids = new Set(changes.map(([profile]) => profile.id))
  const groups = scheduledGameGroups.value.filter(group => group.items.some(item =>
    item.gameId === gameId.value && (ids.has(item.profileId ?? '') || item.rules?.some(rule => ids.has(rule.profileId)) ||
      Object.values(item.overrides ?? {}).some(id => ids.has(id)))))
  const save = () => perform('保存插件配置失败。', async () => {
    const wasDirty = dirty.value
    const success = await props.saveWorkspace({ gameId: gameId.value, expected: expected.value,
      workspace: workspace.value, changes, confirmedGroups: groups.map(group => group.id) })
    if (!success) return false
    resetWorkspace()
    if (wasDirty && draft.value) {
      draft.value.config = bindTeams(draft.value.config, savedWorkspace.value.library)
      if (storedProfile.value) original.value = cloneProfile(storedProfile.value)
    } else if (storedProfile.value) edit(storedProfile.value, true)
    status.value = '插件配置已保存'
    closeDialog()
    return true
  })
  if (!groups.length) return void save()
  void ask({
    heading: '同步战斗配置到定时任务？',
    message: formatGroups(groups) + '已开启定时。下次运行会使用新的队伍和战斗方案，已入队的任务保持原配置。',
    label: '确认并保存', action: save,
  })
}
function requestResident() {
  if (blocked.value || !plugin.value || issue.value) return
  const data = savedWorkspace.value
  const options = assistOptions.filter(([key]) => data.resident[key]).map(([, name]) => name)
  if (!options.length) return
  const params = residentParams(plugin.value, data)
  const item = { gameId: gameId.value, taskId: plugin.value.taskId,
    config: { gamePath: savedPath.value, resident: true, tasks: [{ id: 'resident', taskId: 'continuous-assist', params }] } }
  void ask({
    heading: '开启常驻辅助？',
    message: options.join('、') + '将作用于已打开的鸣潮。可在这里或控制台停止，调度开始时自动停止。',
    label: '确认开启',
    action: () => perform('启动辅助失败。', async () => {
      if (!await props.startResident(item)) return false
      closeDialog()
      return true
    }),
  })
}
const legacyRows = computed(() => {
  const config = draft.value?.config
  if (!enhanced.value || !config || config.flowVersion || !Array.isArray(config.tasks)) return []
  return config.tasks.filter(row => plugin.value?.tasks.some(task => task.id === row.taskId && isFunctionalTask(task)))
})
function simplify() {
  if (!draft.value || dirty.value || !legacyRows.value.length) return
  const name = availableName(draft.value.name + ' · 精简')
  const rows = JSON.parse(JSON.stringify(legacyRows.value))
  const labels = legacyRows.value.map(row => plugin.value?.tasks.find(task => task.id === row.taskId)?.name)
  void ask({ heading: '从旧表创建功能任务表？',
    message: '保留 ' + labels.join('、') + '。窗口检查、返回与领奖核对交给插件处理，常驻辅助与账号步骤不复制。原表和定时安排不变。',
    label: '创建副本', action: () => { closeDialog(); makeDraft(name, rows, false) },
  })
}

watch(savedPath, (value, previous) => {
  if (path.value === previous) path.value = value
})

const nameError = computed(() => {
  const name = draft.value?.name.trim() ?? ''
  if (Array.from(name).length > 24) return '任务表名称最多 24 个字符。'
  if (profiles.value.some(entry => entry.id !== draft.value?.id && entry.name === name)) return '已有同名任务表。'
  return ''
})
const valid = computed(() => {
  const profile = draft.value
  return Boolean(profile?.name.trim() && !nameError.value && plugin.value &&
    editor.value?.validate(profile.config, plugin.value))
})
const references = computed(() => {
  const id = storedProfile.value?.id
  if (!id) return []
  return gameGroups.value.filter(group => group.items.some(item => item.gameId === gameId.value &&
    (item.rules?.some(rule => rule.profileId === id) || item.profileId === id ||
      Object.values(item.overrides ?? {}).includes(id))))
})
const scheduledReferences = computed(() => references.value.filter(group => group.enabled))

const {
  source: draggedProfile, target: dropTarget, start: startDrag, over: dragOver, drop: dropProfile, finish: finishDrag,
} = useSortable((source, target) => void reorderProfiles(source, target))

const dialog = ref<HTMLDialogElement>()
const pending = ref<{
  heading: string
  message: string
  label: string
  danger?: boolean
  profile?: Profile
  action: () => void | Promise<void>
}>()
const presetsOpen = ref(false)
const presets = computed(() => enhanced.value ? functionalPresets : editor.value?.presets ?? [])
const presetId = ref('')
const presetReviewed = ref(false)
const preset = computed(() => presets.value.find(entry => entry.id === presetId.value) ?? presets.value[0])
const presetTasks = computed(() => preset.value?.tasks.flatMap(id => plugin.value?.tasks.find(task => task.id === id) ?? []) ?? [])

function getDetectedPath(entry?: Plugin) {
  return typeof entry?.defaultConfig.gamePath === 'string' ? entry.defaultConfig.gamePath : ''
}

function cloneProfile(profile: Profile): Profile {
  return JSON.parse(JSON.stringify(profile))
}

function edit(profile?: Profile, keepSelection = false) {
  original.value = profile?.id ? cloneProfile(profile) : undefined
  draft.value = profile && cloneProfile(profile)
  if (!keepSelection) editorKey.value++
  requestError.value = ''
  status.value = ''
}

async function ask(question: NonNullable<typeof pending.value>) {
  pending.value = question
  requestError.value = ''
  await nextTick()
  if (!dialog.value?.open) dialog.value?.showModal()
}

function closeDialog() {
  dialog.value?.close()
  pending.value = undefined
  presetsOpen.value = false
}

function leaveDraft(action: () => void, includePath = false) {
  const changedPath = includePath && pathDirty.value
  const changedWorkspace = includePath && workspaceDirty.value
  if (!dirty.value && !changedPath && !changedWorkspace) {
    action()
    return
  }
  const subject = changedWorkspace ? '当前游戏' : dirty.value && changedPath ? '任务表和游戏设置' : changedPath ? '游戏设置' : '当前任务表'
  void ask({
    heading: '放弃未保存的更改？',
    message: subject + '有未保存的更改。返回可继续编辑或保存。',
    label: '放弃更改',
    action: () => { closeDialog(); action() },
  })
}

function openGame(id: string) {
  gameId.value = id
  presetId.value = ''
  tab.value = 'tasks'
  resetWorkspace()
  resetSettings()
  edit(profiles.value[0])
}

function closeGame() {
  leaveDraft(() => {
    gameId.value = ''
    resetSettings()
    edit()
  }, true)
}

function switchTab(next: DetailTab) {
  tab.value = next
  requestError.value = ''
  status.value = ''
}

function locate(game: string, profileId?: string) {
  if (busy.value) return
  if (!installed.value.includes(game)) {
    if (gameId.value) closeGame()
    onlyInstalled.value = false
    return
  }
  const show = () => {
    if (gameId.value !== game) openGame(game)
    const target = profiles.value.find(p => p.id === profileId)
    if (target) selectProfile(target)
    switchTab(target ? 'tasks' : 'settings')
  }
  if (gameId.value !== game) leaveDraft(show, true)
  else show()
}
function createTable(id: string) {
  if (busy.value || !installed.value.includes(id)) return
  leaveDraft(() => { openGame(id); makeDraft('', []) }, true)
}
defineExpose({ locate, createTable })

async function perform(failure: string, action: () => Promise<boolean>) {
  if (busy.value || props.disabled) return
  busy.value = true
  requestError.value = ''
  status.value = ''
  try {
    if (!await action()) requestError.value = props.error || failure
  } catch (error) {
    requestError.value = error instanceof Error ? error.message : String(error || failure)
  } finally {
    busy.value = false
  }
}

function installGame(id: string) {
  void perform('安装插件失败，请重试。', async () => {
    const entry = props.plugins.find(candidate => candidate.gameId === id)
    if (!entry) return false
    const installed = await props.installGame(id)
    if (installed === undefined) return true
    if (!installed) return false
    status.value = entry.name + '插件已安装'
    return true
  })
}

function selectProfile(profile: Profile) {
  if (profile.id !== draft.value?.id) leaveDraft(() => edit(profile))
}

function makeDraft(name: string, tasks: { id: string; params: Record<string, unknown> }[], useDefaults = true) {
  const entry = plugin.value
  if (!entry) return
  edit({
    id: '', gameId: entry.gameId, name, taskId: entry.taskId,
    config: { gamePath: savedPath.value, tasks, ...(enhanced.value ? { flowVersion: 1,
      teamBindings: Object.fromEntries(tasks.filter(row => useDefaults && row.params.combat && savedWorkspace.value.defaultTeamId)
        .map(row => [row.id, { combat: savedWorkspace.value.defaultTeamId }])) } : {}) },
  })
}

function newProfile() {
  leaveDraft(() => makeDraft('', []))
}

function availableName(name: string, startingIndex = 0) {
  const names = new Set(profiles.value.map(entry => entry.name))
  const characters = Array.from(name)
  for (let index = startingIndex; ; index++) {
    const suffix = index === 0 ? '' : index === 1 ? '（副本）' : `（副本 ${index}）`
    const candidate = characters.slice(0, 24 - suffix.length).join('') + suffix
    if (!names.has(candidate)) return candidate
  }
}

function copyProfile() {
  const profile = storedProfile.value
  if (!profile || dirty.value) return
  edit({ ...profile, id: '', name: availableName(profile.name, 1) })
}

async function openPresets() {
  requestError.value = ''
  presetReviewed.value = false
  presetsOpen.value = true
  await nextTick()
  if (!dialog.value?.open) dialog.value?.showModal()
}

function selectPreset(id: string) {
  presetId.value = id
  presetReviewed.value = false
}

function copyPreset() {
  if (preset.value.review && !presetReviewed.value) return
  if (presetTasks.value.length !== preset.value.tasks.length) return
  const name = availableName(preset.value.name)
  const tasks = presetTasks.value.map((task, index) => ({
    id: task.id + '-' + index, taskId: task.id, params: { ...(enhanced.value ? newParams(task, savedWorkspace.value) : task.defaults), ...preset.value.options?.[task.id] },
  }))
  closeDialog()
  leaveDraft(() => makeDraft(name, tasks))
}

function cancelEdit() {
  leaveDraft(() => edit(storedProfile.value ?? profiles.value[0]))
}

async function reorderProfiles(source: string, target: string) {
  const ids = profiles.value.map(profile => profile.id)
  const order = moveTo(ids, ids.indexOf(source), ids.indexOf(target))
  if (!order) return
  await perform('保存任务表顺序失败，请重试。', async () => {
    if (!await props.orderProfiles(gameId.value, order)) return false
    status.value = '任务表顺序已保存'
    return true
  })
}

function moveProfileByKey(event: KeyboardEvent, index: number) {
  const backward = event.key === 'ArrowLeft' || event.key === 'ArrowUp'
  if (!backward && event.key !== 'ArrowRight' && event.key !== 'ArrowDown') return
  event.preventDefault()
  const target = profiles.value[index + (backward ? -1 : 1)]
  if (target) void reorderProfiles(profiles.value[index].id, target.id)
}

function persist(profile: Profile, confirmedGroups: string[]) {
  return perform('保存任务表失败，请重试。', async () => {
    const saved = await props.saveProfile(profile, confirmedGroups)
    if (!saved) return false
    edit(saved, true)
    status.value = '任务表已保存'
    closeDialog()
    return true
  })
}

function formatGroups(groups: Group[]) {
  return groups.map(group => `「${group.name}」`).join('、')
}

function requestSave() {
  if (!draft.value || !valid.value || workspaceDirty.value || busy.value || props.disabled) return
  const profile = cloneProfile(draft.value)
  if (enhanced.value) profile.config = bindTeams(profile.config, savedWorkspace.value.library)
  profile.name = profile.name.trim()
  const groups = scheduledReferences.value
  if (!groups.length) {
    void persist(profile, [])
    return
  }
  void ask({
    heading: '确认修改定时使用的任务表',
    message: `${formatGroups(groups)}已开启定时。后续运行会使用新任务表设置。`,
    label: '确认并保存',
    profile,
    action: () => persist(profile, groups.map(group => group.id)),
  })
}

function requestDelete() {
  const profile = storedProfile.value
  if (!profile || references.value.length) return
  void ask({
    heading: `删除「${profile.name}」？`,
    message: dirty.value ? '删除任务表时也会放弃当前未保存的更改。' : '删除后需要重新创建此任务表。',
    label: '确认删除',
    danger: true,
    action: () => perform('删除任务表失败，请重试。', async () => {
      if (!await props.deleteProfile(profile.id)) return false
      edit(profiles.value.find(entry => entry.id !== profile.id))
      closeDialog()
      status.value = '任务表已删除'
      return true
    }),
  })
}

function persistPath(value: string, groups: string[]) {
  return perform('保存游戏设置失败，请重试。', async () => {
    if (!await props.savePath(gameId.value, value, groups, launch.value)) return false
    path.value = value
    if (draft.value) draft.value.config.gamePath = value
    if (original.value) original.value.config.gamePath = value
    closeDialog()
    status.value = '游戏设置已保存'
    return true
  })
}

function requestPathSave() {
  if (!pathValid.value || busy.value || props.disabled) return
  const value = path.value.trim()
  const groups = scheduledGameGroups.value
  const conflict = Boolean(gameSettings.value?.paths.length)
  if (!groups.length && !conflict && (!launch.value || savedLaunch.value)) {
    void persistPath(value, [])
    return
  }
  void ask({
    heading: '确认保存游戏启动设置',
    message: [
      conflict ? '保存后会为此游戏的全部任务表统一客户端路径。' : '',
      groups.length ? `${formatGroups(groups)}已开启定时。后续运行会使用新的启动设置。` : '',
      launch.value ? '运行到此游戏时，若未打开，将尝试启动一次。可能出现前台窗口、系统授权或登录提示。' : '只连接已打开的游戏，不主动启动。',
    ].filter(Boolean).join(''),
    label: '确认并保存',
    action: () => persistPath(value, groups.map(group => group.id)),
  })
}

function requestDisable() {
  if (scheduledGameGroups.value.length || props.activeRun) return
  void ask({
    heading: `停用${selectedGame.value.title}插件？`,
    message: [
      gameGroups.value.length ? `${formatGroups(gameGroups.value)}包含此游戏，重新安装插件后才可继续使用。` : '',
      '已保存的任务表会保留。',
      dirty.value || pathDirty.value || workspaceDirty.value ? '停用会放弃未保存的更改。' : '',
    ].join(''),
    label: '确认停用',
    danger: true,
    action: () => perform('停用插件失败，请重试。', async () => {
      if (!await props.disableGame(gameId.value)) return false
      gameId.value = ''
      resetSettings()
      edit()
      closeDialog()
      status.value = '插件已停用'
      return true
    }),
  })
}
</script>

<template>
  <section class="plugin-page" data-testid="plugin-catalog">
    <p v-if="(requestError || error) && !pending && !presetsOpen" class="failed operation-error" role="alert">{{ requestError || error }}</p>
    <template v-if="!gameId">
      <GameCatalog :plugins="plugins" :installed="installed" :busy="busy || disabled" :installing="busy"
        :active-run="activeRun" :loading="loading" :reload-needed="reloadNeeded" @reload="emit('refresh')"
        v-model:only-installed="onlyInstalled" v-model:icons="icons" @open="openGame" @install="installGame"/>
    </template>

    <template v-else>
      <header class="detail-hero" :class="{ 'has-art': cover }">
        <img v-if="cover" :src="cover" alt="" draggable="false">
        <button class="back-link" type="button" data-testid="game-center-back" :disabled="busy"
          @click="closeGame"><ChevronLeft :size="15"/>游戏中心</button>
        <h1>{{ selectedGame.title }}</h1>
      </header>
      <nav class="detail-tabs" aria-label="游戏详情">
        <button type="button" data-testid="game-tasks-tab" :aria-current="tab === 'tasks' ? 'page' : undefined"
          :disabled="busy" @click="switchTab('tasks')"><BookOpen :size="16"/>任务表</button>
        <template v-if="enhanced">
          <button v-for="page in pluginTabs" :key="page.id" type="button" :data-testid="'game-' + page.id + '-tab'"
            :aria-current="tab === page.id ? 'page' : undefined" :disabled="busy" @click="switchTab(page.id)">
            <component :is="page.icon" :size="16"/>{{ page.label }}<i v-if="page.id === 'resident' && running" class="live-dot"/>
          </button>
        </template>
        <button type="button" data-testid="game-settings-tab" :aria-current="tab === 'settings' ? 'page' : undefined"
          :disabled="busy" @click="switchTab('settings')"><Monitor :size="16"/>游戏设置</button>
      </nav>

      <div v-if="update" class="update-plugin">
        <span>新版 v{{ update.version }} · {{ update.notes }}</span>
        <button class="btn outline" type="button" :disabled="busy || disabled || activeRun || dirty || workspaceDirty || pathDirty"
          @click="installGame(gameId)">更新插件</button>
      </div>
      <section v-if="enhanced && tab !== 'tasks' && tab !== 'settings'" class="workspace">
        <WutheringCombat v-if="tab === 'teams' || tab === 'combat'" :page="tab" v-model:library="workspace.library" :disabled="busy || disabled"/>
        <WutheringOptions v-else :page="tab" v-model:data="workspace" :disabled="busy || disabled" :running="!!running"
          :blocked="issue || blocked" @start="requestResident" @stop="active && emit('stop', active.id)"/>
        <footer class="editor-actions">
          <span class="feedback" role="status" :class="issue ? 'failed' : workspaceDirty ? 'muted' : 'success'">
            {{ issue || (workspaceDirty ? '有未保存的更改，保存时将同步所有引用的任务表' : status || '已保存') }}
          </span>
          <button v-if="workspaceDirty" class="btn outline" :disabled="disabled || busy" @click="resetWorkspace">取消</button>
          <button class="btn primary" data-testid="workspace-save" :disabled="disabled || busy || !workspaceDirty || !!issue"
            @click="requestWorkspaceSave"><Check :size="16"/>保存插件配置</button>
        </footer>
      </section>
      <div v-show="tab === 'tasks'" data-testid="game-tasks">
        <TransitionGroup tag="ul" name="profile-order" class="profile-list" data-testid="profile-list" aria-label="任务表">
          <li v-for="(profile, index) in profiles" :key="profile.id" class="profile-tab"
            :data-active="profile.id === draft?.id" :data-dragged="draggedProfile === profile.id"
            :data-drop-target="dropTarget === profile.id"
            @dragover="dragOver($event, profile.id)" @drop="dropProfile($event, profile.id)">
            <button class="profile-grip" type="button" data-testid="profile-grip" :draggable="profiles.length > 1 && !busy && !disabled"
              :aria-label="'排序 ' + profile.name" aria-keyshortcuts="ArrowLeft ArrowRight ArrowUp ArrowDown"
              title="拖动排序，也可使用方向键" :disabled="busy || disabled || profiles.length < 2"
              @dragstart="startDrag($event, profile.id)" @dragend="finishDrag" @keydown="moveProfileByKey($event, index)">
              <GripVertical :size="15"/>
            </button>
            <button class="profile-option" type="button" data-testid="profile-option" :data-profile-id="profile.id"
              :aria-current="profile.id === draft?.id ? 'true' : undefined" :disabled="busy"
              @click="selectProfile(profile)">{{ profile.name }}</button>
          </li>
          <li v-if="draft && !draft.id" key="draft" class="profile-tab" data-active="true"><span class="new-label">未保存的任务表</span></li>
          <li key="tools" class="profile-tools">
            <button v-if="editor && plugin" class="btn text-button" type="button" data-testid="profile-new"
              :disabled="busy || disabled" @click="newProfile"><Plus :size="16"/>新建</button>
            <button v-if="presets.length" class="btn text-button" type="button" data-testid="profile-presets"
              :disabled="busy || disabled" @click="openPresets"><LayoutTemplate :size="16"/>预设</button>
          </li>
        </TransitionGroup>

        <p v-if="workspaceDirty" class="update-plugin">先保存或取消其他页的插件配置，任务表将使用已保存的方案。</p>
        <div v-if="legacyRows.length" class="update-plugin">
          <span>此表保留旧版步骤。可创建一张只包含功能任务的新表，原表不变。</span>
          <button class="btn outline" data-testid="simplify-profile" :disabled="dirty || busy || disabled" @click="simplify">精简为新表</button>
        </div>
        <form v-if="draft && editor && plugin" class="profile-form" @submit.prevent="requestSave">
          <fieldset :disabled="busy || disabled">
            <component :is="editor.component" :key="editorKey" :plugin="plugin" v-bind="enhanced ? { workspace: savedWorkspace } : {}" v-model:config="draft.config">
              <template #heading>
                <div class="profile-name-line">
                  <label class="profile-name">
                    <span class="visually-hidden">任务表名称</span>
                    <input v-model="draft.name" type="text" data-testid="profile-name" placeholder="任务表名称"
                      :aria-invalid="!!nameError" :aria-describedby="nameError ? 'profile-name-error' : undefined" required>
                  </label>
                  <button v-if="storedProfile" class="btn text-button" type="button" data-testid="profile-copy"
                    :disabled="dirty" @click="copyProfile"><Copy :size="15"/>复制</button>
                  <button v-if="storedProfile" class="btn text-button delete-profile" type="button" data-testid="profile-delete"
                    :disabled="Boolean(references.length)" @click="requestDelete"><Trash2 :size="15"/>删除</button>
                </div>
                <small v-if="nameError" id="profile-name-error" class="failed">{{ nameError }}</small>
              </template>

              <template #actions>
                <p v-if="references.length" class="muted references" data-testid="profile-references">
                  {{ formatGroups(references) }}正在引用此任务表。解除引用后可删除。
                </p>
                <footer class="editor-actions">
                  <span class="feedback" :class="dirty ? 'muted' : 'success'" role="status">
                    {{ dirty ? '有未保存的更改' : status || '已保存' }}
                  </span>
                  <button v-if="storedProfile && !dirty" class="btn primary" type="button" data-testid="run-profile"
                    :disabled="!valid || pathDirty || workspaceDirty" :title="pathDirty ? '请先保存或取消启动设置更改' : '只运行本表一次，不改变定时安排'"
                    @click="emit('runProfile', storedProfile)"><Play :size="15"/>运行此表</button>
                  <button v-if="dirty" class="btn outline" type="button" data-testid="profile-cancel" @click="cancelEdit">取消</button>
                  <button class="btn" :class="dirty ? 'primary' : 'outline'" type="submit" data-testid="profile-save" :disabled="!valid || !dirty || workspaceDirty">
                    <Check :size="16"/>保存任务表
                  </button>
                </footer>
              </template>
            </component>
          </fieldset>
        </form>
        <p v-else class="task-placeholder muted">
          {{ editor && plugin ? '新建空白任务表，或从预设复制一张，再编排任务和参数。' : '当前无法读取此游戏的任务配置。' }}
        </p>
      </div>

      <section v-show="tab === 'settings'" v-if="gameSettings" class="game-settings" data-testid="game-settings">
        <form class="settings-card" @submit.prevent="requestPathSave">
          <fieldset :disabled="busy || disabled">
            <h2>启动设置</h2>
            <div class="path-line">
              <label class="path-input">客户端路径
                <input v-model="path" type="text" data-testid="field-gamePath" :aria-invalid="!pathValid"
                  aria-describedby="game-path-hint" spellcheck="false" placeholder="填写游戏程序的完整路径">
              </label>
              <button class="btn outline" type="button" data-testid="field-use-detected-path"
                :disabled="!detectedPath || path === detectedPath" @click="path = detectedPath">使用检测路径</button>
              <button class="btn outline" type="button" data-testid="game-detect" :disabled="loading" @click="emit('refresh', true)">
                <RotateCw :class="{ spin: loading }"/>重新检测
              </button>
            </div>
            <p id="game-path-hint" :class="pathValid ? 'muted' : 'failed'">
              {{ !pathValid ? '请输入最多 1024 字节且不含控制字符的路径。' : detectedPath
                ? '已检测到客户端。你也可以填写其他安装路径。' : '暂未检测到客户端，可以手动填写安装路径。' }}
            </p>
            <div v-if="gameSettings.paths.length" class="path-notice" data-testid="game-path-conflict">
              <strong>已有任务表使用不同的客户端路径。</strong>
              <ul><li v-for="entry in gameSettings.paths" :key="entry">{{ entry || '空路径' }}</li></ul>
              <p>旧任务表会继续使用各自的路径。选择并保存客户端路径后，此游戏的任务表统一使用所选路径。</p>
              <div class="legacy-paths">
                <button v-for="entry in gameSettings.paths.filter(Boolean)" :key="entry" class="btn outline"
                  type="button" @click="path = entry">{{ entry }}</button>
              </div>
            </div>
            <fieldset v-if="plugin?.canLaunch" class="launch-mode">
              <legend>启动方式</legend>
              <div class="launch-options">
                <label :class="{ chosen: launch }">
                  <input type="radio" name="launch" v-model="launch" :value="true" data-testid="launch-on-demand">
                  <span>自动启动<small>轮到此游戏时自动启动，已打开就直接连接。</small></span>
                </label>
                <label :class="{ chosen: !launch }">
                  <input type="radio" name="launch" v-model="launch" :value="false" data-testid="connect-only">
                  <span>仅连接已打开的游戏<small>游戏未开时记录失败，继续下一款。</small></span>
                </label>
              </div>
              <p v-if="launch" class="launch-tip">{{ path.trim() ? '使用客户端已登录的账号。遇到系统授权、更新或验证时会等待或停止。' : '请先填写客户端路径。' }}</p>
            </fieldset>
            <dl v-else class="connection"><dt>启动方式</dt><dd>仅连接已打开的游戏</dd></dl>
            <p class="window-hint muted">{{ selectedGame.title }}使用简体中文、16:9 窗口。窗口可以被其他应用遮挡，请保持游戏窗口未最小化。</p>
            <footer class="editor-actions">
              <span class="feedback" :class="pathDirty ? 'muted' : 'success'" role="status">
                {{ pathDirty ? '有未保存的更改' : status }}
              </span>
              <button v-if="pathDirty" class="btn outline" type="button" @click="resetSettings">取消</button>
              <button class="btn primary" type="submit" data-testid="game-settings-save"
                :disabled="!pathValid || (launch && !path.trim()) || (!pathDirty && !gameSettings.paths.length)">保存游戏设置</button>
            </footer>
          </fieldset>
        </form>
        <WindowDiagnosis v-if="editor" :key="gameId + path" class="settings-card"
          :game-id="gameId" :disabled="busy || disabled"
          :blocked="activeRun ? '请等待调度结束后再检查。' : pathDirty || !savedPath ? '请先保存客户端路径。' : ''"/>
        <section class="settings-card plugin-controls" aria-label="插件管理">
          <div>
            <h2>插件管理 <small v-if="plugin" class="muted" data-testid="plugin-version">v{{ plugin.version }}</small></h2>
            <details v-if="plugin?.releaseNotes" class="version-notes">
              <summary>本版更新</summary>
              <p>{{ plugin.releaseNotes }}</p>
            </details>
            <p v-if="gameGroups.length" class="muted" data-testid="game-disable-references">
              {{ formatGroups(gameGroups) }}包含此游戏。
            </p>
            <p v-if="scheduledGameGroups.length" class="muted">停用前请关闭{{ formatGroups(scheduledGameGroups) }}的定时。</p>
            <p v-if="activeRun" class="muted">当前有运行或排队任务，请等待结束后再停用。</p>
          </div>
          <button class="btn outline delete-profile" type="button" data-testid="game-disable"
            :disabled="disabled || busy || activeRun || Boolean(scheduledGameGroups.length)" @click="requestDisable">停用插件</button>
        </section>
      </section>
    </template>

    <dialog ref="dialog" :class="{ 'wide-dialog': pending?.profile || presetsOpen }"
      aria-labelledby="plugin-confirm-heading" @cancel.prevent="!busy && closeDialog()">
      <template v-if="pending">
        <h2 id="plugin-confirm-heading">{{ pending.heading }}</h2>
        <p>{{ pending.message }}</p>
        <template v-if="pending.profile">
          <p>请核对任务和参数。操作类任务可向游戏发送输入，可能领取奖励、进入战斗或消耗游戏资源。</p>
          <RunPlan :items="[profileItem(pending.profile)]" :plugins="plugins"/>
        </template>
        <p v-if="requestError" class="failed" role="alert">{{ requestError }}</p>
        <footer class="confirm-actions">
          <button class="btn secondary" type="button" :disabled="busy" autofocus @click="closeDialog">返回</button>
          <button class="btn" :class="pending.danger ? 'confirm-danger' : 'primary'" type="button"
            data-testid="profile-confirm" :disabled="busy || disabled" @click="pending.action">{{ pending.label }}</button>
        </footer>
      </template>
      <template v-else-if="presetsOpen">
        <h2 id="plugin-confirm-heading">{{ selectedGame.title }}任务表预设</h2>
        <div class="preset-options" role="group" aria-label="选择预设">
          <button v-for="entry in presets" :key="entry.id" class="btn outline" type="button"
            :data-testid="'preset-' + entry.id" :aria-pressed="preset.id === entry.id"
            @click="selectPreset(entry.id)">{{ entry.name }}</button>
        </div>
        <ol class="preset-tasks">
          <li v-for="(task,index) in presetTasks" :key="index">{{ task.name }}</li>
        </ol>
        <dl class="preset-notes">
          <dt>起始页面</dt><dd>{{ preset.page }}</dd>
          <dt>操作与消耗</dt><dd>{{ preset.effects }}</dd>
          <dt>注意事项</dt><dd>{{ preset.limits }}</dd>
        </dl>
        <label v-if="preset.review" class="preset-review">
          <input v-model="presetReviewed" type="checkbox" data-testid="preset-review">{{ preset.review }}
        </label>
        <footer class="confirm-actions">
          <button class="btn secondary" type="button" @click="closeDialog">返回</button>
          <button class="btn primary" type="button" data-testid="preset-copy"
            :disabled="Boolean(preset.review && !presetReviewed) || presetTasks.length !== preset.tasks.length"
            @click="copyPreset"><Copy :size="16"/>复制为草稿</button>
        </footer>
      </template>
    </dialog>
  </section>
</template>

<style scoped>
.plugin-page { --plugin-accent: #4d51c8; container-type: inline-size; padding-top: 18px; }
.plugin-page .primary { background: var(--plugin-accent); box-shadow: 0 3px 9px #4d51c82e; }
.plugin-page .primary:hover:not(:disabled) { background: #4146bb; }
.operation-error { margin: 0 0 12px; overflow-wrap: anywhere; }
.detail-hero {
  position: relative; isolation: isolate; overflow: hidden; display: grid; gap: 11px; align-content: center;
  min-height: 124px; padding: 18px 24px; border-radius: 15px;
  background: linear-gradient(100deg, #f1f3ff, #e1e3fa);
}
.detail-hero img { position: absolute; inset: 0 0 0 auto; width: 49%; height: 100%; object-fit: cover; object-position: center 44%; z-index: -2; }
.detail-hero.has-art::after {
  position: absolute; inset: 0; z-index: -1; content: '';
  background: linear-gradient(100deg, #f1f3ff 0%, #e7e7fb 53%, #e3e5f7ee 58%, #e3e5f700 67%);
}
.detail-hero h1 { color: #19243d; font-size: 29px; width: fit-content; }
.back-link { width: fit-content; gap: 4px; font-size: 12px; color: #465577; min-height: 23px; }
.back-link:hover { color: var(--plugin-accent); }
.workspace > footer { position: sticky; z-index: 2; bottom: 0; background: white; padding: 12px 0; }
.update-plugin { display: flex; align-items: center; justify-content: space-between; gap: 14px; padding: 10px 14px; margin: 0 0 14px; border-radius: 10px; background: #f4f6ff; color: #465577; font-size: 13px; }
.update-plugin button, .detail-tabs button { flex-shrink: 0; }
.live-dot { background: #00ab84; width: 7px; height: 7px; border-radius: 50%; }
.detail-tabs { display: flex; flex-wrap: wrap; gap: 22px; border-bottom: 1px solid var(--line); margin-bottom: 16px; }
.detail-tabs button {
  gap: 7px; min-height: 48px; padding: 0 2px; border-bottom: 2px solid transparent;
  color: #4e5e7a; font-size: 14px; font-weight: 600;
}
.detail-tabs button[aria-current] { color: var(--plugin-accent); border-bottom-color: var(--plugin-accent); }
.profile-list { display: flex; gap: 7px; flex-wrap: wrap; align-items: center; padding: 0; margin: 0 0 10px; list-style: none; }
.profile-tab {
  display: flex; align-items: center; gap: 1px; max-width: 100%; border: 1px solid transparent;
  background: #f0f2f7; border-radius: 8px; color: #384867; font-size: 13px;
  transition: background-color .16s, border-color .16s, opacity .16s;
}
.profile-tab[data-active=true] { color: var(--plugin-accent); background: #edf0ff; border-color: #d7dcff; }
.profile-tab[data-dragged=true] { opacity: .5; }
.profile-tab[data-drop-target=true] { border-color: var(--plugin-accent); }
.profile-tab.profile-order-move { transition: transform .16s; }
.profile-option { font-weight: 600; min-height: 32px; padding: 4px 8px 4px 0; min-width: 0; text-align: left; overflow-wrap: anywhere; }
.profile-grip { margin-left: 2px; min-height: 29px; cursor: grab; color: #68789a; }
.profile-grip:active { cursor: grabbing; }
.profile-grip:disabled { cursor: default; }
.profile-tools { display: flex; gap: 2px; }
.new-label { padding: 6px 8px; }
.text-button { height: 32px; padding-inline: 7px; color: var(--plugin-accent); }
.text-button:hover:not(:disabled) { background: #edf0ff; }
fieldset { min-width: 0; border: 0; padding: 0; margin: 0; }
.profile-name-line { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; margin-bottom: 10px; }
.profile-name { width: min(100%, 270px); }
.profile-name input, .path-input input {
  display: block; width: 100%; height: 36px; padding: 0 10px; border: 1px solid var(--line);
  border-radius: 8px; background: #fff; color: var(--white);
}
.profile-name input[aria-invalid=true], .path-input input[aria-invalid=true] { border-color: #d45c63; }
.visually-hidden { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
.task-placeholder { margin: 0; padding: 18px 15px; border: 1px dashed var(--line); border-radius: 10px; line-height: 1.6; }
.editor-actions {
  display: flex; align-items: center; flex-wrap: wrap; justify-content: flex-end; gap: 8px;
  border-top: 1px solid var(--line); margin-top: 12px; padding: 12px 0 0;
}
.editor-actions .btn { white-space: nowrap; }
.feedback { margin-right: auto; font-size: 12px; }
.references { overflow-wrap: anywhere; line-height: 1.6; margin-bottom: 0; }
.game-settings { display: grid; gap: 12px; width: min(100%, 760px); }
.settings-card { padding: 17px 18px; border: 1px solid var(--line); border-radius: 12px; background: #fff; }
.settings-card h2 { font-size: 15px; }
.path-line { display: flex; align-items: end; flex-wrap: wrap; gap: 8px; margin-top: 14px; }
.path-input { display: grid; flex: 1 1 245px; min-width: 0; font-size: 13px; font-weight: 600; gap: 6px; }
.path-input input { font-weight: 400; }
.settings-card p, .path-notice li { line-height: 1.6; overflow-wrap: anywhere; }
.path-notice { margin-top: 10px; padding: 12px; background: #fff6e7; border: 1px solid #f2d9a7; border-radius: 9px; color: #634118; }
.path-notice ul { margin: 6px 0; padding-left: 21px; }
.path-notice p { margin: 5px 0; }
.legacy-paths { display: flex; flex-wrap: wrap; gap: 6px; }
.legacy-paths .btn { min-width: 0; max-width: 100%; height: auto; min-height: 31px; overflow-wrap: anywhere; text-align: left; }
.connection { margin: 14px 0 4px; display: flex; gap: 12px; font-size: 13px; }
.connection dt { font-weight: 600; }
.connection dd { margin: 0; }
fieldset.launch-mode { margin: 18px 0 10px; font-size: 13px; }
.launch-mode legend { padding: 0 0 8px; font-weight: 600; }
.launch-options { display: grid; grid-template-columns: repeat(auto-fit,minmax(245px,1fr)); gap: 10px; }
.launch-options label { display: flex; gap: 9px; align-items: baseline; padding: 12px; border: 1px solid var(--line); border-radius: 11px; font-weight: 600; cursor: pointer; }
.launch-options label.chosen { background: #f3f5ff; border-color: #acb5fa; color: var(--plugin-accent); }
.launch-options input { margin: 0; accent-color: var(--plugin-accent); }
.launch-options small { display: block; color: var(--muted); margin-top: 4px; font-size: 12px; font-weight: 400; }
.launch-tip { color: var(--muted); }
.window-hint { margin: 6px 0; }
.plugin-controls { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
.plugin-controls .btn { white-space: nowrap; }
.plugin-controls p { margin: 5px 0 0; }
.delete-profile:not(:disabled) { color: #a6293c; }
dialog { width: min(440px, calc(100vw - 36px)); max-height: calc(100vh - 36px); overflow-y: auto; }
dialog.wide-dialog { width: min(640px, calc(100vw - 36px)); }
dialog p { overflow-wrap: anywhere; line-height: 1.65; }
.confirm-actions { display: flex; justify-content: flex-end; flex-wrap: wrap; gap: 8px; margin-top: 16px; }
.confirm-danger { color: white; background: #bf3041; }
.confirm-danger:hover:not(:disabled) { background: #a32535; }
.version-notes { font-size: 13px; margin: 7px 12px 0 0; }
.version-notes summary { color: var(--plugin-accent); cursor: pointer; }
.preset-options { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 12px; }
.preset-options button[aria-pressed=true] { background: #edf0ff; color: var(--plugin-accent); border-color: #d3d9ff; }
.preset-tasks { margin-block: 12px; padding-inline-start: 20px; line-height: 1.7; }
.preset-notes { display: grid; grid-template-columns: max-content 1fr; gap: 7px 12px; font-size: 13px; line-height: 1.6; }
.preset-notes dt { font-weight: 600; }
.preset-notes dd { margin: 0; }
.preset-review { display: flex; align-items: center; gap: 7px; padding: 8px; border-radius: 7px; background: #f1f2ff; font-size: 13px; }
.preset-review input { accent-color: var(--plugin-accent); }
@container (max-width: 450px) {
  .detail-hero { min-height: 108px; padding-inline: 15px; }
  .detail-tabs { gap: 15px; }
  .profile-name { flex: 1 1 160px; }
}
</style>
