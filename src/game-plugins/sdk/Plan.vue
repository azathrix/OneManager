<script setup lang="ts">
import { computed } from 'vue'
import type { Item, Plugin, SchemaField } from '../../model'
import { fieldText, fieldVisible } from '../../plugins/SchemaField.vue'
import type { PluginUI } from './types'

type Presentation = Pick<PluginUI, 'parameters' | 'canLaunch'>
const props = defineProps<{
  items: Item[]
  plugins: Plugin[]
  ui?: Presentation
  uiFor?: (plugin: Plugin) => Presentation | undefined
}>()

function privateField(key: string) {
  return /^(loginHint|password|accessToken|refreshToken|secret)$/i.test(key)
}
function format(value: unknown) {
  if (typeof value === 'boolean') return value ? '是' : '否'
  if (typeof value === 'string') return value || '未设置'
  return JSON.stringify(value, (key, field) => privateField(key) ? undefined : field) ?? '未设置'
}

const entries = computed(() => props.items.map(item => {
  const plugin = props.plugins.find(p => p.gameId === item.gameId)
  const ui = (plugin && props.uiFor?.(plugin)) ?? props.ui
  function parameters(config: Record<string, unknown> = {}, schema?: SchemaField[]) {
    if (plugin && ui?.parameters) return ui.parameters(config, plugin)
    // 无专属界面时按 paramsSchema 显示中文标签，跳过隐藏字段；未声明的键仍按原样显示。
    if (schema?.length) {
      const known = new Set(schema.map(field => field.key))
      return [
        ...schema.filter(field => fieldVisible(field, config) && Object.hasOwn(config, field.key))
          .map(field => ({ key: field.key, label: field.label || field.key, value: fieldText(field, config[field.key]) })),
        ...Object.entries(config).filter(([key]) => !known.has(key) && !privateField(key))
          .map(([key, value]) => ({ key, label: key, value: format(value) })),
      ]
    }
    return Object.entries(config).filter(([key]) => !privateField(key))
      .map(([key, value]) => ({ key, label: key, value: format(value) }))
  }
  const { tasks, ...settings } = item.config ?? {}
  const rows: { taskId?: string; params?: Record<string, unknown> }[] = Array.isArray(tasks) ? tasks.filter(row => row.enabled !== false) : [{ taskId: item.taskId }]
  return {
    id: item.gameId,
    title: plugin?.name ?? item.gameId,
    profile: item.profileName,
    launch: item.launchOnDemand && (ui?.canLaunch?.(item) ?? true),
    settings: parameters(settings),
    steps: rows.map(row => {
      const task = plugin?.tasks.find(t => t.id === row.taskId)
      return { name: task?.name ?? row.taskId, description: task?.description, params: parameters(row.params, task?.paramsSchema) }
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
