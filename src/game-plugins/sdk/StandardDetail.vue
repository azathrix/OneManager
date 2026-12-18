<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch, type Component } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { BookOpen, Check, Copy, Download, GripVertical, LayoutTemplate, LoaderCircle, Monitor, Play, Plus, RotateCw, SlidersHorizontal, Square, Trash2 } from '@lucide/vue'
import type { DependencyStatus, Group, Item, Plugin, PluginTask, Profile } from '../../model'
import WindowDiagnosis from '../../plugins/WindowDiagnosis.vue'
import SchemaField, { isRecord, schemaDefaults, schemaValid } from '../../plugins/SchemaField.vue'
import { taskDefaults } from '../../plugins/GenericSettings.vue'
import { moveTo, useSortable } from '../../plugins/sortable'
import Plan from './Plan.vue'
import type { DetailProps, PluginUI, TablePreset } from './types'

const props = defineProps<DetailProps & {
  editor: Component
  validate: (config: Profile['config'], plugin: Plugin) => boolean
  presets: TablePreset[]
  defaults?: (task: PluginTask) => Record<string, unknown>
  settingsHint?: string
  extraDirty?: boolean
  ui?: Pick<PluginUI, 'parameters' | 'canLaunch'>
}>()

const gameGroups = computed(() => props.groups.filter(group => group.items.some(item => item.gameId === props.plugin.gameId)))
const scheduledGameGroups = computed(() => gameGroups.value.filter(group => group.enabled))
const detectedPath = computed(() => {
  const path = props.plugin.defaultConfig.gamePath
  return typeof path === 'string' ? path : ''
})
const profiles = computed(() => {
  const positions = new Map(props.settings.profileOrder.map((id, index) => [id, index]))
  return props.profiles.filter(profile => profile.gameId === props.plugin.gameId)
    .sort((a, b) => (positions.get(a.id) ?? Infinity) - (positions.get(b.id) ?? Infinity))
})
type DetailTab = 'tasks' | 'settings' | 'plugin'
const tab = ref<DetailTab>('tasks')
const draft = ref<Profile>()
const original = ref<Profile>()
const editorKey = ref(0)
const storedProfile = computed(() => profiles.value.find(profile => profile.id === draft.value?.id))
const dirty = computed(() => JSON.stringify(draft.value) !== JSON.stringify(original.value))
const savedPath = computed(() => props.settings.gamePath)
const savedLaunch = computed(() => props.settings.launchOnDemand)
const path = ref(savedPath.value)
const launch = ref(savedLaunch.value)

// 采集与输入方式由插件 capabilities 声明可选项；空值表示跟随插件推荐。
const captureLabels: Record<string, string> = {
  wgc: 'Windows 图形捕获（WGC）', print_window: 'PrintWindow 窗口截图', dxgi: 'DXGI 桌面复制', virtual: '虚拟画面（测试）',
}
const inputLabels: Record<string, string> = {
  window_message: '后台窗口消息', foreground_send_input: '前台模拟输入（SendInput）', virtual: '虚拟输入（测试）',
}
const captureOptions = computed(() => props.plugin.capabilities?.capture ?? [])
const inputOptions = computed(() => props.plugin.capabilities?.input ?? [])
const hasBackends = computed(() => captureOptions.value.length > 0 || inputOptions.value.length > 0)
const savedCapture = computed(() => props.settings.captureBackend ?? '')
const savedInput = computed(() => props.settings.inputBackend ?? '')
const capture = ref(savedCapture.value)
const input = ref(savedInput.value)
const effectiveInput = computed(() => input.value || props.plugin.capabilities?.recommendedInput || inputOptions.value[0] || '')
function recommended(value: string | undefined, labels: Record<string, string>) {
  return value ? `插件推荐（${labels[value] ?? value}）` : '插件推荐'
}
const pathDirty = computed(() => path.value !== savedPath.value || launch.value !== savedLaunch.value ||
  capture.value !== savedCapture.value || input.value !== savedInput.value)

// 插件设置保存在 plugin_workspaces，与其他工作区字段合并。
const settingsTabs = computed(() => {
  const schema = props.plugin.settingsSchema
  if (!schema) return []
  const tabs = [...(schema.tabs ?? [])].filter(entry => entry.fields?.length)
  if (schema.fields?.length) tabs.unshift({ id: '', label: '常规', fields: schema.fields })
  return tabs
})
const pluginTab = ref(settingsTabs.value[0]?.id ?? '')
const currentSettingsTab = computed(() => settingsTabs.value.find(entry => entry.id === pluginTab.value) ?? settingsTabs.value[0])
const savedWorkspace = computed(() => isRecord(props.settings.workspace) ? props.settings.workspace : {})
function workspaceValues() {
  return JSON.parse(JSON.stringify({ ...schemaDefaults(settingsTabs.value.flatMap(entry => entry.fields)), ...savedWorkspace.value }))
}
const pluginValues = ref<Record<string, unknown>>(workspaceValues())
const pluginBaseline = ref(JSON.stringify(pluginValues.value))
const pluginDirty = computed(() => JSON.stringify(pluginValues.value) !== pluginBaseline.value)
const pluginValid = computed(() => settingsTabs.value.every(entry => schemaValid(entry.fields, pluginValues.value)))
function resetPluginSettings() {
  pluginValues.value = workspaceValues()
  pluginBaseline.value = JSON.stringify(pluginValues.value)
}
watch(() => JSON.stringify(props.settings.workspace ?? null), () => { if (!pluginDirty.value) resetPluginSettings() })
const settingsDirty = computed(() => pathDirty.value || pluginDirty.value)

function resetSettings() {
  path.value = savedPath.value
  launch.value = savedLaunch.value
  capture.value = savedCapture.value
  input.value = savedInput.value
  resetPluginSettings()
}
const pathValid = computed(() => new TextEncoder().encode(path.value.trim()).length <= 1024 && !/\p{Cc}/u.test(path.value))
const busy = ref(false)
const requestError = ref('')
const status = ref('')

watch(savedPath, (value, previous) => {
  if (path.value === previous) path.value = value
})
watch(savedLaunch, (value, previous) => {
  if (launch.value === previous) launch.value = value
})
watch(savedCapture, (value, previous) => {
  if (capture.value === previous) capture.value = value
})
watch(savedInput, (value, previous) => {
  if (input.value === previous) input.value = value
})
watch(() => dirty.value || settingsDirty.value || !!props.extraDirty, changed => props.api.dirty(changed), { immediate: true })

const nameError = computed(() => {
  const name = draft.value?.name.trim() ?? ''
  if (Array.from(name).length > 24) return '任务表名称最多 24 个字符。'
  if (profiles.value.some(entry => entry.id !== draft.value?.id && entry.name === name)) return '已有同名任务表。'
  return ''
})
const valid = computed(() => {
  const profile = draft.value
  return Boolean(profile?.name.trim() && !nameError.value && props.validate(profile.config, props.plugin))
})
const references = computed(() => {
  const id = storedProfile.value?.id
  if (!id) return []
  return gameGroups.value.filter(group => group.items.some(item => item.gameId === props.plugin.gameId &&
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
const presetId = ref('')
const presetReviewed = ref(false)
// 专属界面传入的预设优先，否则使用 manifest 声明的预设。
const presetList = computed<TablePreset[]>(() => props.presets.length ? props.presets : props.plugin.presets ?? [])
const preset = computed(() => presetList.value.find(entry => entry.id === presetId.value) ?? presetList.value[0])
const presetTasks = computed(() => preset.value?.tasks.flatMap(id => props.plugin.tasks.find(task => task.id === id) ?? []) ?? [])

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
  const changedPath = includePath && settingsDirty.value
  const changedExtra = includePath && props.extraDirty
  if (!dirty.value && !changedPath && !changedExtra) {
    action()
    return
  }
  const subject = changedExtra ? '当前游戏' : dirty.value && changedPath ? '任务表和游戏设置' : changedPath ? '游戏设置' : '当前任务表'
  void ask({
    heading: '放弃未保存的更改？',
    message: subject + '有未保存的更改。返回可继续编辑或保存。',
    label: '放弃更改',
    action: () => { closeDialog(); action() },
  })
}

function switchTab(next: DetailTab) {
  tab.value = next
  requestError.value = ''
  status.value = ''
}

function leave(action: () => void) {
  if (!busy.value) leaveDraft(action, true)
}

function locate(profileId?: string) {
  if (busy.value) return
  const target = profiles.value.find(profile => profile.id === profileId)
  if (!target) {
    switchTab('settings')
    return
  }
  if (target.id === draft.value?.id) {
    switchTab('tasks')
    return
  }
  leaveDraft(() => {
    edit(target)
    switchTab('tasks')
  })
}

function createTable(onDiscard?: () => void) {
  leave(() => {
    onDiscard?.()
    resetSettings()
    switchTab('tasks')
    makeDraft('', [])
  })
}

edit(profiles.value[0])
defineExpose({ locate, createTable, leave })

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

function selectProfile(profile: Profile) {
  if (profile.id !== draft.value?.id) leaveDraft(() => edit(profile))
}

function makeDraft(name: string, tasks: { id: string; taskId: string; params: Record<string, unknown> }[]) {
  const { gameId, taskId } = props.plugin
  edit({ id: '', gameId, name, taskId, config: { gamePath: savedPath.value, tasks } })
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
  const source = preset.value
  if (!source || (source.review && !presetReviewed.value)) return
  if (presetTasks.value.length !== source.tasks.length) return
  const name = availableName(source.name)
  const tasks = presetTasks.value.map((task, index) => ({
    id: task.id + '-' + index, taskId: task.id, params: { ...taskDefaults(task), ...props.defaults?.(task), ...source.options?.[task.id] },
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
    if (!await props.api.orderProfiles(order)) return false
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
    const saved = await props.api.saveProfile(profile, confirmedGroups)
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
  if (!draft.value || !valid.value || !dirty.value || props.extraDirty || busy.value || props.disabled) return
  const profile = cloneProfile(draft.value)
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
      if (!await props.api.deleteProfile(profile.id)) return false
      edit(profiles.value.find(entry => entry.id !== profile.id))
      closeDialog()
      status.value = '任务表已删除'
      return true
    }),
  })
}

function persistPath(value: string, groups: string[]) {
  return perform('保存游戏设置失败，请重试。', async () => {
    const backends = hasBackends.value ? { captureBackend: capture.value || null, inputBackend: input.value || null } : undefined
    if (!await props.api.savePath(value, groups, launch.value, backends)) return false
    path.value = value
    if (draft.value) draft.value.config.gamePath = value
    if (original.value) original.value.config.gamePath = value
    closeDialog()
    status.value = '游戏设置已保存'
    return true
  })
}

function requestPathSave() {
  const value = path.value.trim()
  if (!pathValid.value || (launch.value && !value) || busy.value || props.disabled) return
  const groups = scheduledGameGroups.value
  const conflict = Boolean(props.settings.paths.length)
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

function savePluginSettings() {
  if (!pluginDirty.value || !pluginValid.value || busy.value || props.disabled) return
  return perform('保存插件设置失败，请重试。', async () => {
    const expected = props.settings.workspace ?? null
    const workspace = { ...savedWorkspace.value, ...pluginValues.value }
    if (!await props.api.saveWorkspace({ expected, workspace, changes: [], confirmedGroups: [] })) return false
    pluginValues.value = JSON.parse(JSON.stringify(workspace))
    pluginBaseline.value = JSON.stringify(pluginValues.value)
    status.value = '插件设置已保存'
    return true
  })
}

// 常驻任务不入任务表，参数只用于本次启动。
const residentTasks = computed(() => props.plugin.tasks.filter(task => task.resident))
const residentParams = ref<Record<string, Record<string, unknown>>>({})
function residentValues(task: PluginTask) {
  return residentParams.value[task.id] ?? JSON.parse(JSON.stringify(taskDefaults(task) ?? {}))
}
const residentBlocked = computed(() => props.active ? '' : props.activeRun ? '请等待调度结束后再开启。'
  : pathDirty.value || !savedPath.value ? '请先保存客户端路径。' : '')

// 插件运行依赖检查与下载（按 id + sha256 共享缓存）。
const hasDependencies = computed(() => Boolean(props.plugin.dependencies?.length))
const depStatuses = ref<DependencyStatus[]>([])
const depLoading = ref(false)
const depDownloading = ref<string | null>(null)
const depError = ref('')
const missingDeps = computed(() => depStatuses.value.filter(dep => !dep.ready))

function formatDepBytes(bytes: number) {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B'
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
}

async function loadDependencies() {
  if (!hasDependencies.value) {
    depStatuses.value = []
    return
  }
  depLoading.value = true
  depError.value = ''
  try {
    depStatuses.value = await invoke<DependencyStatus[]>('list_plugin_dependencies', { gameId: props.plugin.gameId })
  } catch (error) {
    depError.value = `读取运行依赖状态失败：${String(error)}`
  } finally {
    depLoading.value = false
  }
}

async function downloadDependencies(depId?: string) {
  if (depDownloading.value) return
  depDownloading.value = depId ?? '__all__'
  depError.value = ''
  try {
    depStatuses.value = await invoke<DependencyStatus[]>('download_plugin_dependencies', {
      gameId: props.plugin.gameId,
      depId: depId ?? null,
    })
  } catch (error) {
    depError.value = `下载运行依赖失败：${String(error)}`
  } finally {
    depDownloading.value = null
  }
}

watch(() => [props.plugin.gameId, props.plugin.version, tab.value] as const, ([, , currentTab]) => {
  if (hasDependencies.value && currentTab === 'settings') void loadDependencies()
})
onMounted(() => {
  if (hasDependencies.value) void loadDependencies()
})
function requestResident(task: PluginTask) {
  const params = residentValues(task)
  if (residentBlocked.value || props.active || (task.paramsSchema && !schemaValid(task.paramsSchema, params))) return
  const item: Item = {
    gameId: props.plugin.gameId, taskId: props.plugin.taskId,
    config: { gamePath: savedPath.value, resident: true, tasks: [{ id: 'resident', taskId: task.id, params }] },
  }
  void ask({
    heading: `开启${task.name}？`,
    message: [task.effects, '将作用于已打开的游戏。可在这里或控制台停止，调度开始时自动停止。'].filter(Boolean).join(' '),
    label: '确认开启',
    action: () => perform('启动常驻辅助失败。', async () => {
      if (!await props.api.startResident(item)) return false
      closeDialog()
      status.value = '常驻辅助已开启'
      return true
    }),
  })
}

function requestDisable() {
  if (scheduledGameGroups.value.length || props.activeRun) return
  void ask({
    heading: `停用${props.plugin.name}插件？`,
    message: [
      gameGroups.value.length ? `${formatGroups(gameGroups.value)}包含此游戏，重新安装插件后才可继续使用。` : '',
      '已保存的任务表会保留。',
      dirty.value || settingsDirty.value || props.extraDirty ? '停用会放弃未保存的更改。' : '',
    ].join(''),
    label: '确认停用',
    danger: true,
    action: () => perform('停用插件失败，请重试。', async () => {
      if (!await props.api.disableGame()) return false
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
  <section class="standard-detail">
    <p v-if="(requestError || error) && !pending && !presetsOpen" class="failed operation-error" role="alert">{{ requestError || error }}</p>
    <nav class="detail-tabs" aria-label="游戏详情">
      <button type="button" data-testid="game-tasks-tab" :aria-current="tab === 'tasks' ? 'page' : undefined"
        :disabled="busy" @click="switchTab('tasks')"><BookOpen :size="16"/>任务表</button>
      <button type="button" data-testid="game-settings-tab" :aria-current="tab === 'settings' ? 'page' : undefined"
        :disabled="busy" @click="switchTab('settings')"><Monitor :size="16"/>游戏设置</button>
      <button v-if="settingsTabs.length" type="button" data-testid="game-plugin-settings-tab" :aria-current="tab === 'plugin' ? 'page' : undefined"
        :disabled="busy" @click="switchTab('plugin')"><SlidersHorizontal :size="16"/>插件设置</button>
    </nav>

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
          <button class="btn text-button" type="button" data-testid="profile-new"
            :disabled="busy || disabled" @click="newProfile"><Plus :size="16"/>新建</button>
          <button v-if="presetList.length" class="btn text-button" type="button" data-testid="profile-presets"
            :disabled="busy || disabled" @click="openPresets"><LayoutTemplate :size="16"/>预设</button>
        </li>
      </TransitionGroup>

      <form v-if="draft" class="profile-form" @submit.prevent="requestSave">
        <fieldset :disabled="busy || disabled">
          <component :is="editor" :key="editorKey" :plugin="plugin" :defaults="defaults" v-model:config="draft.config">
            <template #heading>
              <div class="profile-name-bar">
                <label class="profile-name">
                  <span class="profile-name-label">任务表名称</span>
                  <input v-model="draft.name" type="text" data-testid="profile-name" placeholder="输入任务表名称，例如：日常任务"
                    :aria-invalid="!!nameError" :aria-describedby="nameError ? 'profile-name-error' : undefined" required>
                </label>
                <div v-if="storedProfile" class="profile-name-ops">
                  <button class="btn text-button" type="button" data-testid="profile-copy"
                    :disabled="dirty" @click="copyProfile"><Copy :size="15"/>复制</button>
                  <button class="btn text-button delete-profile" type="button" data-testid="profile-delete"
                    :disabled="Boolean(references.length)" @click="requestDelete"><Trash2 :size="15"/>删除</button>
                </div>
              </div>
              <small v-if="nameError" id="profile-name-error" class="failed name-error">{{ nameError }}</small>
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
                  :disabled="!valid || pathDirty || extraDirty" :title="pathDirty ? '请先保存或取消启动设置更改' : '只运行本表一次，不改变定时安排'"
                  @click="api.runProfile(storedProfile)"><Play :size="15"/>运行此表</button>
                <button v-if="dirty" class="btn outline" type="button" data-testid="profile-cancel" @click="cancelEdit">取消</button>
                <button class="btn" :class="dirty ? 'primary' : 'outline'" type="submit" data-testid="profile-save" :disabled="!valid || !dirty || extraDirty">
                  <Check :size="16"/>保存任务表
                </button>
              </footer>
            </template>
          </component>
        </fieldset>
      </form>
      <p v-else class="task-placeholder muted">
        {{ presetList.length ? '新建空白任务表，或从预设复制一张，再编排任务和参数。' : '新建空白任务表后可编排任务和参数。' }}
      </p>
    </div>

    <section v-show="tab === 'settings'" class="game-settings" data-testid="game-settings">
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
            <button class="btn outline" type="button" data-testid="game-detect" :disabled="loading" @click="api.refresh()">
              <RotateCw :class="{ spin: loading }"/>重新检测
            </button>
          </div>
          <p id="game-path-hint" :class="pathValid ? 'muted' : 'failed'">
            {{ !pathValid ? '请输入最多 1024 字节且不含控制字符的路径。' : detectedPath
              ? '已检测到客户端。你也可以填写其他安装路径。' : '暂未检测到客户端，可以手动填写安装路径。' }}
          </p>
          <div v-if="settings.paths.length" class="path-notice" data-testid="game-path-conflict">
            <strong>已有任务表使用不同的客户端路径。</strong>
            <ul><li v-for="entry in settings.paths" :key="entry">{{ entry || '空路径' }}</li></ul>
            <p>旧任务表会继续使用各自的路径。选择并保存客户端路径后，此游戏的任务表统一使用所选路径。</p>
            <div class="legacy-paths">
              <button v-for="entry in settings.paths.filter(Boolean)" :key="entry" class="btn outline"
                type="button" @click="path = entry">{{ entry }}</button>
            </div>
          </div>
          <fieldset v-if="plugin.canLaunch" class="launch-mode">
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
          <div v-if="hasBackends" class="backend-line">
            <label v-if="captureOptions.length" class="path-input">采集方式
              <select v-model="capture" data-testid="field-captureBackend">
                <option value="">{{ recommended(plugin.capabilities?.recommendedCapture, captureLabels) }}</option>
                <option v-for="entry in captureOptions" :key="entry" :value="entry">{{ captureLabels[entry] ?? entry }}</option>
              </select>
            </label>
            <label v-if="inputOptions.length" class="path-input">输入方式
              <select v-model="input" data-testid="field-inputBackend">
                <option value="">{{ recommended(plugin.capabilities?.recommendedInput, inputLabels) }}</option>
                <option v-for="entry in inputOptions" :key="entry" :value="entry">{{ inputLabels[entry] ?? entry }}</option>
              </select>
            </label>
          </div>
          <p class="window-hint muted">{{ effectiveInput === 'foreground_send_input'
            ? '前台模拟输入需要游戏窗口保持在最前，运行期间请勿操作鼠标和键盘。'
            : settingsHint ?? '窗口可以被其他应用遮挡，请保持游戏窗口未最小化。' }}</p>
          <footer class="editor-actions">
            <span class="feedback" :class="pathDirty ? 'muted' : 'success'" role="status">
              {{ pathDirty ? '有未保存的更改' : status }}
            </span>
            <button v-if="pathDirty" class="btn outline" type="button" @click="resetSettings">取消</button>
            <button class="btn primary" type="submit" data-testid="game-settings-save"
              :disabled="!pathValid || (launch && !path.trim()) || (!pathDirty && !settings.paths.length)">保存游戏设置</button>
          </footer>
        </fieldset>
      </form>
      <slot name="game-settings"/>
      <section v-if="hasDependencies" class="settings-card dep-card" data-testid="plugin-dependencies" aria-labelledby="plugin-deps-heading">
        <div class="dep-header">
          <div>
            <h2 id="plugin-deps-heading">运行依赖</h2>
            <p class="muted">按标识与 SHA-256 在多插件间共享缓存，不重复下载。</p>
          </div>
          <button v-if="missingDeps.length" class="btn primary" type="button" data-testid="dep-download-all"
            :disabled="busy || disabled || depLoading || Boolean(depDownloading)" @click="downloadDependencies()">
            <LoaderCircle v-if="depDownloading === '__all__'" class="spin" :size="15"/>
            <Download v-else :size="15"/>
            {{ depDownloading === '__all__' ? '正在下载…' : '下载缺失依赖' }}
          </button>
        </div>
        <p v-if="depError" class="failed" role="alert">{{ depError }}</p>
        <p v-if="depLoading && !depStatuses.length" class="muted" role="status">正在检查运行依赖…</p>
        <ul v-else class="dep-list">
          <li v-for="dep in depStatuses" :key="dep.id" class="dep-row" :data-testid="'dep-row-' + dep.id">
            <div class="dep-info">
              <div class="dep-title">
                <strong>{{ dep.id }}</strong>
                <span class="dep-tag">{{ dep.kind }}</span>
                <span class="dep-tag">v{{ dep.version }}</span>
                <span class="dep-tag">{{ formatDepBytes(dep.sizeBytes) }}</span>
                <span class="dep-tag" :class="dep.required ? 'dep-required' : 'dep-optional'">{{ dep.required ? '必需' : '可选' }}</span>
              </div>
              <small v-if="dep.localPath" class="muted dep-path">{{ dep.localPath }}</small>
            </div>
            <div class="dep-actions">
              <span class="dep-state" :class="dep.ready ? 'ready' : 'missing'">{{ dep.ready ? '已就绪' : '未安装' }}</span>
              <button v-if="!dep.ready" class="btn outline" type="button" :data-testid="'dep-download-' + dep.id"
                :disabled="busy || disabled || depLoading || Boolean(depDownloading)" @click="downloadDependencies(dep.id)">
                <LoaderCircle v-if="depDownloading === dep.id" class="spin" :size="14"/>
                <Download v-else :size="14"/>
                {{ depDownloading === dep.id ? '下载中' : '下载' }}
              </button>
            </div>
          </li>
        </ul>
      </section>
      <section v-if="residentTasks.length" class="settings-card resident-card" aria-labelledby="resident-heading" data-testid="resident-entry">
        <h2 id="resident-heading">常驻辅助</h2>
        <p class="muted">在已打开的游戏中持续运行，调度开始前自动停止。</p>
        <article v-for="task in residentTasks" :key="task.id" class="resident-task">
          <div class="resident-head">
            <div>
              <strong>{{ task.name }}</strong>
              <small v-if="task.description" class="muted">{{ task.description }}</small>
            </div>
            <button v-if="active" class="btn stop" type="button" data-testid="resident-stop" @click="api.stopResident()">
              <Square :size="12" fill="currentColor"/>停止辅助
            </button>
            <button v-else class="btn primary" type="button" :data-testid="'resident-start-' + task.id"
              :disabled="busy || disabled || !!residentBlocked || (!!task.paramsSchema && !schemaValid(task.paramsSchema, residentValues(task)))"
              :title="residentBlocked" @click="requestResident(task)"><Play :size="14"/>开启</button>
          </div>
          <SchemaField v-if="task.paramsSchema?.length && !active" :fields="task.paramsSchema" :prefix="'resident.' + task.id"
            :model-value="residentValues(task)" @update:model-value="residentParams = { ...residentParams, [task.id]: $event }"/>
        </article>
        <p v-if="residentBlocked" class="muted">{{ residentBlocked }}</p>
      </section>
      <WindowDiagnosis :key="path" class="settings-card"
        :diagnose="api.diagnose" :disabled="busy || disabled"
        :blocked="activeRun ? '请等待调度结束后再检查。' : pathDirty || !savedPath ? '请先保存客户端路径。' : ''"/>
      <section class="settings-card plugin-controls" aria-label="插件管理">
        <div>
          <h2>插件管理 <small class="muted" data-testid="plugin-version">v{{ plugin.version }}</small></h2>
          <details v-if="plugin.releaseNotes" class="version-notes">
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

    <section v-if="settingsTabs.length" v-show="tab === 'plugin'" class="game-settings" data-testid="plugin-settings">
      <form class="settings-card" @submit.prevent="savePluginSettings">
        <fieldset :disabled="busy || disabled">
          <h2>插件设置</h2>
          <div v-if="settingsTabs.length > 1" class="preset-options" role="tablist" aria-label="插件设置分组">
            <button v-for="entry in settingsTabs" :key="entry.id" class="btn outline" type="button" role="tab"
              :data-testid="'plugin-settings-tab-' + (entry.id || 'general')" :aria-selected="currentSettingsTab === entry"
              :aria-pressed="currentSettingsTab === entry" @click="pluginTab = entry.id">{{ entry.label }}</button>
          </div>
          <SchemaField v-if="currentSettingsTab" :key="currentSettingsTab.id" class="plugin-fields" :fields="currentSettingsTab.fields"
            v-model="pluginValues"/>
          <p v-if="!pluginValid" class="failed" role="status">请修正标记的设置后保存。</p>
          <footer class="editor-actions">
            <span class="feedback" :class="pluginDirty ? 'muted' : 'success'" role="status">
              {{ pluginDirty ? '有未保存的更改' : status }}
            </span>
            <button v-if="pluginDirty" class="btn outline" type="button" @click="resetPluginSettings">取消</button>
            <button class="btn primary" type="submit" data-testid="plugin-settings-save" :disabled="!pluginDirty || !pluginValid">保存插件设置</button>
          </footer>
        </fieldset>
      </form>
    </section>

    <dialog ref="dialog" :class="{ 'wide-dialog': pending?.profile || presetsOpen }"
      aria-labelledby="plugin-confirm-heading" @cancel.prevent="!busy && closeDialog()">
      <template v-if="pending">
        <h2 id="plugin-confirm-heading">{{ pending.heading }}</h2>
        <p>{{ pending.message }}</p>
        <template v-if="pending.profile">
          <p>请核对任务和参数。操作类任务可向游戏发送输入，可能领取奖励、进入战斗或消耗游戏资源。</p>
          <Plan :items="[{ ...pending.profile, profileName: pending.profile.name }]" :plugins="[plugin]" :ui="ui"/>
        </template>
        <p v-if="requestError" class="failed" role="alert">{{ requestError }}</p>
        <footer class="confirm-actions">
          <button class="btn secondary" type="button" :disabled="busy" autofocus @click="closeDialog">返回</button>
          <button class="btn" :class="pending.danger ? 'confirm-danger' : 'primary'" type="button"
            data-testid="profile-confirm" :disabled="busy || disabled" @click="pending.action">{{ pending.label }}</button>
        </footer>
      </template>
      <template v-else-if="presetsOpen && preset">
        <h2 id="plugin-confirm-heading">{{ plugin.name }}任务表预设</h2>
        <div class="preset-options" role="group" aria-label="选择预设">
          <button v-for="entry in presetList" :key="entry.id" class="btn outline" type="button"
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
.standard-detail { --plugin-accent: #4d51c8; container-type: inline-size; }
.standard-detail .primary { background: var(--plugin-accent); box-shadow: 0 3px 9px #4d51c82e; }
.standard-detail .primary:hover:not(:disabled) { background: #4146bb; }
.operation-error { margin: 0 0 12px; overflow-wrap: anywhere; }
.detail-tabs { display: flex; flex-wrap: wrap; gap: 22px; border-bottom: 1px solid var(--line); margin-bottom: 16px; }
.detail-tabs button {
  flex-shrink: 0; gap: 7px; min-height: 48px; padding: 0 2px; border-bottom: 2px solid transparent;
  color: #4e5e7a; font-size: 14px; font-weight: 600;
}
.detail-tabs button[aria-current] { color: var(--plugin-accent); border-bottom-color: var(--plugin-accent); }
.profile-list { display: flex; gap: 7px; flex-wrap: wrap; align-items: center; padding: 0; margin: 0 0 14px; list-style: none; }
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
.text-button { height: 32px; padding-inline: 8px; color: var(--plugin-accent); border-radius: 7px; }
.text-button:hover:not(:disabled) { background: #edf0ff; }
.profile-form {
  padding: 18px 20px; border: 1px solid var(--line); border-radius: 14px;
  background: #fff; box-shadow: var(--shadow);
}
fieldset { min-width: 0; border: 0; padding: 0; margin: 0; }
.profile-name-bar {
  display: flex; gap: 12px; flex-wrap: wrap; align-items: flex-end; justify-content: space-between;
  padding-bottom: 14px; margin-bottom: 14px; border-bottom: 1px solid var(--line);
}
.profile-name { display: grid; gap: 5px; flex: 1 1 220px; max-width: 320px; min-width: 0; }
.profile-name-label { font-size: 12px; font-weight: 600; color: var(--muted); }
.profile-name-ops { display: flex; align-items: center; gap: 4px; flex: none; }
.name-error { display: block; margin: -8px 0 12px; }
.profile-name input, .path-input input {
  display: block; width: 100%; height: 36px; padding: 0 11px; border: 1px solid #d7deec;
  border-radius: 8px; background: #fafbfe; color: var(--white);
  transition: border-color .15s, background-color .15s, box-shadow .15s;
}
.profile-name input:focus, .path-input input:focus {
  border-color: var(--plugin-accent); background: #fff; outline: none;
  box-shadow: 0 0 0 2px color-mix(in srgb, var(--plugin-accent) 18%, transparent);
}
.profile-name input[aria-invalid=true], .path-input input[aria-invalid=true] { border-color: #d45c63; }
.task-placeholder { margin: 0; padding: 22px 18px; border: 1.5px dashed #d7deec; border-radius: 12px; background: #fafbfe; line-height: 1.6; }
.editor-actions {
  display: flex; align-items: center; flex-wrap: wrap; justify-content: flex-end; gap: 8px;
  border-top: 1px solid var(--line); margin-top: 16px; padding: 14px 0 0;
}
.editor-actions .btn { white-space: nowrap; }
.feedback { margin-right: auto; font-size: 12px; }
.references { overflow-wrap: anywhere; line-height: 1.6; margin-bottom: 0; }
.game-settings { display: grid; gap: 12px; width: min(100%, 760px); }
.settings-card { padding: 17px 18px; border: 1px solid var(--line); border-radius: 12px; background: #fff; }
.settings-card h2 { font-size: 15px; }
.dep-header { display: flex; align-items: flex-start; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
.dep-list { list-style: none; margin: 12px 0 0; padding: 0; display: grid; gap: 8px; }
.dep-row { display: flex; align-items: center; justify-content: space-between; gap: 10px; padding: 9px 11px; border: 1px solid var(--line); border-radius: 9px; background: #fafbfe; }
.dep-info { min-width: 0; display: grid; gap: 4px; }
.dep-title { display: flex; align-items: center; flex-wrap: wrap; gap: 6px; font-size: 13px; }
.dep-tag { padding: 1px 7px; border-radius: 999px; background: #eef1f8; color: #4c5a77; font-size: 11px; }
.dep-tag.dep-required { background: #eff1fd; color: var(--plugin-accent); }
.dep-path { font-size: 11px; overflow-wrap: anywhere; user-select: text; }
.dep-actions { display: flex; align-items: center; gap: 8px; flex: none; }
.dep-state { font-size: 12px; font-weight: 600; }
.dep-state.ready { color: #128357; }
.dep-state.missing { color: #9a5b13; }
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
.backend-line { display: flex; flex-wrap: wrap; gap: 10px; margin: 4px 0 8px; }
.backend-line select { height: 36px; padding: 0 8px; border: 1px solid var(--line); border-radius: 8px; background: #fff; font-weight: 400; }
.resident-task { display: grid; gap: 10px; margin-top: 10px; padding: 12px; border: 1px solid var(--line); border-radius: 10px; }
.resident-head { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
.resident-head small { display: block; margin-top: 3px; }
.resident-head .btn { flex: none; }
.plugin-fields { margin-top: 12px; }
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
  .detail-tabs { gap: 15px; }
  .profile-form { padding: 14px; }
  .profile-name { flex: 1 1 160px; max-width: none; }
}
</style>
