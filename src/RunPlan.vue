<script setup lang="ts">
import { computed } from 'vue'
import { game, type Item, type Plugin } from './model'
import { fields as wutheringFields } from './plugins/wutheringFields'

import { rotationActions, type RotationStep } from './plugins/combatLibrary'

const props = defineProps<{ items: Item[]; plugins: Plugin[] }>()
const zenlessFields: Record<string, string> = {
  gamePath: '游戏客户端路径', sampleIntervalMs: '识别间隔（毫秒）', requireHandbook: '要求快捷手册',
}

function parameters(gameId: string, config: Record<string, unknown> = {}) {
  return Object.entries(config).flatMap(([key, value]) => {
    if (gameId === 'wuthering-waves' && ['flowVersion', 'teamBindings'].includes(key)) return []
    if (gameId === 'wuthering-waves' && key === 'useLiberation' && config.combat && typeof config.combat === 'object' &&
      ('useLiberation' in config.combat || ('rotation' in config.combat && Array.isArray(config.combat.rotation) && config.combat.rotation.length))) return []
    if (gameId === 'wuthering-waves' && ['combat', 'firstCombat', 'secondCombat'].includes(key) && value && typeof value === 'object') {
      const prefix = key === 'firstCombat' ? '上半场 · ' : key === 'secondCombat' ? '下半场 · ' : ''
      const custom = 'rotation' in value && Array.isArray(value.rotation) && value.rotation.length > 0
      return Object.entries(value).filter(([field]) => !custom || ['rotation', 'teamCharacters'].includes(field)).map(([field, setting]) => ({
        key: key + '-' + field, label: prefix + (field === 'rotation' ? '战斗轴' : wutheringFields[field]?.label ?? field),
        value: field === 'rotation' && Array.isArray(setting) ? setting.map((step: RotationStep) =>
          step.slot + ' 号位 ' + rotationActions[step.action] + ' ' + step.ms + 'ms').join(' → ') || '智能战斗' : format(setting),
      }))
    }
    if (gameId === 'wuthering-waves' && key === 'accounts' && Array.isArray(value)) {
      return value.map((card, i) => ({ key: 'card-' + i, label: '账号 ' + (i+1), value: accountSummary(card, config) }))
    }
    return [{
    key, label: (gameId === 'wuthering-waves' ? wutheringFields[key]?.label :
      gameId === 'zenless-zone-zero' ? zenlessFields[key] : undefined) ?? key,
    value: format(value),
    }]
  })
}

function accountSummary(card: Record<string, unknown>, shared: Record<string, unknown>) {
  const rewards = card.useShared ? shared : card
  const labels = [card.useShared ? '共用设置' : '独立设置', rewards.claimGoals && '任务活跃度', rewards.claimMilestones && '里程碑'].filter(Boolean)
  const plugin = props.plugins.find(p => p.gameId === 'wuthering-waves')
  if (Array.isArray(card.tasks)) {
    for (const row of card.tasks) {
      const task = plugin?.tasks.find(t => t.id === row.taskId)
      const options = parameters('wuthering-waves', row.params).map(({label, value}) => label + ' ' + value)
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

const entries = computed(() => props.items.map(item => {
  const plugin = props.plugins.find(p => p.gameId === item.gameId)
  const { tasks, ...settings } = item.config ?? {}
  const rows: { taskId?: string; params?: Record<string, unknown> }[] = Array.isArray(tasks) ? tasks.filter(row => row.enabled !== false) : [{ taskId: item.taskId }]
  return {
    id: item.gameId,
    title: plugin?.name ?? game(item.gameId).title,
    profile: item.profileName,
    launch: item.launchOnDemand && !(item.gameId === 'wuthering-waves' &&
      rows.find(row => !['probe-window', 'inspect-daily', 'review-rewards'].includes(row.taskId ?? ''))?.taskId === 'whimpering-wastes'),
    settings: parameters(item.gameId, settings),
    steps: rows.map(row => {
      const task = plugin?.tasks.find(t => t.id === row.taskId)
      return { name: task?.name ?? row.taskId, description: task?.description, params: parameters(item.gameId, row.params) }
    }),
  }
}))
</script>

<template>
  <ol class="games">
    <li v-for="(entry, i) in entries" :key="entry.id + ':' + i">
      <b>{{ entry.title }} · {{ entry.profile }}</b>
      <small v-if="entry.launch" data-testid="confirmed-launch">未打开时启动游戏一次，已打开时直接连接。启动时可能显示系统授权窗口。</small>
      <dl v-if="entry.settings.length">
        <div v-for="setting in entry.settings" :key="setting.key">
          <dt>{{ setting.label }}</dt><dd>{{ setting.value }}</dd>
        </div>
      </dl>
      <ol class="steps">
        <li v-for="(step, i) in entry.steps" :key="i" data-testid="confirmed-task">
          <strong>{{ step.name }}</strong>
          <small v-if="step.description">{{ step.description }}</small>
          <dl v-if="step.params.length">
            <div v-for="param in step.params" :key="param.key">
              <dt>{{ param.label }}</dt><dd>{{ param.value }}</dd>
            </div>
          </dl>
        </li>
      </ol>
    </li>
  </ol>
</template>

<style scoped>
.games { margin: 0; padding: 12px 14px 12px 36px; background: #f6f8fb; border: 1px solid var(--line); border-radius: 8px; }
.games > li + li { margin-top: 14px; }
.steps { margin: 8px 0 0; padding-left: 22px; }
.steps li + li { margin-top: 7px; }
small { display: block; line-height: 1.5; margin-top: 3px; }
dl { display: flex; flex-wrap: wrap; gap: 4px 16px; margin: 4px 0 0; font-size: 12px; }
dl div { display: flex; gap: 7px; min-width: 0; }
dt { color: var(--muted); flex-shrink: 0; }
dd { margin: 0; overflow-wrap: anywhere; user-select: text; }
</style>
