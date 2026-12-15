import { Moon, Sun, Sunrise, Sunset } from '@lucide/vue'

export type ResultState = 'success' | 'failed' | 'running' | 'cancelled' | 'interrupted'
export interface GameSettings {
  gameId: string
  gamePath: string
  launchOnDemand: boolean
  paths: string[]
  profileOrder: string[]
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
export interface Snapshot { groups: Group[]; runs: Run[]; profiles: Profile[] }
export interface PluginTask {
  id: string
  name: string
  description: string
  defaults: Record<string, unknown>
  category?: string
}
export interface Plugin {
  protocol: 1
  canLaunch: boolean
  gameId: string
  name: string
  version: string
  releaseNotes?: string
  description: string
  taskId: string
  defaultConfig: Record<string, unknown>
  tasks: PluginTask[]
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

export const games = [
  { id: 'wuthering-waves', title: '鸣潮', en: 'Wuthering Waves', color: '#66dbc8' },
  { id: 'zenless-zone-zero', title: '绝区零', en: 'Zenless Zone Zero', color: '#e1ed7e' },
  { id: 'azur-promilia', title: '蓝色星原', en: 'Azur Promilia', color: '#79c7ff' },
  { id: 'neverness-to-everness', title: '异环', en: 'Neverness to Everness', color: '#cf9aff' },
  { id: 'endfield', title: '明日方舟：终末地', en: 'Arknights: Endfield', color: '#ffbe73' },
]

export function game(id: string, title?: string) {
  const known = games.find(g => g.id === id)
  if (known) return title ? { ...known, title } : known
  let hue = 225
  for (const char of id) hue = (hue * 31 + char.charCodeAt(0)) % 360
  return { id, title: title || id, en: '', color: `hsl(${hue} 65% 69%)` }
}

export function gameMonogram(title: string) {
  const words = title.trim().split(/[\s-]+/)
  return words.length > 1
    ? words.slice(0, 2).map(word => Array.from(word)[0] ?? '').join('').toUpperCase()
    : Array.from(words[0]).slice(0, 2).join('').toUpperCase()
}

const artwork = import.meta.glob<string>('./assets/games/*.jpg', { eager: true, import: 'default' })
export function coverFor(id: string) {
  return artwork['./assets/games/' + id + '.jpg'] ?? ''
}
export function gameIconFor(id: string) {
  return artwork['./assets/games/' + id + '-icon.jpg'] ?? coverFor(id)
}
