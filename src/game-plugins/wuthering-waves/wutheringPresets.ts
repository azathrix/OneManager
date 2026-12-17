import type { TablePreset } from '../sdk/types'

type GoalPreset = Pick<TablePreset, 'id' | 'name' | 'tasks' | 'options' | 'review'>

export const functionalPresets: GoalPreset[] = [
  { id: 'daily', name: '日常', tasks: ['claim-daily'] },
  {
    id: 'daily-rewards', name: '日常与福利',
    tasks: ['claim-daily', 'claim-all-mail', 'claim-battle-pass'],
    review: '领取全部邮件附件和免费电台奖励',
  },
  {
    id: 'daily-tacet', name: '无音区日常', tasks: ['tacet', 'claim-daily'],
    review: '刷 1 次无音区，最多消耗 60 波片',
  },
  {
    id: 'daily-forgery', name: '凝素日常', tasks: ['forgery', 'claim-daily'],
    review: '刷 1 次凝素领域，最多消耗 40 波片',
  },
  {
    id: 'daily-simulation', name: '按需补日常', tasks: ['simulation', 'claim-daily'],
    options: { simulation: { untilDaily: true } },
    review: '仅在日常未达标时刷 1 次贝币，最多消耗 40 波片',
  },
  {
    id: 'available-tacet', name: '剩余波片刷无音区', tasks: ['tacet'],
    options: { tacet: { useAvailable: true, runs: 4, waveplateLimit: 240 } },
    review: '按当前可用波片刷取，最多 4 次、240 波片。可在保存前设置保留量',
  },
  {
    id: 'daily-dynamic', name: '动态补日常', tasks: ['simulation', 'claim-daily'],
    options: { simulation: { untilDaily: true, runs: 5, waveplateLimit: 200 } },
    review: '逐轮核对活跃度和今日波片进度，达标即停。最多刷 5 次贝币，消耗不超过 200 波片',
  },
  {
    id: 'cultivation-check', name: '查看培养缺口', tasks: ['cultivation'],
    options: { cultivation: { previewOnly: true, category: '聚落 → 突破 → 技能 → 无音区' } },
  },
  {
    id: 'daily-cultivation', name: '培养日常', tasks: ['cultivation', 'claim-daily'],
    options: { cultivation: { untilDaily: true } },
    review: '跟随游戏内的共鸣者突破目标，日常未达标时最多刷 1 次，最多消耗 60 波片',
  },
  {
    id: 'weekly', name: '周常', tasks: ['weekly-garden'],
    review: '挑战周常乐园，最多 10 分钟，默认不领取周奖励',
  },
  { id: 'wastes', name: '冥歌海墟', tasks: ['whimpering-wastes'] },
]
