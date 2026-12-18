import { shallowRef } from 'vue'
import { Moon, Sun, Sunrise, Sunset } from '@lucide/vue'

export type ResultState = 'success' | 'failed' | 'running' | 'cancelled' | 'interrupted'
export interface GameSettings {
  gameId: string
  gamePath: string
  launchOnDemand: boolean
  paths: string[]
  profileOrder: string[]
  workspace?: unknown
  // 空值表示使用插件推荐的方式。
  captureBackend?: string | null
  inputBackend?: string | null
}
export interface Rule { profileId: string; days: number }
export interface Item {
  gameId: string
  launchOnDemand?: boolean
  rules?: Rule[]
  taskId?: string
  profileId?: string
  profileName?: string
  overrides?: Record<string, string>
  config?: Record<string, unknown>
}
export interface Group {
  id: string
  name: string
  enabled: boolean
  time: string
  retries: number
  items: Item[]
  mode: 'live'
}
export interface Attempt {
  gameId: string
  steps?: { id: string; status: ResultState | 'unknown' | 'skipped'; message: string }[]
  itemIndex?: number
  profileId?: string
  number: number
  status: ResultState
  startedAt: number
  finishedAt: number | null
  message?: string
}
export interface Run {
  id: string
  group: Group
  mode: 'live'
  trigger: 'manual' | 'scheduled'
  status: ResultState | 'queued'
  createdAt: number
  finishedAt: number | null
  attempts: Attempt[]
}
export interface Profile {
  id: string
  gameId: string
  name: string
  taskId: string
  config: Record<string, unknown>
}
export interface Snapshot { paused?: boolean; groups: Group[]; runs: Run[]; profiles: Profile[] }
// 插件 manifest 声明的通用表单字段，由 SchemaField.vue 渲染与校验。
export interface SchemaCondition { field: string; eq?: unknown; ne?: unknown; in?: unknown[] }
export interface SchemaOption { value: string | number | boolean; label: string; description?: string }
interface SchemaFieldBase {
  key: string
  label: string
  default?: unknown
  help?: string
  group?: string
  advanced?: boolean
  sensitive?: boolean
  visibleWhen?: SchemaCondition
}
export type SchemaField = SchemaFieldBase & (
  | { type: 'boolean' }
  | { type: 'integer' | 'number'; min?: number; max?: number; step?: number; unit?: string }
  | { type: 'string'; minLength?: number; maxLength?: number; pattern?: string; placeholder?: string; multiline?: boolean }
  | { type: 'select' | 'multiselect'; options: SchemaOption[] }
  | { type: 'stringList'; maxItems?: number; itemPattern?: string }
  | { type: 'hotkey'; forbidden?: string[]; conflictGroup?: string }
  | { type: 'object'; fields: SchemaField[] }
  | { type: 'array'; itemSchema: SchemaField; minItems?: number; maxItems?: number }
)
export interface SettingsSchema { tabs?: { id: string; label: string; fields: SchemaField[] }[]; fields?: SchemaField[] }
export interface PluginPreset {
  id: string
  name: string
  tasks: string[]
  options?: Record<string, Record<string, unknown>>
  page: string
  effects: string
  limits: string
  review?: string
}
export interface PluginCapabilities {
  capture?: string[]
  recommendedCapture?: string
  input?: string[]
  recommendedInput?: string
  launchOnDemand?: boolean
  resident?: boolean
}
export interface PluginDependency {
  id: string
  kind: string
  version: string
  sha256: string
  sizeBytes: number
  required: boolean
  repoPath?: string
  url?: string
  extractTo?: string
}
export interface PluginTask {
  id: string
  name: string
  description: string
  defaults: Record<string, unknown>
  category?: string
  paramsSchema?: SchemaField[]
  retryable?: boolean
  needsGame?: boolean
  resident?: boolean
  page?: string
  effects?: string
  limits?: string
}
export interface Plugin {
  uiSha256?: string
  protocol: 1 | 2
  kind?: 'native' | 'lua-pack'
  minEngineVersion?: string
  canLaunch: boolean
  gameId: string
  name: string
  version: string
  releaseNotes?: string
  description: string
  taskId: string
  defaultConfig: Record<string, unknown>
  tasks: PluginTask[]
  capabilities?: PluginCapabilities
  settingsSchema?: SettingsSchema
  presets?: PluginPreset[]
  dependencies?: PluginDependency[]
}

// 插件运行时经 run-live-event 推送的实时事件（已规范化）。
export interface LiveOverlay { x: number; y: number; w: number; h: number; label?: string; color?: string }
export type LiveEvent =
  | { kind: 'log'; tsMs: number; level: string; target: string; message: string }
  | { kind: 'var'; key: string; value: unknown; label?: string }
  | { kind: 'framePreview'; tsMs: number; width: number; height: number; jpegBase64: string; overlays: LiveOverlay[] }
  | { kind: 'paused'; paused: boolean }
export interface LiveLog { seq: number; tsMs: number; level: string; target: string; message: string }
export interface LiveState {
  runId: string
  logs: LiveLog[]
  vars: { key: string; value: unknown; label?: string }[]
  frame?: Extract<LiveEvent, { kind: 'framePreview' }>
  paused: boolean
  error: string
}
export interface InstallImpact { incompatibleProfiles: string[]; affectedGroups: string[] }

export interface DependencyStatus {
  id: string
  kind: string
  version: string
  sha256: string
  sizeBytes: number
  required: boolean
  ready: boolean
  localPath?: string
  reason?: string
}

export interface CachedRuntime {
  id: string
  sha256: string
  localPath: string
  sizeBytes: number
}

export interface EnvironmentReport {
  windowsOcrZhHans: boolean
  wgcSupported: boolean
  elevated: boolean
  cachedRuntimes: CachedRuntime[]
}

export interface OcrLineDto {
  text: string
  x: number
  y: number
  w: number
  h: number
  score: number
}

export interface OcrPreview {
  lines: OcrLineDto[]
  backend: string
  elapsedMs: number
}

export function profileItem(profile: Profile): Item {
  return {
    gameId: profile.gameId, profileId: profile.id, profileName: profile.name,
    taskId: profile.taskId, config: profile.config,
  }
}

export function taskSummary(plugins: Plugin[], item?: Item) {
  if (!item) return ''
  const plugin = plugins.find(p => p.gameId === item.gameId)
  const tasks = item.config?.tasks
  const ids = Array.isArray(tasks) ? tasks.filter(t => t?.enabled !== false).map(t => t?.taskId) : [item.taskId]
  return ids.map(id => plugin?.tasks.find(t => t.id === id)?.name ?? id).join(' → ')
}

export const weekdays = ['周一', '周二', '周三', '周四', '周五', '周六', '周日']

// 旧版的星期替换只命中一张表，迁移时不能把替换日也分给默认表。
export function itemRules(item: Item): Rule[] {
  if (item.rules) return item.rules.map(rule => ({ ...rule }))
  const days = new Map<string, number>()
  for (let i = 0; i < 7; i++) {
    const id = item.overrides?.[i + 1] || item.profileId
    if (id) days.set(id, (days.get(id) ?? 0) | (1 << i))
  }
  return Array.from(days, ([profileId, mask]) => ({ profileId, days: mask }))
}

export function resolveGroup(group: Group, profiles: Profile[], day: number, settings: GameSettings[] = []): Group | undefined {
  const items: Item[] = []
  for (const item of group.items) {
    if (!item.rules && !item.profileId) {
      items.push({ ...item, overrides: undefined })
      continue
    }
    for (const { profileId, days } of itemRules(item)) {
      if (!(days & (1 << (day - 1)))) continue
      const profile = profiles.find(p => p.id === profileId && p.gameId === item.gameId)
      if (!profile) return
      items.push(profileItem(profile))
    }
  }
  for (const game of settings) {
    if (!game.launchOnDemand) continue
    const first = items.find(item => item.gameId === game.gameId)
    if (first) first.launchOnDemand = true
  }
  return { ...group, items }
}

export function isActive(run?: Run) {
  return run?.status === 'running' || run?.status === 'queued'
}

// 旧记录每款游戏仅一张表，没有快照索引。
export function attemptIndex(run: Run, attempt: Attempt) {
  return attempt.itemIndex ?? run.group.items.findIndex(item => item.gameId === attempt.gameId)
}

export function stepRows(plugins: Plugin[], item: Item, attempt?: Attempt) {
  const tasks = item.config?.tasks
  if (!Array.isArray(tasks)) return []
  const plugin = plugins.find(p => p.gameId === item.gameId)
  return tasks.filter(row => row.enabled !== false).map(({ id, taskId }) => ({
    id, name: plugin?.tasks.find(t => t.id === taskId)?.name ?? taskId,
    result: attempt?.steps?.find(step => step.id === id),
  }))
}

export function period(time: string) {
  const hour = Number(time.slice(0, 2))
  if (hour >= 5 && hour < 10) return { icon: Sunrise, name: 'dawn' }
  if (hour >= 10 && hour < 17) return { icon: Sun, name: 'day' }
  if (hour >= 17 && hour < 20) return { icon: Sunset, name: 'dusk' }
  return { icon: Moon, name: 'night' }
}

const labels = {
  unknown: '结果未知', skipped: '无需执行',
  queued: '排队中', success: '已成功', failed: '失败', running: '执行中',
  cancelled: '已取消', interrupted: '已中断',
}

export function statusLabel(status: keyof typeof labels) {
  return labels[status]
}

export function runLabel(run: Run) {
  if (run.status === 'failed' && run.attempts.some(a => a.status === 'success')) return '部分失败'
  return statusLabel(run.status)
}

interface GameInfo { name: string; cover?: string; icon?: string }
const directory = shallowRef(new Map<string, GameInfo>())

export function setGameDirectory(plugins: Plugin[], artwork: Map<string, {cover?: string; icon?: string}>) {
  directory.value = new Map(plugins.map(p => [p.gameId, { name: p.name, ...artwork.get(p.gameId) }]))
}

export function game(id: string, title?: string) {
  let hue = 225
  for (const char of id) hue = (hue * 31 + char.charCodeAt(0)) % 360
  return { id, title: title || directory.value.get(id)?.name || id, en: '', color: `hsl(${hue} 65% 69%)` }
}

export function gameMonogram(title: string) {
  const words = title.trim().split(/[\s-]+/)
  return words.length > 1
    ? words.slice(0, 2).map(word => Array.from(word)[0] ?? '').join('').toUpperCase()
    : Array.from(words[0]).slice(0, 2).join('').toUpperCase()
}

export function coverFor(id: string) {
  return directory.value.get(id)?.cover ?? ''
}
export function gameIconFor(id: string) {
  return directory.value.get(id)?.icon ?? coverFor(id)
}
