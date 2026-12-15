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
    id: 'weekly', name: '周常', tasks: ['weekly-garden'],
    review: '挑战周常乐园，最多 10 分钟，默认不领取周奖励',
  },
  { id: 'wastes', name: '冥歌海墟', tasks: ['whimpering-wastes'] },
]
