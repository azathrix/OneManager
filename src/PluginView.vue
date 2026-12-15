<script setup lang="ts">
import { computed, nextTick, ref, watch, type Component } from 'vue'
import { Check, Copy, Plus, Puzzle, RotateCw, Trash2 } from '@lucide/vue'
import GameIcon from './GameIcon.vue'
import RunPlan from './RunPlan.vue'
import { profileItem, type Group, type Plugin, type Profile } from './model'
import WutheringSettings, { validWutheringConfig } from './plugins/WutheringSettings.vue'

const props = defineProps<{
  plugins: Plugin[]
  profiles: Profile[]
  groups: Group[]
  loading: boolean
  error: string
  disabled: boolean
  saveProfile: (profile: Profile, confirmedGroups: string[]) => Promise<Profile | undefined>
  deleteProfile: (id: string) => Promise<boolean>
}>()
const emit = defineEmits<{ create: [profile: Profile]; refresh: [] }>()

const editors = new Map<string, {
  component: Component
  validate: (config: Profile['config'], plugin: Plugin) => boolean
}>([
  ['wuthering-waves', { component: WutheringSettings, validate: validWutheringConfig }],
])

const gameId = ref('')
const plugin = computed(() => props.plugins.find(entry => entry.gameId === gameId.value) ?? props.plugins[0])
const editor = computed(() => plugin.value && editors.get(plugin.value.gameId))
const profiles = computed(() => props.profiles.filter(profile => profile.gameId === plugin.value?.gameId))
const draft = ref<Profile>()
const original = ref<Profile>()
const activeDraft = computed(() => draft.value?.gameId === plugin.value?.gameId ? draft.value : undefined)
const storedProfile = computed(() => profiles.value.find(profile => profile.id === activeDraft.value?.id))
const dirty = computed(() => JSON.stringify(draft.value) !== JSON.stringify(original.value))
const busy = ref(false)
const requestError = ref('')
const operationError = computed(() => requestError.value && (props.error || requestError.value))

const nameError = computed(() => {
  const profile = activeDraft.value
  if (!profile) return ''
  const name = profile.name.trim()
  if (Array.from(name).length > 24) return '任务表名称最多 24 个字符。'
  if (profiles.value.some(entry => entry.id !== profile.id && entry.name === name)) return '已有同名任务表。'
  return ''
})
const valid = computed(() => {
  const profile = activeDraft.value
  return Boolean(profile && profile.name.trim() && !nameError.value && plugin.value &&
    editor.value?.validate(profile.config, plugin.value))
})
const references = computed(() => {
  const id = storedProfile.value?.id
  return id ? props.groups.filter(group => group.items.some(item => item.profileId === id ||
    Object.values(item.overrides ?? {}).includes(id))) : []
})
const scheduledReferences = computed(() => references.value.filter(group => group.enabled))

function cloneProfile(profile: Profile): Profile {
  return JSON.parse(JSON.stringify(profile))
}

function edit(profile?: Profile) {
  original.value = profile && cloneProfile(profile)
  draft.value = profile && cloneProfile(profile)
  requestError.value = ''
}

watch(profiles, entries => {
  if (!gameId.value && plugin.value) gameId.value = plugin.value.gameId
  if (!draft.value && entries.length) edit(entries[0])
}, { immediate: true })

const dialog = ref<HTMLDialogElement>()
const pending = ref<{
  heading: string
  message: string
  label: string
  danger?: boolean
  profile?: Profile
  action: () => void | Promise<void>
}>()

async function ask(question: NonNullable<typeof pending.value>) {
  pending.value = question
  requestError.value = ''
  await nextTick()
  dialog.value?.showModal()
}

function closeDialog() {
  dialog.value?.close()
  pending.value = undefined
}

function leaveDraft(action: () => void) {
  if (!dirty.value) {
    action()
    return
  }
  void ask({
    heading: '放弃未保存的更改？',
    message: '当前任务表有未保存的更改。返回可继续编辑或保存。',
    label: '放弃更改',
    action: () => { closeDialog(); action() },
  })
}

function selectPlugin(entry: Plugin) {
  if (entry.gameId === plugin.value?.gameId && (!draft.value || entry.gameId === draft.value.gameId)) return
  leaveDraft(() => {
    gameId.value = entry.gameId
    edit(profiles.value[0])
  })
}

function selectProfile(profile: Profile) {
  if (profile.id !== activeDraft.value?.id) leaveDraft(() => edit(profile))
}

function newProfile(entry: Plugin) {
  leaveDraft(() => edit({
    id: '', gameId: entry.gameId, name: '', taskId: entry.taskId, config: entry.defaultConfig,
  }))
}

function copyProfile() {
  const profile = storedProfile.value
  if (!profile || dirty.value) return
  const names = new Set(profiles.value.map(entry => entry.name))
  const characters = Array.from(profile.name)
  let index = 1
  let name: string
  do {
    const suffix = index === 1 ? '（副本）' : `（副本 ${index}）`
    name = characters.slice(0, 24 - suffix.length).join('') + suffix
    index++
  } while (names.has(name))
  edit({ ...profile, id: '', name })
  original.value = undefined
}

function cancelEdit() {
  leaveDraft(() => edit(storedProfile.value ?? profiles.value[0]))
}

async function persist(profile: Profile, confirmedGroups: string[]) {
  busy.value = true
  requestError.value = ''
  try {
    const saved = await props.saveProfile(profile, confirmedGroups)
    if (!saved) {
      requestError.value = '保存任务表失败，请重试。'
      return
    }
    edit(saved)
    closeDialog()
  } catch (error) {
    requestError.value = error instanceof Error ? error.message : '保存任务表失败，请重试。'
  } finally {
    busy.value = false
  }
}

function requestSave() {
  if (!activeDraft.value || !valid.value || busy.value || props.disabled) return
  const profile = cloneProfile(activeDraft.value)
  profile.name = profile.name.trim()
  if (!scheduledReferences.value.length) {
    void persist(profile, [])
    return
  }
  const names = scheduledReferences.value.map(group => `「${group.name}」`).join('、')
  const ids = scheduledReferences.value.map(group => group.id)
  void ask({
    heading: '确认修改定时使用的任务表',
    message: `${names}已启用每日真实定时。保存后，这些分组后续运行会使用新设置。`,
    label: '确认并保存',
    profile,
    action: () => persist(profile, ids),
  })
}

async function remove(profile: Profile) {
  if (references.value.length) {
    requestError.value = '请先解除分组对这张任务表的引用。'
    return
  }
  busy.value = true
  requestError.value = ''
  try {
    if (!await props.deleteProfile(profile.id)) {
      requestError.value = '删除任务表失败，请重试。'
      return
    }
    edit(profiles.value.find(entry => entry.id !== profile.id))
    closeDialog()
  } catch (error) {
    requestError.value = error instanceof Error ? error.message : '删除任务表失败，请重试。'
  } finally {
    busy.value = false
  }
}

function requestDelete() {
  const profile = storedProfile.value
  if (!profile || references.value.length) return
  void ask({
    heading: `删除「${profile.name}」？`,
    message: dirty.value ? '删除任务表时也会放弃当前未保存的更改。' : '删除后需要重新创建此任务表。',
    label: '确认删除',
    danger: true,
    action: () => remove(profile),
  })
}
</script>

<template>
  <section class="plugin-page" data-testid="plugin-catalog">
    <header class="top">
      <h1>游戏插件</h1>
      <button class="btn outline" type="button" :disabled="loading || busy" @click="emit('refresh')">
        <RotateCw :class="{ spin: loading }"/>重新检测
      </button>
    </header>
    <p v-if="error && !operationError" class="failed" role="alert">{{ error }}</p>
    <div v-if="!plugin && !error" class="empty">
      <Puzzle :size="38"/><h2>{{ loading ? '正在读取插件…' : '暂无可用的游戏插件' }}</h2>
    </div>
    <template v-if="plugin">
      <nav class="catalog" aria-label="插件目录">
        <button v-for="entry in plugins" :key="entry.gameId" class="catalog-entry" type="button"
          :aria-current="entry.gameId === plugin.gameId ? 'true' : undefined" :disabled="busy"
          :data-testid="'plugin-' + entry.gameId" @click="selectPlugin(entry)">
          <GameIcon :id="entry.gameId"/><span>{{ entry.name }}</span>
        </button>
      </nav>

      <p class="plugin-overview" v-if="plugin.description">
        <small>v{{ plugin.version }}</small>{{ plugin.description }}
      </p>

      <div class="workspace">
        <section class="card profiles" aria-labelledby="plugin-profiles-heading">
          <header class="flex profile-heading">
            <h2 id="plugin-profiles-heading">任务表</h2>
            <button v-if="editor" class="btn" :class="profiles.length ? 'outline' : 'primary'" type="button" data-testid="profile-new"
              :disabled="disabled || busy" @click="newProfile(plugin)"><Plus/>新建</button>
          </header>
          <ul class="profile-list" data-testid="profile-list">
            <li v-for="profile in profiles" :key="profile.id">
              <button class="profile-option" type="button" data-testid="profile-option" :data-profile-id="profile.id"
                :aria-current="profile.id === activeDraft?.id ? 'true' : undefined" :disabled="busy"
                :title="profile.name" @click="selectProfile(profile)"><span class="truncate">{{ profile.name }}</span></button>
            </li>
            <li v-if="activeDraft && !activeDraft.id" class="profile-option unsaved">
              <span class="truncate" :title="activeDraft.name">{{ activeDraft.name.trim() || '新任务表' }}</span><small>未保存</small>
            </li>
          </ul>
          <p v-if="!profiles.length && !activeDraft" class="muted no-profiles">暂无已保存的任务表</p>
        </section>

        <form v-if="editor && activeDraft" class="card profile-editor" @submit.prevent="requestSave">
          <h2>{{ activeDraft.id ? '任务表设置' : '新任务表' }}</h2>
          <fieldset :disabled="disabled || busy">
            <label class="profile-name">任务表名称
              <input v-model="activeDraft.name" type="text" placeholder="例如，后台画面检查" data-testid="profile-name"
                :aria-invalid="Boolean(nameError)" :aria-describedby="nameError ? 'profile-name-error' : undefined" required>
            </label>
            <small v-if="nameError" id="profile-name-error" class="failed">{{ nameError }}</small>
            <component :is="editor.component" :key="`${plugin.gameId}:${activeDraft.id}`" v-model:config="activeDraft.config" :plugin="plugin" />
          </fieldset>

          <p v-if="references.length" class="muted references" data-testid="profile-references">
            「{{ references.map(group => group.name).join('」、「') }}」正在引用此任务表。解除引用后可删除。
          </p>
          <p v-if="operationError && !pending" class="failed" role="alert">{{ operationError }}</p>
          <footer class="editor-actions">
            <button v-if="storedProfile" class="btn outline" type="button" data-testid="profile-copy"
              :disabled="disabled || busy || dirty" @click="copyProfile"><Copy/>复制</button>
            <button v-if="storedProfile" class="btn outline profile-delete" type="button" data-testid="profile-delete"
              :disabled="disabled || busy || Boolean(references.length)" @click="requestDelete"><Trash2/>删除</button>
            <button v-if="dirty || !activeDraft.id" class="btn outline" type="button" data-testid="profile-cancel"
              :disabled="busy" @click="cancelEdit">取消</button>
            <button class="btn outline create-live" type="button" data-testid="create-live"
              :disabled="disabled || busy || !storedProfile || dirty"
              :title="!storedProfile || dirty ? '请先保存任务表' : undefined"
              @click="storedProfile && emit('create', storedProfile)"><Plus/>创建任务组</button>
            <button class="btn primary" type="submit" data-testid="profile-save"
              :disabled="disabled || busy || !valid || Boolean(storedProfile && !dirty)"><Check/>保存任务表</button>
          </footer>
        </form>
        <div v-else class="card profile-placeholder">
          <p>{{ editor ? '为此游戏创建任务表，设置要执行的任务和顺序。' : '此插件暂未提供配置页。' }}</p>
        </div>
      </div>
    </template>

    <dialog ref="dialog" :class="{ 'scheduled-profile': pending?.profile }"
      aria-labelledby="plugin-confirm-heading" @cancel.prevent="!busy && closeDialog()">
      <template v-if="pending">
        <h2 id="plugin-confirm-heading">{{ pending.heading }}</h2>
        <p>{{ pending.message }}</p>
        <template v-if="pending.profile">
          <p>请核对任务和参数。操作类任务可向游戏发送输入，可能领取奖励、进入战斗或消耗游戏资源。</p>
          <RunPlan :items="[profileItem(pending.profile)]" :plugins="plugins"/>
        </template>
        <p v-if="operationError" class="failed" role="alert">{{ operationError }}</p>
        <footer class="flex confirm-actions">
          <button class="btn secondary" type="button" :disabled="busy" autofocus @click="closeDialog">返回</button>
          <button class="btn" :class="pending.danger ? 'confirm-danger' : 'primary'" type="button"
            data-testid="profile-confirm" :disabled="busy || disabled" @click="pending.action">{{ pending.label }}</button>
        </footer>
      </template>
    </dialog>
  </section>
</template>

<style scoped>
.plugin-page { container-type: inline-size; animation: enter .18s ease-out; }
.catalog { display: flex; flex-wrap: wrap; gap: 9px; margin-bottom: 14px; }
.catalog-entry {
  gap: 9px; min-height: 42px; padding: 5px 13px; border: 1px solid var(--line);
  border-radius: 8px; background: var(--surface); font-weight: 600;
}
.catalog-entry :deep(.game-icon) {
  width: 29px; height: 29px; border-radius: 6px; box-shadow: none;
  color: color-mix(in srgb, var(--accent) 45%, #133d6c);
  background: color-mix(in srgb, var(--accent) 16%, #fff);
}
.catalog-entry:hover, .catalog-entry[aria-current=true], .profile-option:hover, .profile-option[aria-current=true], .unsaved {
  color: #145cc3; background: #eaf3ff;
}
.catalog-entry[aria-current=true] { border-color: #9cc6ff; }
.card {
  background: var(--surface); border: 1px solid var(--line); border-radius: 12px;
  box-shadow: 0 2px 6px #25374d08; min-width: 0;
}
.plugin-overview { font-size: 13px; margin: 0 0 16px; line-height: 1.65; color: var(--muted); }
.plugin-overview small { margin-right: 10px; padding-right: 10px; border-right: 1px solid #cdd6e0; }
.workspace { display: grid; grid-template-columns: minmax(148px, 23%) minmax(0, 1fr); align-items: start; gap: 14px; }
.profiles { padding: 13px 10px; position: sticky; top: 12px; max-height: calc(100vh - 32px); overflow: auto; }
.profile-heading { justify-content: space-between; gap: 7px; margin-bottom: 10px; padding-left: 5px; }
.profile-heading h2 { font-size: 14px; white-space: nowrap; }
.profile-heading .btn { height: 29px; padding: 0 7px; gap: 3px; font-size: 12px; }
.profile-heading .btn svg { width: 14px; }
.profile-list { display: grid; grid-template-columns: minmax(0, 1fr); gap: 4px; list-style: none; margin: 0; padding: 0; }
.profile-option {
  display: flex; align-items: center; gap: 6px; min-width: 0; width: 100%; min-height: 38px;
  border-radius: 7px; padding: 6px 8px; text-align: left; font-size: 13px;
}
.unsaved small { flex-shrink: 0; margin-left: auto; }
.no-profiles { margin: 8px 5px 6px; }
.profile-editor, .profile-placeholder { padding: 19px 20px; }
.profile-editor h2 { margin-bottom: 16px; }
.profile-editor fieldset { min-width: 0; margin: 0; padding: 0; border: 0; }
.profile-name { display: grid; gap: 6px; width: min(100%, 330px); font-weight: 600; }
.profile-name input {
  width: 100%; height: 36px; padding: 0 10px; border: 1px solid var(--line); border-radius: 7px;
  background: var(--surface); font-weight: 400;
}
.profile-name input[aria-invalid=true] { border-color: #d45c63; }
.profile-editor small.failed { display: block; margin-top: 5px; }
.profile-placeholder { color: var(--muted); }
.profile-placeholder p { margin: 0; }
.references { overflow-wrap: anywhere; line-height: 1.6; margin-bottom: 0; }
.editor-actions { display: flex; flex-wrap: wrap; gap: 8px; margin: 16px -20px -19px; padding: 13px 20px; border-top: 1px solid var(--line); border-radius: 0 0 12px 12px; position: sticky; bottom: 0; z-index: 1; background: white; box-shadow: 0 -3px 12px #20395708; }
.editor-actions .btn { padding-inline: 10px; white-space: nowrap; }
.create-live { margin-left: auto; }
.profile-delete:not(:disabled) { color: #b02535; }
dialog { width: min(440px, calc(100vw - 36px)); max-height: calc(100vh - 36px); overflow-y: auto; background: var(--surface); border-color: var(--line); }
dialog.scheduled-profile { width: min(640px, calc(100vw - 36px)); }
dialog p { line-height: 1.65; overflow-wrap: anywhere; }
.confirm-actions { justify-content: flex-end; gap: 8px; margin-top: 16px; }
.confirm-danger { color: white; background: #bf3041; }
.confirm-danger:hover:not(:disabled) { background: #a32535; }
@container (max-width: 560px) {
  .workspace { grid-template-columns: 1fr; }
  .profiles { padding: 10px; position: static; }
  .profile-list { display: flex; flex-wrap: wrap; }
  .profile-list li { max-width: 100%; }
  .profile-list .unsaved { width: auto; }
}
</style>
