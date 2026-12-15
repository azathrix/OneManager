interface TaskNotes {
  page: string
  effects: string
}

const readOnly = '只读取画面，无资源消耗'
const noWaveplates = '不消耗波片'
const dailyPage = '索拉指南的活跃度页'
export const notes: Record<string, TaskNotes> = {
  'probe-window': { page: '已打开的鸣潮窗口，可要求停在活跃度页', effects: readOnly },
  'inspect-daily': { page: dailyPage, effects: readOnly },
  'review-rewards': { page: dailyPage, effects: readOnly },
  'claim-daily': {
    page: '大世界、索拉指南或活跃度页。关闭自动导航时须先打开活跃度页',
    effects: '领取已达成的日常奖励，不消耗波片',
  },
  'return-world': { page: '挑战结算、索拉指南、终端或已处理的福利页', effects: noWaveplates },
  'auto-login': {
    page: '保留登录状态的客户端登录页，或已打开的大世界、索拉指南',
    effects: '进入当前账号并核实就绪，不消耗游戏资源',
  },
  'skip-dialog': { page: '出现明确跳过按钮的剧情画面', effects: '跳过剧情，不消耗游戏资源' },
  'fast-travel': { page: '地图内已选中传送信标', effects: noWaveplates },
  'auto-pickup': { page: '大世界内有可识别的拾取提示', effects: noWaveplates },
  'auto-combat': { page: '大世界或挑战中可识别敌方状态的画面', effects: '不消耗波片，按配置使用技能' },
  'reset-mouse': { page: '大世界', effects: '调整游戏内光标位置，不消耗资源' },
  'continuous-assist': {
    page: '通常从大世界起步。登录、对话和传送需要各自对应的画面',
    effects: '不消耗波片，按配置执行辅助动作',
  },
  'tacet': { page: '大世界或索拉指南的无音区列表', effects: '每领一次奖励消耗 60 波片，受任务内上限约束' },
  'forgery': { page: '大世界或索拉指南的凝素领域列表', effects: '每领一次奖励消耗 40 波片，受任务内上限约束' },
  'simulation': { page: '大世界或索拉指南的模拟领域列表', effects: '每领一次奖励消耗 40 波片，受任务内上限约束' },
  'cultivation': { page: '大世界或索拉指南的培养目标', effects: '按培养方向和单次消耗核算，受波片及次数上限约束' },
  'nightmare-nest': { page: '大世界或索拉指南中的梦魇祓除、残象聚落入口', effects: '吸收声骸，不消耗波片。短距离接近默认关闭' },
  'farm-echo': {
    page: '当前首领附近，或索拉指南中的讨伐强敌、周本或特殊梦魇入口',
    effects: '仅刷取声骸，不消耗波片或周本领奖次数',
  },
  'whimpering-wastes': { page: '在冥歌海墟中配好两队并进入挑战', effects: '根据上下半场切换战斗方案，不调整游戏内编队，不领取奖励' },
  'weekly-garden': { page: '大世界、索拉指南或周常乐园主页', effects: '不消耗波片，默认关闭每周奖励领取' },
  'claim-mail': { page: '大世界、终端或邮件页', effects: '领取完整标题匹配的邮件附件，不删除邮件' },
  'claim-all-mail': { page: '大世界、终端或显示批量领取按钮的邮件列表', effects: '领取全部可领附件，不删除邮件' },
  'claim-monthly-card': { page: '已购月卡的当日领取画面', effects: '领取当日月卡奖励，不购买月卡' },
  'claim-battle-pass': { page: '大世界、终端或先约电台', effects: '仅领取免费奖励，不购买等级' },
  'use-daily-echo-box': { page: dailyPage, effects: '消耗 1 个指定的库存声骸箱' },
  'merge-discarded-echoes': { page: '标准融合页，须开启弃置筛选', effects: '每批消耗 100 个已弃置声骸，受批数上限约束' },
  'enhance-echoes': { page: '已选中的声骸强化页，或已核对筛选范围的未强化声骸列表', effects: '消耗强化材料，可按配置锁定或标记弃置' },
  'reconstruct-echo-primary': { page: '主音重构页，提前选好未锁定声骸及目标主属性', effects: '每个消耗 1 个调频仪' },
}
