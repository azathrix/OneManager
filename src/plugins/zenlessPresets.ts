import type { TablePreset } from './wutheringPresets'

export const zenlessPresets: TablePreset[] = [
  {
    id: 'read-only',
    name: '只读检查',
    tasks: ['check-window'],
    options: { 'check-window': { requireHandbook: true } },
    page: '在已打开的绝区零国服客户端中打开快捷手册。',
    effects: '连续识别两帧快捷手册画面。',
    limits: '简体中文、16:9 窗口，待实机验收。',
  },
  {
    id: 'daily',
    name: '日常',
    tasks: ['check-window', 'open-errands', 'claim-engagement'],
    options: { 'check-window': { requireHandbook: true } },
    page: '在已打开的绝区零国服客户端中打开快捷手册。',
    effects: '检查画面，切换到日常，尝试领取今日最大活跃度奖励。',
    limits: '遇到奖励预览时跳过，无法核实领取结果时停止。整个流程待实机验收。',
    review: '我已打开快捷手册，并确认任务表包含活跃度领奖操作',
  },
]
