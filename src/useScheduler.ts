import { syncInterfaces } from './pluginRuntime'
import { ref, shallowRef, onMounted, onUnmounted } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { setGameDirectory } from './model'
import type { GameSettings, Group, Item, Plugin, Profile, Snapshot } from './model'

export interface FeedEntry {
  id: string; name: string; version: string; notes: string; repo: string; sha256: string
  uiSha256?: string; coverSha256?: string; iconSha256?: string
  installedVersion?: string | null
}
interface Catalog {
  manifests: Plugin[]
  refreshFailed: boolean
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
  const reloadNeeded = ref(false)
  const images = new Map<string, string>()
  const imageWarnings = new Set<string>()
  let imageRevision = 0

  async function loadArtwork(result: Catalog) {
    const request = ++imageRevision
    const jobs = new Map<string, string>()
    for (const entry of result.status.plugins) {
      for (const digest of [entry.coverSha256, entry.iconSha256]) {
        if (digest) jobs.set(digest, entry.id)
      }
    }
    for (const digest of images.keys()) if (!jobs.has(digest)) images.delete(digest)
    function publish() {
      const artwork = new Map(result.status.plugins.map(entry => [entry.id, {
        cover: images.get(entry.coverSha256 ?? ''), icon: images.get(entry.iconSha256 ?? ''),
      }]))
      setGameDirectory(result.manifests, artwork)
    }
    publish()
    // Populate visible cards progressively and limit concurrent requests to the repository.
    const pending = [...jobs].filter(([digest]) => !images.has(digest))
    async function loadNext() {
      while (request === imageRevision && pending.length) {
        const [digest, gameId] = pending.shift()!
        try {
          const url = await invoke<string>('plugin_image', { gameId, digest })
          if (request !== imageRevision) return
          images.set(digest, url)
          publish()
        } catch (e) {
          if (request !== imageRevision) return
          reloadNeeded.value = true
          const message = gameId + ' · ' + String(e)
          imageWarnings.add(message)
          if (!repository.value.warnings.includes(message)) repository.value = {
            ...repository.value, warnings: [...repository.value.warnings, message],
          }
        }
      }
    }
    await Promise.all(Array.from({length: Math.min(4, pending.length)}, loadNext))
  }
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
      await syncInterfaces(result.manifests)
      plugins.value = result.manifests
      // Local plugin changes keep the same artwork and any in-flight downloads.
      if (!cached) imageWarnings.clear()
      repository.value = { ...result.status, warnings: [...result.status.warnings, ...imageWarnings] }
      reloadNeeded.value = result.refreshFailed || imageWarnings.size > 0
      if (!cached) void loadArtwork(result)
    }
    catch (e) { pluginsError.value = String(e); reloadNeeded.value = true }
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
    repository, reloadNeeded,
    installPackage: async (entry: FeedEntry) => {
      if (!await change('install_game', { gameId: entry.id, sha256: entry.sha256, uiSha256: entry.uiSha256 ?? null })) return false
      await refreshPlugins(true)
      return !pluginsError.value
    },
    disableGame: async (gameId: string) => {
      if (!await change('disable_game', { gameId })) return false
      await refreshPlugins(true)
      return true
    },
    runManual: (confirmedItems: Item[]) => change('run_manual', { confirmedItems }),
    startResident: async (item: Item) => Boolean(await change('start_resident', { item })),
    saveWorkspace: async (params: Record<string, unknown>) => Boolean(await change('save_workspace', params)),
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
