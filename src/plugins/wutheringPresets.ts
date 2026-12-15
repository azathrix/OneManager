export interface TablePreset {
  id: string
  name: string
  tasks: string[]
  options?: Record<string, Record<string, unknown>>
  page: string
  effects: string
  limits: string
  review?: string
}

export const wutheringPresets: TablePreset[] = [
  {
    id: 'read-only',
    name: '只读检查',
    tasks: ['probe-window', 'inspect-daily', 'review-rewards'],
    page: '先打开鸣潮索拉指南的活跃度页。',
    effects: '读取后台画面、活跃度和领奖状态。',
    limits: '简体中文、16:9 窗口。只能核对画面明确显示的领取状态。',
  },
  {
    id: 'daily',
    name: '日常',
    tasks: ['probe-window', 'claim-daily', 'review-rewards'],
    page: '自动进入游戏，也可从大世界、索拉指南或活跃度页开始。',
    effects: '自动进入活跃度页，只领取已达成的任务活跃度和里程碑奖励，消耗波片为 0。',
    limits: '未能确认领取结果时停止，不重复点击。',
  },
  {
    id: 'daily-rewards',
    name: '日常与福利',
    tasks: ['probe-window', 'claim-daily', 'review-rewards', 'return-world', 'claim-all-mail', 'return-world', 'claim-battle-pass', 'return-world'],
    page: '鸣潮大世界、索拉指南或活跃度页，终端中须有明确的邮件和先约电台入口。',
    effects: '领取日常、全部可领邮件附件和免费电台奖励，按步骤返回大世界。不会删除邮件或购买等级。',
    limits: '若没有明确的批量领取按钮、回执或返回入口，会停止后续步骤。',
    review: '我确认要领取全部邮件附件和免费电台奖励',
  },
  {
    id: 'login-daily',
    name: '登录与日常',
    tasks: ['auto-login', 'claim-daily', 'review-rewards', 'return-world'],
    page: '自动启动并使用客户端已登录的账号，可从登录页或大世界开始。',
    options: { 'auto-login': { durationSeconds: 120 } },
    effects: '等待进入游戏，领取已达成日常，核对后返回大世界。不会切换账号或消耗波片。',
    limits: '须手动处理更新、验证码和授权弹窗。登录时限可在任务行内调整。',
  },
  {
    id: 'daily-simulation',
    name: '按需补日常',
    tasks: ['probe-window', 'simulation', 'return-world', 'claim-daily', 'review-rewards'],
    options: { simulation: { untilDaily: true } },
    page: '从鸣潮大世界、索拉指南或活跃度页开始。',
    effects: '有日常缺口时至多挑战 1 次贝币模拟领域，消耗上限 40 波片。随后返回大世界，领取并复核日常。',
    limits: '无法确认日常进度或结算时停止。',
    review: '我已核对挑战目标和 40 波片的消耗上限',
  },
  {
    id: 'assist',
    name: '探索辅助',
    tasks: ['probe-window', 'continuous-assist'],
    options: { 'continuous-assist': { autoLogin: false, skipDialog: false, pickUpEchoes: true } },
    page: '从鸣潮大世界开始。',
    effects: '运行 60 秒，拾取可识别的物品和声骸。默认关闭战斗、传送和跳过剧情。',
    limits: '可在任务参数中调整时长和名单。运行期间占用调度队列。',
  },
  {
    id: 'combat',
    name: '战斗辅助',
    tasks: ['probe-window', 'auto-combat'],
    page: '从大世界或已进入的挑战开始，画面中须能识别敌人和战斗界面。',
    effects: '限时 30 秒，使用当前角色普攻和共鸣技能。默认关闭重击、轮换、治疗与解放，不领取挑战奖励。',
    limits: '不寻路，不消耗波片。请核对技能键位和三人队顺序。',
    review: '我已核对战斗操作和运行时长',
  },
  {
    id: 'weekly',
    name: '周常',
    tasks: ['probe-window', 'weekly-garden'],
    page: '从大世界或索拉指南开始，可接在日常复核后。',
    effects: '最多运行 10 分钟，可能进入乐园挑战及战斗，达到周积分上限时停止。默认关闭周奖励领取。',
    limits: '调度中心可设置每天日常、周六追加此表。',
    review: '我已核对周常乐园的任务范围和运行上限',
  },
]

const functionalTasks: Record<string, string[]> = {
  daily: ['claim-daily'],
  'daily-rewards': ['claim-daily', 'claim-all-mail', 'claim-battle-pass'],
  'daily-simulation': ['simulation', 'claim-daily'],
  weekly: ['weekly-garden'],
}

export const functionalPresets: TablePreset[] = wutheringPresets
  .filter(preset => Object.hasOwn(functionalTasks, preset.id))
  .map(preset => ({ ...preset, tasks: functionalTasks[preset.id] }))

functionalPresets.push({
  id: 'wastes', name: '冥歌海墟', tasks: ['whimpering-wastes'],
  page: '在游戏内完成编队并进入挑战。请为上、下半场分别选择队伍。',
  effects: '按照场次使用各自的战斗方案，默认最多运行 10 分钟。',
  limits: '队伍栏位需与实际角色顺序一致。无法确认挑战画面时停止，不代选角色或领取奖励。',
})
