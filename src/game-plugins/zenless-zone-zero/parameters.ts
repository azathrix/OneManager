const labels: Record<string, string> = {
  gamePath: '游戏客户端路径',
  sampleIntervalMs: '识别间隔（毫秒）',
  requireHandbook: '要求快捷手册',
}

function format(value: unknown) {
  if (typeof value === 'boolean') return value ? '是' : '否'
  if (typeof value === 'string') return value || '未设置'
  return JSON.stringify(value) ?? '未设置'
}

export function parameters(config: Record<string, unknown>) {
  return Object.entries(config).map(([key, value]) => ({ key, label: labels[key] ?? key, value: format(value) }))
}
