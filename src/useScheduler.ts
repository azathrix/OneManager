import { ref, shallowRef, onMounted, onUnmounted } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import type { GameSettings, Group, Item, Plugin, Profile, Snapshot } from './model'

export interface FeedEntry {
  id: string; name: string; version: string; notes: string; repo: string; sha256: string
  installedVersion?: string | null
}
interface Catalog {
  manifests: Plugin[]
  planned: string[]
  status: { warnings: string[]; app: FeedEntry | null; plugins: FeedEntry[] }
}

export function useScheduler() {
  const data = shallowRef<Snapshot>({ groups: [], runs: [], profiles: [] })
  const busy = ref(false)
  const cancelling = ref(false)
  const ready = ref(false)
  const error = ref('')
  const clockError = ref('')
  const plugins = shallowRef<Plugin[]>([])
  const repository = shallowRef<Catalog['status']>({ warnings: [], app: null, plugins: [] })
  const planned = shallowRef<string[]>([])
  const settings = shallowRef<GameSettings[]>([])
  const pluginsLoading = ref(false)
  const pluginsError = ref('')
  let revision = 0
  async function refresh() {
    const request = ++revision
    try {
      const [snapshot, games] = await Promise.all([
        invoke<Snapshot>('snapshot'), invoke<GameSettings[]>('game_settings'),
      ])
      if (request === revision) {
        settings.value = games
        data.value = snapshot
        ready.value = true
      }
    } catch (e) { error.value = String(e) }
  }

  async function refreshPlugins(cached = false) {
    if (pluginsLoading.value) return
    pluginsLoading.value = true
    pluginsError.value = ''
    try {
      const result = await invoke<Catalog>('plugin_catalog', { cached })
      plugins.value = result.manifests
      repository.value = result.status
      planned.value = result.planned
    }
    catch (e) { pluginsError.value = String(e) }
    finally { pluginsLoading.value = false }
  }

  async function change<T>(command: string, payload: Record<string, unknown>) {
    if (busy.value) return
    busy.value = true
    error.value = ''
    try {
      const result = await invoke<T>(command, payload)
      await refresh()
      return { result }
    } catch (e) { error.value = String(e) }
    finally { busy.value = false }
  }

  const handlers: UnlistenFn[] = []
  onMounted(async () => {
    void refreshPlugins()
    try {
      handlers.push(await listen('scheduler-changed', () => {
        clockError.value = ''
        void refresh()
      }))
      handlers.push(await listen<string>('scheduler-error', e => { clockError.value = e.payload }))
      await refresh()
    } catch (e) { error.value = String(e) }
  })
  onUnmounted(() => handlers.forEach(fn => fn()))
  return {
    data, ready, busy, cancelling, error, clockError, settings,
    repository, planned,
    installPackage: async (entry: FeedEntry) => {
      if (!await change('install_game', { gameId: entry.id, sha256: entry.sha256 })) return false
      await refreshPlugins(true)
      return !pluginsError.value
    },
    disableGame: async (gameId: string) => {
      if (!await change('disable_game', { gameId })) return false
      await refreshPlugins(true)
      return true
    },
    runManual: (confirmedItems: Item[]) => change('run_manual', { confirmedItems }),
    savePath: async (gameId: string, gamePath: string, confirmedGroups: string[], launchOnDemand: boolean) =>
      Boolean(await change('save_game_path', { gameId, gamePath, confirmedGroups, launchOnDemand })),
    orderProfiles: async (gameId: string, ids: string[]) => Boolean(await change('order_profiles', { gameId, ids })),
    plugins, pluginsLoading, pluginsError, refreshPlugins,
    save: (group: Group, confirmedWeek?: Group[]) => change<Group>('save_group', { group, confirmedWeek }),
    remove: (id: string) => change('delete_group', { id }),
    saveProfile: async (profile: Profile, confirmedGroups: string[]) =>
      (await change<Profile>('save_profile', { profile, confirmedGroups }))?.result,
    deleteProfile: async (id: string) => Boolean(await change('delete_profile', { id })),
    runProfile: (confirmedItem: Item) => change('run_profile', { confirmedItem }),
    run: (id: string, confirmedGroup: Group, confirmedSelection: Group) =>
      change('run_group', { id, confirmedGroup, confirmedSelection }),
    cancel: async (id: string) => {
      if (cancelling.value) return
      cancelling.value = true
      try {
        await invoke('cancel_run', { id })
        await refresh()
      } catch (e) { error.value = String(e) }
      finally { cancelling.value = false }
    },
  }
}
