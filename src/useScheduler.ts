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
  revision: number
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
  const imageRequests = new Map<string, Promise<string>>()
  const loadingArtwork = ref(new Set<string>())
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
    loadingArtwork.value = new Set(pending.map(([digest]) => digest))
    async function loadNext() {
      while (request === imageRevision && pending.length) {
        const [digest, gameId] = pending.shift()!
        try {
          let promise = imageRequests.get(digest)
          if (!promise) {
            promise = invoke<string>('plugin_image', { gameId, digest }).finally(() => imageRequests.delete(digest))
            imageRequests.set(digest, promise)
          }
          const url = await promise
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
        } finally {
          if (request === imageRevision) loadingArtwork.value.delete(digest)
        }
      }
    }
    await Promise.all(Array.from({length: Math.min(4, pending.length)}, loadNext))
  }
  const settings = shallowRef<GameSettings[]>([])
  const pluginsLoading = ref(true)
  const checkingUpdates = ref(false)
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

  // A local install or rescan can finish while an update check is in flight.
  // Apply snapshots in repository order and never race UI mounts or removals.
  let catalogRevision = 0
  let publishing = Promise.resolve()
  function publishCatalog(result: Catalog, localChange = false) {
    const next = publishing.then(async () => {
      if (result.revision && result.revision <= catalogRevision) return
      await syncInterfaces(result.manifests)
      catalogRevision = result.revision
      pluginsError.value = ''
      plugins.value = result.manifests
      if (!localChange) imageWarnings.clear()
      repository.value = { ...result.status, warnings: [...result.status.warnings, ...imageWarnings] }
      reloadNeeded.value = result.refreshFailed || imageWarnings.size > 0
      if (!localChange) void loadArtwork(result)
    })
    publishing = next.catch(() => { /* The caller reports this failure. Keep the next refresh usable. */ })
    return next
  }

  function catalogError(error: unknown) {
    const message = String(error)
    if (!plugins.value.length) pluginsError.value = message
    else repository.value = { ...repository.value, warnings: [...new Set([...repository.value.warnings, message])] }
    reloadNeeded.value = true
  }

  async function refreshPlugins(cached = false, detect = cached) {
    const loading = cached ? pluginsLoading : checkingUpdates
    if (!cached && loading.value) return
    loading.value = true
    try {
      const result = await invoke<Catalog>('plugin_catalog', { cached, detect })
      await publishCatalog(result, cached)
      return true
    } catch (error) {
      catalogError(error)
      return false
    } finally { loading.value = false }
  }

  async function startCatalog() {
    try {
      await publishCatalog(await invoke<Catalog>('local_plugin_catalog'))
    } catch (error) {
      catalogError(error)
    } finally {
      pluginsLoading.value = false
    }
    await refreshPlugins()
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
    void startCatalog()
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
    repository, reloadNeeded, checkingUpdates, loadingArtwork,
    installPackage: async (entry: FeedEntry) => {
      if (!await change('install_game', { gameId: entry.id, sha256: entry.sha256, uiSha256: entry.uiSha256 ?? null })) return false
      return !!await refreshPlugins(true, false)
    },
    disableGame: async (gameId: string) => {
      if (!await change('disable_game', { gameId })) return false
      return !!await refreshPlugins(true, false)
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
    setPaused: async (paused: boolean) => {
      try {
        await invoke('set_paused', { paused })
        await refresh()
      } catch (e) { error.value = String(e) }
    },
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
