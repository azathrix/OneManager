export const wutheringPresets = [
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
    page: '从已打开的鸣潮大世界、索拉指南或活跃度页开始。',
    effects: '自动进入活跃度页，只领取已达成的任务活跃度和里程碑奖励，消耗波片为 0。',
    limits: '实机曾确认五档均已领取，待领取样本及自动导航仍待验证。',
  },
  {
    id: 'weekly',
    name: '周常',
    tasks: ['probe-window', 'weekly-garden'],
    page: '从索拉指南的周期挑战或周常乐园开始。',
    effects: '最多运行 10 分钟，可能进入乐园挑战及战斗，达到周积分上限时停止。默认关闭周奖励领取。',
    limits: '已有离线覆盖，入口、祝福选择和实机战斗仍待验证。',
    review: '我已核对周常乐园的任务范围和运行上限',
  },
]
