import {
  AudioLines, Box, CalendarCheck, Coins, Crosshair, FlaskConical, Gem, Gift, Layers, Mail, Mails,
  Radio, Recycle, SlidersHorizontal, Sparkles, Swords, Trophy, type LucideIcon,
} from '@lucide/vue'

export const goalCategories = ['日常领奖', '材料刷取', '声骸收集', '周常挑战', '声骸养成'] as const

interface Goal {
  name: string
  category: typeof goalCategories[number]
  summary: string
  aliases: string
  icon: LucideIcon
}

export const goals: Readonly<Record<string, Goal>> = {
  'claim-daily': {
    name: '领取日常奖励', category: '日常领奖', summary: '领取已达成的活跃度与里程碑奖励',
    aliases: '日常 活跃度 领奖', icon: CalendarCheck,
  },
  'claim-mail': {
    name: '领取指定邮件附件', category: '日常领奖', summary: '领取指定标题邮件里的附件',
    aliases: '邮件领奖 邮箱 单封邮件', icon: Mail,
  },
  'claim-all-mail': {
    name: '领取全部邮件附件', category: '日常领奖', summary: '一次领取邮箱里所有可领附件',
    aliases: '邮件领奖 邮箱 一键领邮件 批量领邮件', icon: Mails,
  },
  'claim-monthly-card': {
    name: '领取月卡奖励', category: '日常领奖', summary: '领取已购月卡的当日奖励',
    aliases: '月卡领奖 月相观测卡', icon: Gift,
  },
  'claim-battle-pass': {
    name: '领取先约电台奖励', category: '日常领奖', summary: '领取当前可领的免费电台奖励',
    aliases: '先约电台 通行证 大月卡 战令 领奖', icon: Radio,
  },
  tacet: {
    name: '刷无音区', category: '材料刷取', summary: '收集无音区的声骸与养成资源',
    aliases: '刷材料 声骸经验 密音筒 调谐器', icon: AudioLines,
  },
  forgery: {
    name: '刷凝素领域', category: '材料刷取', summary: '获取武器突破与技能升级材料',
    aliases: '刷材料 凝素 元素 武器材料 技能材料', icon: FlaskConical,
  },
  simulation: {
    name: '刷模拟材料', category: '材料刷取', summary: '获取贝币或经验材料',
    aliases: '刷材料 模拟领域 共鸣者经验 武器经验', icon: Coins,
  },
  cultivation: {
    name: '刷培养材料', category: '材料刷取', summary: '按培养目标补齐所缺资源',
    aliases: '刷材料 培养目标 突破材料 养成材料', icon: Crosshair,
  },
  'nightmare-nest': {
    name: '刷梦魇巢穴', category: '声骸收集', summary: '收集指定巢穴的梦魇声骸',
    aliases: '梦魇祓除 残象聚落 梦魇声骸', icon: Layers,
  },
  'farm-echo': {
    name: '刷取 4C 声骸', category: '声骸收集', summary: '收集指定首领掉落的声骸',
    aliases: '刷声骸 4c声骸 首领 讨伐强敌', icon: Gem,
  },
  'use-daily-echo-box': {
    name: '使用日常声骸箱', category: '声骸收集', summary: '使用指定声骸箱完成对应日常目标',
    aliases: '开声骸箱 开箱 活跃度', icon: Box,
  },
  'weekly-garden': {
    name: '挑战周常乐园', category: '周常挑战', summary: '积累本周乐园挑战积分',
    aliases: '周常乐园 周积分', icon: Trophy,
  },
  'whimpering-wastes': {
    name: '挑战冥歌海墟', category: '周常挑战', summary: '用两支队伍完成上下半场挑战',
    aliases: '海墟 双队挑战 双队 上下半场', icon: Swords,
  },
  'merge-discarded-echoes': {
    name: '融合弃置声骸', category: '声骸养成', summary: '批量融合已标记弃置的声骸',
    aliases: '合并已弃置声骸 声骸融合 标准融合', icon: Recycle,
  },
  'enhance-echoes': {
    name: '强化并筛选声骸', category: '声骸养成', summary: '按词条标准筛出值得保留的声骸',
    aliases: '声骸强化筛选 调谐 强化 双暴 词条', icon: Sparkles,
  },
  'reconstruct-echo-primary': {
    name: '重构声骸主属性', category: '声骸养成', summary: '将所选声骸调整为目标主属性',
    aliases: '声骸主属性重构 主音重构 调频仪', icon: SlidersHorizontal,
  },
}

export function goalName(taskId: string): string {
  return Object.hasOwn(goals, taskId) ? goals[taskId].name : ''
}

export function goalCategory(taskId: string): string {
  return Object.hasOwn(goals, taskId) ? goals[taskId].category : ''
}
