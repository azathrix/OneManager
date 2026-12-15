import { Moon, Sun, Sunrise, Sunset } from '@lucide/vue'

export type Outcome = 'success' | 'failOnce' | 'fail'
export type ResultState = 'success' | 'failed' | 'running' | 'cancelled' | 'interrupted'
export interface Item { gameId: string; outcome: Outcome }
export interface Group {
  id: string
  name: string
  enabled: boolean
  time: string
  retries: number
  items: Item[]
}
export interface Attempt {
  gameId: string
  number: number
  status: ResultState
  startedAt: number
  finishedAt: number | null
}
export interface Run {
  id: string
  group: Group
  mode: 'rehearsal'
  trigger: 'manual' | 'scheduled'
  status: ResultState | 'queued'
  createdAt: number
  finishedAt: number | null
  attempts: Attempt[]
}
export interface Snapshot { groups: Group[]; runs: Run[] }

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

export const labels = {
  queued: '排队中', success: '已成功', failed: '失败', running: '演练中',
  cancelled: '已取消', interrupted: '已中断',
}

export function runLabel(run: Run) {
  if (run.status === 'failed' && run.attempts.some(a => a.status === 'success')) return '部分失败'
  return labels[run.status]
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
