<script setup lang="ts">
import { computed, nextTick, onErrorCaptured, ref, shallowRef, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { ChevronLeft, LoaderCircle } from '@lucide/vue'
import { coverFor, type GameSettings, type Item, type Run, type Group, type Plugin, type Profile } from './model'
import type { FeedEntry } from './useScheduler'
import type { DetailHandle, DetailProps, GameApi, GameBackends } from './game-plugins/sdk/types'
import { installedUI, uiError } from './pluginRuntime'
import GameCatalog from './plugins/GameCatalog.vue'
import GenericSettings, { validGenericConfig } from './plugins/GenericSettings.vue'
import StandardDetail from './game-plugins/sdk/StandardDetail.vue'

const props = defineProps<{
  plugins: Plugin[]
  reloadNeeded: boolean
  profiles: Profile[]
  groups: Group[]
  settings: GameSettings[]
  loading: boolean
  checking: boolean
  loadingArtwork: Set<string>
  updatingPlugin: string
  error: string
  disabled: boolean
  activeRun?: boolean
  active?: Run
  feed: FeedEntry[]
  startResident: (item: Item) => Promise<boolean>
  saveWorkspace: (params: Record<string, unknown>) => Promise<boolean>
  installGame: (id: string) => Promise<boolean | undefined>
  disableGame: (id: string) => Promise<boolean>
  savePath: (id: string, path: string, confirmedGroups: string[], launchOnDemand: boolean, backends?: GameBackends) => Promise<boolean>
  orderProfiles: (id: string, ids: string[]) => Promise<boolean>
  saveProfile: (profile: Profile, confirmedGroups: string[]) => Promise<Profile | undefined>
  deleteProfile: (id: string) => Promise<boolean>
}>()
const emit = defineEmits<{ stop: [id: string]; refresh: [cached?: boolean]; runProfile: [profile: Profile] }>()

const gameId = ref('')
const selected = computed(() => props.plugins.find(entry => entry.gameId === gameId.value))
const settings = computed(() => props.settings.find(entry => entry.gameId === gameId.value))
const cover = computed(() => coverFor(gameId.value))
const installed = computed(() => props.plugins.filter(p => p.tasks.length && props.settings.some(s => s.gameId === p.gameId)).map(p => p.gameId))
const onlyInstalled = ref(false)
const icons = ref(false)
const busy = ref(false)
const dirty = ref(false)
const requestError = ref('')
const renderError = ref('')
const confirmDisable = ref(false)
const enabledSchedules = computed(() => context.value?.groups.filter(group => group.enabled).map(group => group.name) ?? [])
const session = ref(0)
const detail = shallowRef<DetailHandle>()
const ui = computed(() => selected.value && installedUI(selected.value))
const failure = computed(() => renderError.value || uiError(gameId.value))
const feed = computed(() => props.feed.find(row => row.id === gameId.value && row.installedVersion))
const update = computed(() => {
  const entry = feed.value
  if (!entry?.installedVersion) return
  const order = entry.version.localeCompare(entry.installedVersion, 'en', {numeric: true})
  if (order > 0 || (order === 0 && entry.uiSha256 && entry.uiSha256 !== selected.value?.uiSha256)) return entry
})

function hasDraft(id = gameId.value) { return id === gameId.value && dirty.value }
function isEditing(id: string) { return id === gameId.value }

function openGame(id: string) {
  if (id && props.updatingPlugin === id) return
  session.value++
  confirmDisable.value = false
  dirty.value = false
  requestError.value = ''
  renderError.value = ''
  gameId.value = installed.value.includes(id) ? id : ''
}
function leave(action: () => void) {
  if (busy.value) return
  if (detail.value?.leave) detail.value.leave(action)
  else action()
}
function navigate(id: string, target: 'create' | 'locate', profileId?: string) {
  if (id && props.updatingPlugin === id) return
  const show = async () => {
    if (gameId.value !== id) openGame(id)
    if (!gameId.value) { onlyInstalled.value = false; return }
    await nextTick()
    if (target === 'create') detail.value?.createTable?.()
    else detail.value?.locate?.(profileId)
  }
  if (gameId.value !== id) leave(show)
  else void show()
}
function locate(id: string, profileId?: string) { navigate(id, 'locate', profileId) }
function createTable(id: string) { navigate(id, 'create') }
defineExpose({ locate, createTable, hasDraft, isEditing })

async function installGame(id: string) {
  if (busy.value || props.disabled || hasDraft(id)) return
  busy.value = true
  requestError.value = ''
  try {
    const result = await props.installGame(id)
    if (result === false) requestError.value = props.error || '安装插件失败，请重试。'
    if (result) renderError.value = ''
  } catch (error) { requestError.value = String(error) }
  finally { busy.value = false }
}

// Scope all storage and run requests to the mounted installation. A component
// left over from a navigation or upgrade must not write into a different game.
const api = computed<GameApi>(() => {
  const generation = session.value
  const id = gameId.value
  const digest = selected.value?.uiSha256
  const version = selected.value?.version
  function current() {
    if (!id || generation !== session.value || gameId.value !== id || !settings.value || selected.value?.uiSha256 !== digest || selected.value?.version !== version) throw Error('游戏详情已切换，请重新打开。')
  }
  function existing(profileId: string) {
    current()
    const profile = props.profiles.find(p => p.id === profileId && p.gameId === id)
    if (!profile) throw Error('任务表不存在或属于其他插件。')
    return profile
  }
  return {
    dirty(value) { if (generation === session.value && gameId.value === id) dirty.value = value },
    refresh() { current(); emit('refresh', true) },
    diagnose() { current(); return invoke('diagnose_game', {gameId: id}) },
    savePath(path, groups, launch, backends) { current(); return props.savePath(id, path, groups, launch, backends) },
    saveWorkspace(params) { current(); return props.saveWorkspace({...params, gameId:id}) },
    orderProfiles(ids) { current(); return props.orderProfiles(id, ids) },
    saveProfile(profile, groups) {
      current()
      if (profile.id) existing(profile.id)
      return props.saveProfile({...profile, gameId: id}, groups)
    },
    deleteProfile(profileId) { return props.deleteProfile(existing(profileId).id) },
    runProfile(profile) { emit('runProfile', existing(profile.id)) },
    startResident(item) { current(); return props.startResident({...item, gameId:id}) },
    stopResident() {
      current()
      const active = props.active
      if (active?.group.id.startsWith('resident:') && active.group.items[0]?.gameId === id) emit('stop', active.id)
    },
    async disableGame() {
      current()
      if (!await props.disableGame(id)) return false
      if (gameId.value === id) openGame('')
      return true
    },
  }
})
const context = computed<DetailProps | undefined>(() => {
  const plugin = selected.value
  if (!plugin || !settings.value) return
  const id = plugin.gameId
  return {
    plugin, settings: settings.value, api: api.value,
    profiles: props.profiles.filter(p => p.gameId === id),
    groups: props.groups.filter(g => g.items.some(i => i.gameId === id))
      .map(g => ({...g, items: g.items.filter(i => i.gameId === id)})),
    disabled: busy.value || props.disabled, error: props.error, loading: props.loading,
    activeRun: !!props.activeRun,
    active: props.active?.group.id.startsWith('resident:') && props.active.group.items[0]?.gameId === id ? props.active : undefined,
  }
})
watch([() => selected.value?.uiSha256, () => selected.value?.version], () => {
  session.value++
  renderError.value = ''
  confirmDisable.value = false
  dirty.value = false
}, { flush: 'sync' })
const unavailable = computed(() => failure.value || (!ui.value && update.value?.uiSha256 && !dirty.value))
async function disableUnavailable() {
  if (enabledSchedules.value.length || props.activeRun || props.disabled || busy.value) return
  if (!confirmDisable.value) { confirmDisable.value = true; return }
  if (!await api.value.disableGame()) requestError.value = props.error || '停用插件失败。'
}
onErrorCaptured(error => {
  if (!gameId.value || !ui.value) return
  renderError.value = '插件界面发生错误。' + String(error)
  dirty.value = false
  return false
})
</script>

<template>
  <section class="plugin-page" data-testid="plugin-catalog">
    <p v-if="requestError || (!gameId && error)" class="failed operation-error" role="alert">{{ requestError || error }}</p>
    <GameCatalog v-if="!context" :plugins="plugins" :installed="installed" :busy="busy || disabled" :installing="busy"
      :checking="checking" :loading-artwork="loadingArtwork" :updating-plugin="updatingPlugin" :feed="props.feed"
      :active-run="activeRun" :loading="loading" :reload-needed="reloadNeeded" @reload="emit('refresh')"
      v-model:only-installed="onlyInstalled" v-model:icons="icons" @open="openGame" @install="installGame"/>
    <template v-else>
      <header class="detail-hero" :class="{ 'has-art': cover }">
        <img v-if="cover" :src="cover" alt="" draggable="false">
        <button class="back-link" type="button" data-testid="game-center-back" :disabled="busy || disabled"
          @click="leave(() => openGame(''))"><ChevronLeft :size="15"/>游戏中心</button>
        <h1>{{ context.plugin.name }}</h1>
      </header>
      <div v-if="update || failure" class="update-plugin">
        <span v-if="failure" class="failed" role="alert">{{ failure }}</span>
        <span v-else-if="update">新版 v{{ update.version }} · {{ update.notes }}</span>
        <button v-if="feed" class="btn outline" type="button" :disabled="busy || disabled || activeRun || dirty"
          @click="installGame(gameId)"><LoaderCircle v-if="busy" class="spin"/>{{ busy ? '正在安装' : failure ? '修复插件' : '更新插件' }}</button>
      </div>
      <div v-if="unavailable" class="update-plugin">
        <span v-if="activeRun">请在调度结束后停用插件。</span>
        <span v-else-if="enabledSchedules.length">停用前请关闭「{{ enabledSchedules.join('」「') }}」的定时。</span>
        <span v-else-if="confirmDisable">停用后将保留配置和任务表，引用此插件的调度需重新安装后才能运行。</span>
        <span v-else>{{ failure ? '可修复或停用此插件。' : '请更新插件以加载专属界面。已有任务表和定时安排会保留。' }}</span>
        <button v-if="confirmDisable" type="button" class="btn outline" @click="confirmDisable = false">取消</button>
        <button type="button" class="btn outline" :disabled="busy || disabled || activeRun || !!enabledSchedules.length"
          @click="disableUnavailable">{{ confirmDisable ? '确认停用' : '停用插件' }}</button>
      </div>
      <template v-else>
        <component v-if="ui" :is="ui.detail" :key="gameId + context.plugin.version + context.plugin.uiSha256" ref="detail" v-bind="context"/>
        <StandardDetail v-else ref="detail" :key="gameId" v-bind="context" :editor="GenericSettings" :validate="validGenericConfig" :presets="[]"/>
      </template>
    </template>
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
.update-plugin { display: flex; align-items: center; justify-content: space-between; gap: 14px; padding: 10px 14px; margin: 0 0 14px; border-radius: 10px; background: #f4f6ff; color: #465577; font-size: 13px; }
.update-plugin { margin-top: 12px; }
.update-plugin button { flex-shrink: 0; }
@container (max-width: 450px) {
  .detail-hero { min-height: 108px; padding-inline: 15px; }
}
</style>
