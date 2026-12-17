import { combatCharacters, validField } from './wutheringFields'

export { combatCharacters }
export const combatSlots = [1, 2, 3] as const
export const rotationActions = {
  basic: '普攻', heavy: '重击', skill: '共鸣技能', echo: '声骸技能',
  ultimate: '共鸣解放', jump: '跳跃', dodge: '闪避', wait: '等待',
  holdskill: '长按共鸣技能', holdultimate: '长按解放', heavyskill: '重击时施放技能', heavyultimate: '重击时施放解放',
  waitforte: '等回路满', waitconcerto: '等协奏满', waitskill: '等技能冷却结束',
  waitecho: '等声骸冷却结束', waitultimate: '等解放冷却结束',
} as const
export const maxRotationSteps = 32
export const minRotationMs = 80
export const maxRotationMs = 5000

type CombatCharacter = typeof combatCharacters[number]
type CombatSlot = typeof combatSlots[number]

export interface RotationStep {
  slot: CombatSlot
  action: keyof typeof rotationActions
  ms: number
}

export interface CombatTeam {
  id: string
  name: string
  characters: [CombatCharacter, CombatCharacter, CombatCharacter]
  healerSlot: 0 | CombatSlot
  strategyId: string
}

const settingsDefaults = {
  useResonanceSkill: true,
  useLiberation: false,
  useEchoSkill: false,
  rotateTeam: false,
  healBelowPercent: 40,
  heavyAttackMs: 0,
}

export const combatDefaults: Record<string, unknown> = { ...settingsDefaults, autoTarget: false, useProfiles: false, teamCharacters: '', healerSlot: 0 }

type CombatSettings = typeof settingsDefaults

export interface CombatStrategy extends CombatSettings {
  autoTarget?: boolean
  id: string
  name: string
  mode: 'smart' | 'custom'
  rotation: RotationStep[]
}

export interface CombatLibrary {
  teams: CombatTeam[]
  strategies: CombatStrategy[]
}

export function createStrategy(id: string, name: string): CombatStrategy {
  return { id, name, ...settingsDefaults, mode: 'smart', rotation: [] }
}

export function initialLibrary(): CombatLibrary {
  return {
    teams: [{ id: 'example-team', name: '安可开荒队', characters: ['安可', '维里奈', '散华'], healerSlot: 2, strategyId: 'smart-combat' }],
    strategies: [
      { ...createStrategy('smart-combat', '智能战斗'), rotateTeam: true },
      {
        ...createStrategy('example-rotation', '示例 · 增益与输出'), useEchoSkill: true, rotateTeam: true, mode: 'custom',
        rotation: [
          { slot: 2, action: 'skill', ms: 650 },
          { slot: 3, action: 'skill', ms: 600 },
          { slot: 1, action: 'skill', ms: 600 },
          { slot: 1, action: 'echo', ms: 900 },
          { slot: 1, action: 'basic', ms: 350 },
        ],
      },
    ],
  }
}

export function teamCombat(library: CombatLibrary, id: string): Record<string, unknown> | undefined {
  const team = library.teams.find(item => item.id === id)
  const strategy = team && library.strategies.find(item => item.id === team.strategyId)
  if (!team || !strategy) return
  return {
    useResonanceSkill: strategy.useResonanceSkill,
    useLiberation: strategy.useLiberation,
    useEchoSkill: strategy.useEchoSkill,
    rotateTeam: strategy.rotateTeam,
    ...(strategy.mode === 'smart' && strategy.autoTarget ? { autoTarget: true } : {}),
    healBelowPercent: strategy.healBelowPercent,
    heavyAttackMs: strategy.heavyAttackMs,
    ...(strategy.mode === 'smart' && team.characters.some(name => name !== '通用') ? { useProfiles: true } : {}),
    teamCharacters: team.characters.join('，'),
    healerSlot: team.healerSlot,
    rotation: strategy.mode === 'custom' ? strategy.rotation.map(({ slot, action, ms }) => ({ slot, action, ms })) : [],
  }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return Boolean(value && typeof value === 'object' && !Array.isArray(value))
}

function validName(value: unknown): value is string {
  return typeof value === 'string' && Boolean(value.trim()) && Array.from(value).length <= 40 && !/\p{Cc}/u.test(value)
}

function validId(value: unknown, seen: Set<string>): value is string {
  if (typeof value !== 'string' || !value.trim() || /\p{Cc}/u.test(value) || seen.has(value)) return false
  seen.add(value)
  return true
}

function validRotationStep(step: unknown): step is RotationStep {
  return isRecord(step) && combatSlots.some(slot => slot === step.slot) && typeof step.action === 'string' &&
    Object.hasOwn(rotationActions, step.action) && typeof step.ms === 'number' && Number.isInteger(step.ms) &&
    step.ms >= minRotationMs && step.ms <= maxRotationMs
}

export function validRotation(value: unknown): value is RotationStep[] {
  return Array.isArray(value) && value.length <= maxRotationSteps &&
    value.every((step: unknown) => validRotationStep(step) && Object.keys(step).length === 3)
}

export function libraryIssue(library: unknown): string {
  if (!isRecord(library) || !Array.isArray(library.teams) || !Array.isArray(library.strategies)) return '配置须包含队伍和战斗方案列表。'
  const strategies = new Map<string, Record<string, unknown>>()
  const strategyIds = new Set<string>()
  for (const [index, strategy] of library.strategies.entries()) {
    if (!isRecord(strategy) || !validId(strategy.id, strategyIds)) return `第 ${index + 1} 个战斗方案 ID 无效或重复。`
    if (!validName(strategy.name)) return `第 ${index + 1} 个战斗方案须填写 1–40 个字符的名称。`
    if (!Object.entries(settingsDefaults).every(([key, value]) => validField(key, strategy[key], value))) return `「${strategy.name}」的战斗参数超出范围或缺失。`
    if (strategy.autoTarget !== undefined && typeof strategy.autoTarget !== 'boolean') return '自动锁敌开关无效。'
    if (Number(strategy.heavyAttackMs) > 0 && Number(strategy.heavyAttackMs) < 200) return `「${strategy.name}」的重击时长须为 0 或 200–1500 毫秒。`
    if (strategy.mode !== 'smart' && strategy.mode !== 'custom') return `「${strategy.name}」的战斗模式无效。`
    if (!Array.isArray(strategy.rotation) || strategy.rotation.length > maxRotationSteps || (strategy.mode === 'custom' && !strategy.rotation.length)) {
      return `「${strategy.name}」的自定义轴须有 1–${maxRotationSteps} 个动作。`
    }
    const invalidStep = strategy.rotation.findIndex(step => !validRotationStep(step))
    if (invalidStep >= 0) return `「${strategy.name}」第 ${invalidStep + 1} 步的角色位、动作或时长无效。时长须为 ${minRotationMs}–${maxRotationMs} 毫秒。`
    strategies.set(strategy.id, strategy)
  }
  const teamIds = new Set<string>()
  for (const [index, team] of library.teams.entries()) {
    if (!isRecord(team) || !validId(team.id, teamIds)) return `第 ${index + 1} 支队伍 ID 无效或重复。`
    if (!validName(team.name)) return `第 ${index + 1} 支队伍须填写 1–40 个字符的名称。`
    if (!Array.isArray(team.characters) || team.characters.length !== 3 ||
        !team.characters.every(name => combatCharacters.some(character => character === name))) return `「${team.name}」须选择三个有效的角色位。`
    if (team.healerSlot !== 0 && !combatSlots.some(slot => slot === team.healerSlot)) return `「${team.name}」的治疗位无效。`
    const strategy = typeof team.strategyId === 'string' && strategies.get(team.strategyId)
    if (!strategy) return `请为「${team.name}」选择战斗方案。`
    if (team.healerSlot && !strategy.useResonanceSkill && !strategy.useLiberation) return `「${team.name}」有治疗位，请在所选方案中开启共鸣技能或共鸣解放。`
  }
  return ''
}
