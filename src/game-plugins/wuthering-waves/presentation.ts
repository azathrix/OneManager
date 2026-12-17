import type { Item, Plugin } from '../../model'
import { fields as wutheringFields } from './wutheringFields'
import { rotationActions, type RotationStep } from './combatLibrary'

function parameters(config: Record<string, unknown>, plugin: Plugin) {
  return Object.entries(config).flatMap(([key, value]) => {
    if (key === 'executionScope') return []
    if (key === 'deduplicateExtras' || key === 'closeAfterRun') return value ? [{ key, label: '同轮调度', value: key === 'closeAfterRun' ? '结束后请求退出本轮启动的鸣潮' : '相同日常与追加任务去重' }] : []
    if (config.previewOnly && !['category','targetCharacter','previewOnly'].includes(key)) return []
    if (key === 'guideIndex' && config.dungeonName) return []
    if (['flowVersion', 'teamBindings', 'sampleIntervalMs'].includes(key) || (key === 'autoNavigate' && value === true)) return []
    if (key === 'useLiberation' && config.combat && typeof config.combat === 'object' &&
      ('useLiberation' in config.combat || ('rotation' in config.combat && Array.isArray(config.combat.rotation) && config.combat.rotation.length))) return []
    if (['combat', 'firstCombat', 'secondCombat'].includes(key) && value && typeof value === 'object') {
      const prefix = key === 'firstCombat' ? '上半场 · ' : key === 'secondCombat' ? '下半场 · ' : ''
      const custom = 'rotation' in value && Array.isArray(value.rotation) && value.rotation.length > 0
      return Object.entries(value).filter(([field]) => !custom || ['rotation', 'teamCharacters'].includes(field)).map(([field, setting]) => ({
        key: key + '-' + field, label: prefix + (field === 'rotation' ? '战斗轴' : wutheringFields[field]?.label ?? field),
        value: field === 'rotation' && Array.isArray(setting) ? setting.map((step: RotationStep) =>
          step.slot + ' 号位 ' + rotationActions[step.action] + ' ' + step.ms + 'ms').join(' → ') || '智能战斗' : format(setting),
      }))
    }
    if (key === 'accounts' && Array.isArray(value)) {
      return value.map((card, i) => ({ key: 'card-' + i, label: '账号 ' + (i+1), value: accountSummary(card, config, plugin) }))
    }
    return [{
    key, label: wutheringFields[key]?.label ?? key,
    value: format(value),
    }]
  })
}

function accountSummary(card: Record<string, unknown>, shared: Record<string, unknown>, plugin: Plugin) {
  const rewards = card.useShared ? shared : card
  const labels = [card.useShared ? '共用设置' : '独立设置', rewards.claimGoals && '任务活跃度', rewards.claimMilestones && '里程碑'].filter(Boolean)
  if (Array.isArray(card.tasks)) {
    for (const row of card.tasks) {
      const task = plugin?.tasks.find(t => t.id === row.taskId)
      const options = parameters(row.params, plugin).map(({label, value}) => label + ' ' + value)
      labels.push((task?.name ?? row.taskId) + '（' + options.join('，') + '）')
    }
  }
  return 'UID 尾号 ' + card.uidSuffix + ' · ' + labels.join(' → ')
}

function format(value: unknown) {
  if (typeof value === 'boolean') return value ? '是' : '否'
  if (typeof value === 'string') return value || '未设置'
  return JSON.stringify(value) ?? '未设置'
}

function canLaunch(item: Item) {
  const tasks = item.config?.tasks
  if (!Array.isArray(tasks)) return true
  const first = tasks.find(row => row.enabled !== false && !['probe-window', 'inspect-daily', 'review-rewards'].includes(row.taskId))
  return first?.taskId !== 'whimpering-wastes'
}

export const presentation = { parameters, canLaunch }
