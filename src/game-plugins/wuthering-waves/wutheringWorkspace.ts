import type { Plugin, PluginTask, Profile } from '../../model'
import { initialLibrary, libraryIssue, teamCombat, type CombatLibrary } from './combatLibrary'
import { validField } from './wutheringFields'

export function supportsWorkspace(plugin?: Plugin) {
  return plugin?.gameId === 'wuthering-waves' && plugin.tasks.some(task => task.id === 'whimpering-wastes')
}

export function isFunctionalTask(task: PluginTask) {
  return !['probe-window', 'inspect-daily', 'review-rewards', 'return-world', 'multi-account-daily'].includes(task.id)
    && task.category !== '持续辅助'
}

export const assistOptions = [
  ['autoPickup', '自动拾取', '识别附近可拾取的物品，优先排除黑名单。'],
  ['autoCombat', '自动战斗', '进入战斗后使用指定队伍的战斗方案。'],
  ['fastTravel', '快速旅行', '确认地图上已选中的传送信标。'],
  ['skipDialog', '跳过剧情', '出现跳过按钮时自动确认，可能错过剧情。'],
  ['autoLogin', '自动登录', '使用客户端已登录的账号进入游戏。'],
  ['resetMouse', '鼠标复位', '将游戏内的光标移回中心。'],
] as const

export interface WutheringWorkspace {
  library: CombatLibrary
  defaultTeamId: string
  residentTeamId: string
  sampleIntervalMs: number
  claimGoals: boolean
  claimMilestones: boolean
  resident: {
    autoPickup: boolean; autoCombat: boolean; fastTravel: boolean
    skipDialog: boolean; autoLogin: boolean; resetMouse: boolean
    pickUpEchoes: boolean; allowList: string; blockList: string; destination: string
  }
}

export function initialWorkspace(): WutheringWorkspace {
  return {
    library: initialLibrary(), defaultTeamId: '', residentTeamId: '', sampleIntervalMs: 700,
    claimGoals: true, claimMilestones: true,
    resident: {
      autoPickup: true, autoCombat: false, fastTravel: false, skipDialog: false,
      autoLogin: false, resetMouse: false, pickUpEchoes: false, allowList: '', blockList: '', destination: '',
    },
  }
}

export function workspaceIssue(data: WutheringWorkspace) {
  const issue = libraryIssue(data.library)
  if (issue) return issue
  for (const id of [data.defaultTeamId, data.residentTeamId]) {
    if (id && !teamCombat(data.library, id)) return '请重新选择插件设置或常驻辅助中引用的队伍。'
  }
  if (!validField('sampleIntervalMs', data.sampleIntervalMs, 700)) return '识别间隔应为 300–3000 毫秒的整数。'
  if (!data.claimGoals && !data.claimMilestones) return '请在插件设置中保留至少一类日常奖励。'
  for (const key of ['allowList', 'blockList', 'destination'] as const) {
    if (!validField(key, data.resident[key], '')) return '请检查常驻辅助中的名单和目的地长度。'
  }
  return ''
}

export function residentParams(plugin: Plugin, data: WutheringWorkspace) {
  const defaults = plugin.tasks.find(task => task.id === 'continuous-assist')!.defaults
  const combat = data.resident.autoCombat && data.residentTeamId ? teamCombat(data.library, data.residentTeamId) : {}
  return { ...defaults, ...data.resident, ...combat, sampleIntervalMs: data.sampleIntervalMs, durationSeconds: 0 }
}

export function newParams(task: PluginTask, data: WutheringWorkspace) {
  const params = { ...task.defaults }
  if ('sampleIntervalMs' in params) params.sampleIntervalMs = data.sampleIntervalMs
  if (task.id === 'claim-daily') Object.assign(params, { claimGoals: data.claimGoals, claimMilestones: data.claimMilestones })
  if (params.combat && data.defaultTeamId) params.combat = teamCombat(data.library, data.defaultTeamId)
  return params
}

export type Bindings = Record<string, Record<string, string>>

export function bindTeams(config: Profile['config'], library: CombatLibrary) {
  const bindings = config.teamBindings as Bindings | undefined
  if (!bindings || !Array.isArray(config.tasks)) return config
  const tasks = config.tasks.map(row => {
    const params = { ...row.params }
    for (const [key, id] of Object.entries(bindings[row.id] ?? {})) {
      if (!['combat', 'firstCombat', 'secondCombat'].includes(key) || !(key in params)) throw Error('队伍引用与任务类型不匹配。')
      const combat = teamCombat(library, id)
      if (!combat) throw Error('仍有任务引用已移除的队伍，请先更换队伍。')
      params[key] = combat
    }
    return { ...row, params }
  })
  return { ...config, tasks }
}

// The SQLite round trip sorts JSON keys. A changed order must not prompt for scheduled runs.
export function equalConfig(a: unknown, b: unknown) {
  const encode = (v: unknown) => JSON.stringify(v, (_, value) => value && typeof value === 'object' && !Array.isArray(value)
    ? Object.fromEntries(Object.keys(value).sort().map(key => [key, value[key]])) : value)
  return encode(a) === encode(b)
}
