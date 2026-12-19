import { syncInterfaces } from './pluginRuntime'
import { ref, shallowRef, onMounted, onUnmounted } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { setGameDirectory } from './model'
import type { GameSettings, Group, InstallImpact, Item, LiveEvent, LiveOverlay, LiveState, Plugin, Profile, Snapshot } from './model'
import type { GameBackends } from './game-plugins/sdk/types'
import { isNewer, type RepositoryPreferences } from './updatePolicy'

export interface FeedEntry {
  id: string; name: string; version: string; notes: string; repo: string; sha256: string
  uiSha256?: string; coverSha256?: string; iconSha256?: string
  assetUrl?: string; coverUrl?: string; iconUrl?: string; official?: boolean
  installedVersion?: string | null; installedRepo?: string | null
}
interface Catalog {
  revision: number
  manifests: Plugin[]
  refreshFailed: boolean
  status: { warnings: string[]; app: FeedEntry | null; plugins: FeedEntry[] }
}

const LOG_LIMIT = 500

function record(value: unknown): Record<string, unknown> | undefined {
  return value !== null && typeof value === 'object' && !Array.isArray(value) ? value as Record<string, unknown> : undefined
}
function pick(source: Record<string, unknown>, ...keys: string[]) {
  for (const key of keys) if (source[key] !== undefined) return source[key]
}
const num = (value: unknown, fallback = 0) => typeof value === 'number' && Number.isFinite(value) ? value : fallback
const str = (value: unknown, fallback = '') => typeof value === 'string' ? value : fallback

// 宽松解析 LiveEvent：兼容 serde 内部标记（kind/type）、外部标记（{ Log: {...} }）以及 snake/camel 字段名。
export function normalizeLiveEvent(raw: unknown): LiveEvent | undefined {
  let source = record(raw)
  if (!source) return
  let tag = pick(source, 'kind', 'type', 'event')
  if (typeof tag !== 'string') {
    const keys = Object.keys(source)
    const inner = keys.length === 1 ? record(source[keys[0]]) : undefined
    if (!inner) return
    tag = keys[0]
    source = inner
  }
  switch ((tag as string).replace(/[_-]/g, '').toLowerCase()) {
    case 'log': return {
      kind: 'log', tsMs: num(pick(source, 'tsMs', 'ts_ms'), Date.now()), level: str(source.level, 'info').toLowerCase(),
      target: str(source.target), message: str(source.message),
    }
    case 'var': {
      const key = str(source.key)
      return key ? { kind: 'var', key, value: source.value, label: typeof source.label === 'string' ? source.label : undefined } : undefined
    }
    case 'framepreview': {
      const jpeg = str(pick(source, 'jpegBase64', 'jpeg_base64'))
      if (!jpeg) return
      const overlays = Array.isArray(source.overlays) ? source.overlays.flatMap((entry): LiveOverlay[] => {
        const box = record(entry)
        if (!box) return []
        const rect = record(box.rect) ?? box
        return [{
          x: num(rect.x), y: num(rect.y), w: num(pick(rect, 'w', 'width')), h: num(pick(rect, 'h', 'height')),
          label: typeof box.label === 'string' ? box.label : undefined, color: typeof box.color === 'string' ? box.color : undefined,
        }]
      }) : []
      return {
        kind: 'framePreview', tsMs: num(pick(source, 'tsMs', 'ts_ms'), Date.now()),
        width: num(source.width), height: num(source.height), jpegBase64: jpeg, overlays,
      }
    }
    case 'paused': return { kind: 'paused', paused: source.paused === true }
  }
}

function emptyLive(runId = ''): LiveState {
  return { runId, logs: [], vars: [], paused: false, error: '' }
}

function missingCommand(error: unknown) {
  return /not found|unknown command|未找到/i.test(String(error))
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
  const imageRequests = new Map<string, Promise<string | null>>()
  const loadingArtwork = ref(new Set<string>())
  const imageWarnings = new Set<string>()
  let imageRevision = 0

  async function loadArtwork(result: Catalog, cached: boolean) {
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
          const key = cached ? 'cached:' + digest : digest
          let promise = imageRequests.get(key)
          if (!promise) {
            promise = invoke<string | null>('plugin_image', { gameId, digest, cached }).finally(() => imageRequests.delete(key))
            imageRequests.set(key, promise)
          }
          const url = await promise
          if (request !== imageRevision) return
          if (!url) continue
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
  const checkedUpdates = ref(false)
  const startupUpdates = shallowRef<Catalog['status']>()
  const updatingPlugin = ref('')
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
  function publishCatalog(result: Catalog, artwork: 'cached' | 'online' | 'keep') {
    const next = publishing.then(async () => {
      if (result.revision && result.revision <= catalogRevision) return
      await syncInterfaces(result.manifests)
      catalogRevision = result.revision
      pluginsError.value = ''
      plugins.value = result.manifests
      if (artwork !== 'keep') imageWarnings.clear()
      repository.value = { ...result.status, warnings: [...result.status.warnings, ...imageWarnings] }
      reloadNeeded.value = result.refreshFailed || imageWarnings.size > 0
      if (artwork !== 'keep') void loadArtwork(result, artwork === 'cached')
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

  async function refreshPlugins(cached = false, detect = cached, reloadArtwork = false) {
    const loading = cached ? pluginsLoading : checkingUpdates
    if (!cached && loading.value) return
    loading.value = true
    try {
      const result = await invoke<Catalog>('plugin_catalog', { cached, detect })
      const artwork = cached && !reloadArtwork ? 'keep' : cached ? 'cached' : 'online'
      await publishCatalog(result, artwork)
      if (!cached) checkedUpdates.value = true
      return result.status
    } catch (error) {
      catalogError(error)
      return false
    } finally { loading.value = false }
  }

  async function startCatalog() {
    // Until the policy is known, the locally published catalog and artwork use the cache only.
    const preferences = invoke<RepositoryPreferences>('repository_settings')
      .then(settings => settings.updatePolicy ?? 'auto', () => 'manual')
    try {
      await publishCatalog(await invoke<Catalog>('local_plugin_catalog'), 'cached')
    } catch (error) {
      catalogError(error)
    } finally {
      pluginsLoading.value = false
    }
    const policy = await preferences
    if (policy === 'manual') return
    const result = await refreshPlugins()
    if (result && policy === 'auto') startupUpdates.value = result
  }

  const packageArgs = (entry: FeedEntry) => ({
    gameId: entry.id, sha256: entry.sha256, uiSha256: entry.uiSha256 ?? null,
  })

  async function updatePlugin(entry: FeedEntry) {
    if (updatingPlugin.value || busy.value) return
    const current = repository.value.plugins.find(plugin => plugin.id === entry.id)
    if (current?.sha256 !== entry.sha256 || current.uiSha256 !== entry.uiSha256 ||
        !current.installedVersion || current.installedRepo !== current.repo ||
        !isNewer(current.version, current.installedVersion)) return
    updatingPlugin.value = entry.id
    try {
      await invoke('install_game', { ...packageArgs(entry), automatic: true })
      await refresh()
      await refreshPlugins(true, false)
    } catch (error) {
      catalogError(entry.name + ' 自动更新失败 · ' + String(error))
    } finally { updatingPlugin.value = '' }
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
  // 实时监视只保留最近一次运行的数据；切换 runId 时清空。
  const live = shallowRef<LiveState>(emptyLive())
  let logSeq = 0
  function receiveLive(payload: unknown) {
    const body = record(payload)
    const runId = body && str(pick(body, 'runId', 'run_id'))
    const event = body && normalizeLiveEvent(body.event)
    if (!runId || !event) return
    const state = live.value.runId === runId ? live.value : emptyLive(runId)
    if (event.kind === 'log') {
      const logs = [...state.logs, { seq: ++logSeq, tsMs: event.tsMs, level: event.level, target: event.target, message: event.message }]
      live.value = { ...state, logs: logs.length > LOG_LIMIT ? logs.slice(-LOG_LIMIT) : logs }
    } else if (event.kind === 'var') {
      const index = state.vars.findIndex(entry => entry.key === event.key)
      const row = { key: event.key, value: event.value, label: event.label ?? state.vars[index]?.label }
      const vars = index < 0 ? [...state.vars, row] : state.vars.map((entry, i) => i === index ? row : entry)
      live.value = { ...state, vars }
    } else if (event.kind === 'framePreview') {
      live.value = { ...state, frame: event }
    } else {
      live.value = { ...state, paused: event.paused }
    }
  }
  async function pauseRun(id: string, paused: boolean) {
    try {
      await invoke('pause_run', { id, paused })
      live.value = { ...(live.value.runId === id ? live.value : emptyLive(id)), paused, error: '' }
      return true
    } catch (e) {
      const message = missingCommand(e) ? '当前版本暂不支持暂停运行。' : (paused ? '暂停失败：' : '恢复失败：') + String(e)
      live.value = { ...(live.value.runId === id ? live.value : emptyLive(id)), error: message }
      return false
    }
  }
  async function setLivePreview(enabled: boolean) {
    try {
      await invoke('set_live_preview', { enabled })
      return true
    } catch {
      // 旧版本宿主没有预览命令时保持静默，监视面板会显示“暂无画面”。
      return false
    }
  }
  function clearLive() {
    live.value = emptyLive()
    void invoke('dev_clear_debug_bridge_logs').catch(() => {})
  }

  // 安装或升级前检查是否会归档不兼容的旧任务表。
  // 宿主缺少该命令时视为无影响，其他失败则中止安装。
  async function inspectImpact(entry: FeedEntry): Promise<InstallImpact | undefined> {
    try {
      const result = record(await invoke('inspect_install_impact', { gameId: entry.id, sha256: entry.sha256 }))
      const list = (value: unknown) => Array.isArray(value) ? value.filter((v): v is string => typeof v === 'string') : []
      return { incompatibleProfiles: list(result?.incompatibleProfiles), affectedGroups: list(result?.affectedGroups) }
    } catch (e) {
      if (missingCommand(e)) return { incompatibleProfiles: [], affectedGroups: [] }
      throw e
    }
  }

  onMounted(async () => {
    void startCatalog()
    try {
      handlers.push(await listen('scheduler-changed', () => {
        clockError.value = ''
        void refresh()
      }))
      handlers.push(await listen<string>('scheduler-error', e => { clockError.value = e.payload }))
      handlers.push(await listen('run-live-event', e => receiveLive(e.payload)))
      await refresh()
      try {
        const cachedLogs = await invoke<Array<{ seq: number; tsMs: number; runId: string; level: string; target: string; message: string }>>('dev_debug_bridge_logs', { limit: LOG_LIMIT })
        if (Array.isArray(cachedLogs) && cachedLogs.length > 0 && live.value.logs.length === 0) {
          const lastRunId = cachedLogs.at(-1)?.runId || 'bridge'
          const relevant = cachedLogs.filter(item => item.runId === lastRunId)
          live.value = {
            ...emptyLive(lastRunId),
            logs: relevant.slice(-LOG_LIMIT).map(item => ({
              seq: ++logSeq,
              tsMs: num(item.tsMs, Date.now()),
              level: str(item.level, 'info').toLowerCase(),
              target: str(item.target),
              message: str(item.message),
            })),
          }
        }
      } catch {
        // 旧宿主无此命令时保持静默
      }
    } catch (e) { error.value = String(e) }
  })
  onUnmounted(() => handlers.forEach(fn => fn()))
  return {
    data, ready, busy, cancelling, error, clockError, settings, refresh,
    repository, reloadNeeded, checkingUpdates, checkedUpdates, loadingArtwork, startupUpdates, updatingPlugin, updatePlugin,
    live, pauseRun, setLivePreview, clearLive,
    // confirmArchive 在安装会归档旧任务表时询问用户；返回 undefined 表示用户取消。
    installPackage: async (entry: FeedEntry, confirmArchive?: (impact: InstallImpact, entry: FeedEntry) => Promise<boolean>) => {
      if (updatingPlugin.value === entry.id || busy.value) return false
      let impact: InstallImpact | undefined
      try {
        impact = await inspectImpact(entry)
      } catch (e) {
        error.value = '无法检查安装影响：' + String(e)
        return false
      }
      const archive = !!impact && (impact.incompatibleProfiles.length > 0 || impact.affectedGroups.length > 0)
      if (archive && !(await confirmArchive?.(impact!, entry))) return undefined
      const args = archive ? { ...packageArgs(entry), confirmArchive: true } : packageArgs(entry)
      if (!await change('install_game', args)) return false
      return !!await refreshPlugins(true, false)
    },
    disableGame: async (gameId: string) => {
      if (updatingPlugin.value === gameId || !await change('disable_game', { gameId })) return false
      return !!await refreshPlugins(true, false)
    },
    runManual: (confirmedItems: Item[]) => change('run_manual', { confirmedItems }),
    startResident: async (item: Item) => Boolean(await change('start_resident', { item })),
    saveWorkspace: async (params: Record<string, unknown>) => Boolean(await change('save_workspace', params)),
    savePath: async (gameId: string, gamePath: string, confirmedGroups: string[], launchOnDemand: boolean, backends?: GameBackends) =>
      Boolean(await change('save_game_path', { gameId, gamePath, confirmedGroups, launchOnDemand, ...backends })),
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
