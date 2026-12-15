import { Moon, Sun, Sunrise, Sunset } from '@lucide/vue'

export type Outcome = 'success' | 'failOnce' | 'fail'
export type ResultState = 'success' | 'failed' | 'running' | 'cancelled' | 'interrupted'
export type Mode = 'rehearsal' | 'live'
export interface Item {
  gameId: string
  outcome: Outcome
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
  mode?: Mode
}
export interface Attempt {
  gameId: string
  number: number
  status: ResultState
  startedAt: number
  finishedAt: number | null
  message?: string
}
export interface Run {
  id: string
  group: Group
  mode?: Mode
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
export interface PluginTask { id: string; name: string; description: string; defaults: Record<string, unknown> }
export interface Plugin {
  protocol: 1
  gameId: string
  name: string
  version: string
  description: string
  taskId: string
  defaultConfig: Record<string, unknown>
  tasks: PluginTask[]
}

export function profileItem(profile: Profile): Item {
  return {
    gameId: profile.gameId, profileId: profile.id, profileName: profile.name,
    taskId: profile.taskId, config: profile.config, outcome: 'success',
  }
}

export function taskSummary(plugins: Plugin[], item?: Item) {
  if (!item) return ''
  const plugin = plugins.find(p => p.gameId === item.gameId)
  const tasks = item.config?.tasks
  const ids = Array.isArray(tasks) ? tasks.map(t => t?.taskId) : [item.taskId]
  return ids.map(id => plugin?.tasks.find(t => t.id === id)?.name ?? id).join(' → ')
}

export const weekdays = ['周一', '周二', '周三', '周四', '周五', '周六', '周日']

export function resolveGroup(group: Group, profiles: Profile[], day: number): Group | undefined {
  const items: Item[] = []
  for (const item of group.items) {
    const id = item.overrides?.[day] || item.profileId
    const profile = profiles.find(p => p.id === id && p.gameId === item.gameId)
    if (!profile) return
    items.push(profileItem(profile))
  }
  return { ...group, items }
}

export function isActive(run?: Run) {
  return run?.status === 'running' || run?.status === 'queued'
}

export function period(time: string) {
  const hour = Number(time.slice(0, 2))
  if (hour >= 5 && hour < 10) return { icon: Sunrise, name: 'dawn' }
  if (hour >= 10 && hour < 17) return { icon: Sun, name: 'day' }
  if (hour >= 17 && hour < 20) return { icon: Sunset, name: 'dusk' }
  return { icon: Moon, name: 'night' }
}

const labels = {
  queued: '排队中', success: '已成功', failed: '失败', running: '演练中',
  cancelled: '已取消', interrupted: '已中断',
}

export function statusLabel(status: keyof typeof labels, mode?: Mode) {
  return status === 'running' && mode === 'live' ? '执行中' : labels[status]
}

export function runLabel(run: Run) {
  if (run.status === 'failed' && run.attempts.some(a => a.status === 'success')) return '部分失败'
  return statusLabel(run.status, run.mode)
}

export const games = [
  { id: 'wuthering-waves', title: '鸣潮', en: 'Wuthering Waves', color: '#66dbc8' },
  { id: 'zenless-zone-zero', title: '绝区零', en: 'Zenless Zone Zero', color: '#e1ed7e' },
  { id: 'azur-promilia', title: '蓝色星原', en: 'Azur Promilia', color: '#79c7ff' },
  { id: 'neverness-to-everness', title: '异环', en: 'Neverness to Everness', color: '#cf9aff' },
  { id: 'endfield', title: '明日方舟：终末地', en: 'Arknights: Endfield', color: '#ffbe73' },
]

export function game(id: string) {
  return games.find(g => g.id === id) ?? { id, title: id, en: '', color: '#a8adc2' }
}
