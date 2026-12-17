import type { Plugin, PluginTask, Profile } from '../../model'
import { initialLibrary, libraryIssue, teamCombat, type CombatLibrary } from './combatLibrary'
import { validField } from './wutheringFields'
import { goals } from './goals'

export function supportsWorkspace(plugin?: Plugin) {
  return plugin?.gameId === 'wuthering-waves' && plugin.tasks.some(task => task.id === 'whimpering-wastes')
}

export function isFunctionalTask(task: PluginTask) {
  return Object.hasOwn(goals, task.id)
}

export const assistOptions = [
  ['autoPickup', '自动拾取', '识别附近可拾取的物品，优先排除黑名单。'],
  ['autoCombat', '自动战斗', '进入战斗后使用指定队伍的战斗方案。'],
  ['fastTravel', '快速旅行', '确认地图上已选中的传送信标。'],
  ['skipDialog', '跳过剧情', '出现跳过按钮时自动确认，可能错过剧情。'],
  ['autoLogin', '自动登录', '使用已登录账号进入游戏，自动关闭已发放的月卡回执。'],
  ['resetMouse', '鼠标复位', '将游戏内的光标移回中心。'],
] as const

import { validAmount, validEstimate, materialName, type Estimate } from './materials'
export interface TrainingPlan {
  estimate?: Estimate
  id?: string
  name: string
  targetCharacter: string
  selectTarget?: boolean
  dailyLimit?: number
  category: string
  runs: number
  waveplateLimit: number
  reserveWaveplates: number
  untilDaily: boolean
}
export interface WutheringWorkspace {
  training?: TrainingPlan[]
  inventory?: Record<string,number>
  library: CombatLibrary
  defaultTeamId: string
  residentTeamId: string
  hotkeys?: string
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
  if (Object.entries(data.inventory ?? {}).some(([name,n])=> !materialName(name) || !validAmount(n))) return '库存须为非负整数。'
  const plans = data.training ?? []
  const ids = new Set(plans.map(p => p.id))
  if (ids.size !== plans.length || plans.some(p => !p.id)) return '培养方案编号重复或缺失。'
  const names = new Set<string>()
  for (const [i, plan] of plans.entries()) {
    if (!plan.name.trim() || names.has(plan.name.trim()) || plan.name.length > 40) return '请检查第 ' + (i+1) + ' 个培养方案的名称，名称不能为空或重复。'
    if (plan.dailyLimit !== undefined && !validField('dailyLimit',plan.dailyLimit,0)) return '每日培养上限须在 0–240 之间。'
    if (plan.estimate && !validEstimate(plan.estimate)) return '请检查「'+plan.name+'」的等级范围及额外材料数量。'
    names.add(plan.name.trim())
    if (!validField('targetCharacter', plan.targetCharacter, '') || plan.targetCharacter.trim() !== plan.targetCharacter ||
        !validField('category', plan.category, '') || !validField('runs', plan.runs, 1) ||
        !validField('reserveWaveplates', plan.reserveWaveplates, 0) || !validField('waveplateLimit', plan.waveplateLimit, 60) ||
        plan.waveplateLimit < (plan.category === '声骸套装梦魇巢穴' ? 0 : plan.category === '声骸套装无音区' ? 60 : 40)) return '请检查「' + plan.name + '」的培养目标、次数和波片上限。'
  }
  const keys = data.hotkeys ?? 'EQRF'
  const actions = ['共鸣技能', '声骸', '共鸣解放', '交互']
  if (!/^[A-Z]{4}$/.test(keys) || /[WASD]/.test(keys)) return '按键须为 A–Z，不能使用移动键。'
  for (const [i, k] of Array.from(keys).entries()) {
    if (keys.indexOf(k) !== i) return actions[i] + '和' + actions[keys.indexOf(k)] + '不能同时使用 ' + k
  }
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
  if (task.id === 'claim-daily') Object.assign(params, { autoNavigate: true, claimGoals: data.claimGoals, claimMilestones: data.claimMilestones })
  if (params.combat && data.defaultTeamId) params.combat = teamCombat(data.library, data.defaultTeamId)
  return params
}

export type Bindings = Record<string, Record<string, string>>

export function trainingParams(plan: TrainingPlan) {
  const { targetCharacter, category, runs, waveplateLimit, reserveWaveplates, untilDaily } = plan
  return { targetCharacter, category, runs, waveplateLimit, reserveWaveplates, untilDaily, selectTarget: !!targetCharacter && !!plan.selectTarget, dailyLimit: plan.dailyLimit ?? 0 }
}

export function bindPlans(config: Profile['config'], workspace: WutheringWorkspace) {
  const { library, training } = workspace
  const bindings = config.teamBindings as Bindings | undefined
  if (!bindings || !Array.isArray(config.tasks)) return config
  const tasks = config.tasks.map(row => {
    const params = { ...row.params }
    for (const [key, id] of Object.entries(bindings[row.id] ?? {})) {
      if (key === 'training') {
        const plan = training?.find(p => p.id === id)
        if (row.taskId !== 'cultivation' || !plan) throw Error('仍有任务引用已移除的培养方案，请先解除关联。')
        Object.assign(params, trainingParams(plan))
        continue
      }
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
