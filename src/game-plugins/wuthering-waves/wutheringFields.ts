import routes from '../../../src-tauri/src/plugins/wuthering/routes.json'
import roster from '../../../src-tauri/src/plugins/wuthering/assist/combat/roster.json'

export const echoRoutes = routes

export const teamExample = '安可，维里奈，散华'
export const characterGroups = [
  { label: '主输出', role: 'main' },
  { label: '副输出', role: 'sub' },
  { label: '治疗与辅助', role: 'support' },
].map(({ label, role }) => ({
  label,
  names: roster.filter(entry => entry.role === role).map(entry => entry.name)
    .sort((a,b) => a.localeCompare(b, 'zh-CN')),
}))
characterGroups.push({label:'属性与特殊配置', names:[
  '漂泊者·衍射', '漂泊者·湮灭', '漂泊者·气动', '漂泊者·导电', '尤诺·6链', '洛可可·6链', '千咲·主输出', '锁冥·主输出',
]})
export const combatCharacters = ['通用', '自动识别', ...characterGroups.flatMap(group => group.names)]

interface Field {
  label: string
  min?: number
  max?: number
  choices?: string[]
  hint?: string
}

export const fields: Record<string, Field> = {
  gamePath: { label: '游戏客户端路径' },
  requireDailyPage: { label: '要求活跃度页' },
  minimumScore: { label: '最低活跃度', min: 0, max: 999 },
  sampleIntervalMs: { label: '识别间隔（毫秒）', min: 300, max: 3000 },
  timeoutSeconds: { label: '返回时限（秒）', min: 5, max: 60 },
  requireExplicitStatus: { label: '仅接受明确领取状态' },
  autoNavigate: { label: '从大世界或指南自动导航' },
  claimGoals: { label: '领取已完成任务的活跃度' },
  claimMilestones: { label: '领取已达成的里程碑奖励' },
  durationSeconds: { label: '辅助时长（秒）', min: 2, max: 3600 },
  destination: { label: '目的地', hint: '留空时允许当前已选信标' },
  pickUpEchoes: { label: '吸收声骸' },
  allowList: { label: '拾取白名单', max: 200, hint: '物品名以逗号分隔，留空不限制' },
  blockList: { label: '拾取黑名单', max: 200, hint: '优先排除，以逗号分隔' },
  useResonanceSkill: { label: '使用共鸣技能' },
  useLiberation: { label: '使用共鸣解放' },
  useEchoSkill: { label: '使用声骸技能' },
  heavyAttackMs: { label: '重击时长（毫秒）', min: 0, max: 1500, hint: '0 关闭，启用时填 200–1500。仅在确认战斗画面后按住左键' },
  rotateTeam: { label: '轮换队伍成员' },
  autoTarget: { label: '自动锁敌' },
  useProfiles: { label: '角色专属策略' },
  teamCharacters: { label: '队伍角色', hint: '按 1–3 号位填写，用逗号分隔。未适配的角色填「通用」，全队通用可留空' },
  healerSlot: { label: '治疗位', min: 0, max: 3, hint: '填 1–3 号位，0 关闭低血量切换' },
  healBelowPercent: { label: '治疗触发血量（%）', min: 1, max: 99 },
  autoLogin: { label: '自动登录' },
  skipDialog: { label: '跳过对话' },
  fastTravel: { label: '快速旅行' },
  autoPickup: { label: '自动拾取' },
  autoCombat: { label: '自动战斗' },
  resetMouse: { label: '鼠标复位' },
  byOutput: { label: '按指南标注的套装、区域、材料或产出查找' },
  dungeonName: { label: '副本或产出名称', hint: '默认匹配完整副本名。选择按产出查找后填写同一行标注的名称，须唯一匹配' },
  allNests: { label: '扫描全部残象聚落和梦魇祓除，只挑战进度为零的巢穴' },
  cardStartHour: {label:'月卡领取开始时间（时）',min:0,max:23},
  cardEndHour: {label:'结束时间（时）',min:0,max:23,hint:'按本地时间，可跨午夜。起止相同表示全天，结束整点不领取'},
  previewOnly: { label: '仅查看培养缺口', hint: '读取指南并写入运行报告，不进入挑战' },
  dailyLimit: { label:'每日共用培养上限', min:0, max:240, hint:'0 不参与。勾选该预算的培养任务共用消耗记录，本地 04:00 刷新' },
  selectTarget: { label: '允许在指南切换培养角色' },
  targetCharacter: { label: '培养共鸣者', hint: '留空跟随指南。默认核对当前角色，可单独允许切换' },
  doubleReward: { label: '余额和上限允许时双倍领取，按日常补足时仍用单倍' },
  useAvailable: { label: '按可用波片刷取，扣除保留量后仍受次数与波片上限限制' },
  reserveWaveplates: { label: '保留波片', min: 0, max: 240, hint: '0 表示不预留。启用后余额无法核实时停止领取' },
  guideIndex: { label: '指南列表序号', min: 1, max: 30, hint: '当前可见第一项为 1，超出可见范围再向下翻页' },
  runs: { label: '挑战次数上限', min: 1, max: 20 },
  waveplateLimit: { label: '波片总上限', min: 0, max: 240 },
  untilDaily: { label: '按日常进度补足，已达标时跳过' },
  material: { label: '材料', choices: ['共鸣者经验', '武器经验', '贝币'] },
  category: { label: '培养方向', choices: ['共鸣者突破材料', '技能升级材料', '声骸套装无音区', '声骸套装梦魇巢穴', '突破 → 技能', '聚落 → 突破 → 技能', '聚落 → 突破 → 技能 → 无音区'], hint: '组合方向共用次数与波片上限，按顺序补足缺口' },
  nestNames: { label: '巢穴名称', min: 1, max: 200, hint: '与游戏中显示的一致，最多 10 处，用逗号分隔' },
  approachTarget: { label: '短距离接近目标' },
  firstEchoOnly: { label: '只吸收一次' },
  boss: { label: '首领名称', min: 1, hint: '请填写游戏中显示的名称' },
  travelMode: { label: '首领入口', choices: ['当前位置', '讨伐强敌', '周本挑战', '特殊梦魇'] },
  bossLevel: { label: '挑战等级', min: 0, max: 100, hint: '0 表示沿用当前等级' },
  respawnSeconds: { label: '两次间隔（秒）', min: 0, max: 300 },
  maxMinutes: { label: '最长运行（分钟）', min: 1, max: 60 },
  claimRewards: { label: '领取每周奖励' },
  blessing: { label: '祝福偏好', choices: ['金色', '紫色', '第一项'] },
  minimumDiscarded: { label: '最低弃置数量', min: 100, max: 9999 },
  maxBatches: { label: '最多融合批数', min: 1, max: 10 },
  maxStages: { label: '最多强化阶段', min: 1, max: 5 },
  maxEchoes: { label: '最多处理声骸数', min: 1, max: 10, hint: '超过 1 件需要明确可读的筛选范围及未强化声骸。' },
  lockPassing: { label: '自动锁定达标声骸' },
  discardRejected: { label: '自动标记淘汰声骸为弃置' },
  requireFirstEffective: { label: '首条必须是有效词条' },
  requireEffectiveBeforeCrit: { label: '首次双暴词条前只接受有效词条' },
  minimumEffectiveStats: { label: '最低有效词条数', min: 1, max: 5 },
  effectiveStats: { label: '有效词条', min: 1, max: 180 },
  requireDoubleCrit: { label: '要求同时有暴击和暴击伤害' },
  minimumCombinedCritTenths: { label: '双暴最低分（十分位）', min: 0, max: 1000, hint: '暴击 + 暴伤的一半，138 表示 13.8' },
  minimumFirstCritTenths: { label: '首条最低分（十分位）', min: 0, max: 1000, hint: '69 表示 6.9' },
  targetPrimaryStat: { label: '目标主属性', choices: ['攻击', '暴击伤害', '暴击', '生命', '防御', '共鸣效率', '冷凝伤害加成', '热熔伤害加成', '导电伤害加成', '气动伤害加成', '衍射伤害加成', '湮灭伤害加成', '治疗效果加成'] },
  maxAttempts: { label: '单次重构件数上限', min: 1, max: 5 },
  mailSubject: { label: '邮件标题', min: 1, max: 80, hint: '请填写完整标题，仅领取当前邮件' },
  boxName: { label: '声骸箱名称', min: 1, max: 80, hint: '含「声骸」和「箱」的道具全名' },
  switchTimeoutSeconds: { label: '切换时限（秒）', min: 20, max: 120 },
  accounts: { label: '账号卡' },
}

export function validField(key: string, value: unknown, initial: unknown) {
  const field = fields[key]
  if (!field || typeof initial !== typeof value) return false
  if (typeof value === 'boolean') return true
  if (typeof value === 'number') return Number.isInteger(value) && value >= (field.min ?? 0) && value <= (field.max ?? 999)
  if (typeof value !== 'string' || /\p{Cc}/u.test(value)) return false
  if (field.choices) return field.choices.includes(value)
  const size = Array.from(value.trim()).length
  return size >= (field.min ?? 0) && Array.from(value).length <= (field.max ?? 40)
}

function battleIssue(params: Record<string, unknown>) {
  if (Number(params.heavyAttackMs) > 0 && Number(params.heavyAttackMs) < 200) return '重击时长须为 0 或 200–1500 毫秒。'
  if (Number(params.healerSlot) > 0 && !(params.useResonanceSkill || params.useLiberation)) return '启用治疗位需要开启共鸣技能或共鸣解放。'
  if (typeof params.teamCharacters === 'string' && params.teamCharacters.trim()) {
    const team = params.teamCharacters.split(/[,，]/).map(name => name.trim())
    if (team.length !== 3 || team.some(name => !combatCharacters.some(character => character === name))) return '请按队伍顺序填写三个受支持的角色名，其他角色填通用。'
  }
  return ''
}

export function optionIssue(id: string, params: Record<string, unknown>) {
  if (params.combat && typeof params.combat === 'object') params = { ...params, ...params.combat }
  const invalidCombat = battleIssue(params)
  if (invalidCombat) return invalidCombat
  if (id === 'whimpering-wastes') {
    for (const [key, half] of [['firstCombat', '上半场'], ['secondCombat', '下半场']]) {
      const combat = params[key]
      if (!combat || typeof combat !== 'object' || Array.isArray(combat)) continue
      const message = battleIssue(combat as Record<string, unknown>)
      if (message) return `${half}：${message}`
    }
  }
  if (id === 'claim-daily' && !(params.claimGoals || params.claimMilestones)) return '请至少选择一类日常奖励。'
  if (id === 'continuous-assist' && !['autoLogin', 'skipDialog', 'fastTravel', 'autoPickup', 'autoCombat', 'resetMouse'].some(key => params[key])) return '请至少开启一项辅助。'
  if (Number(params.durationSeconds) * 1000 <= Number(params.sampleIntervalMs)) return '识别间隔须短于辅助时长。'
  if (params.approachTarget && ['farm-echo', 'nightmare-nest'].includes(id)) {
    const nest = id === 'nightmare-nest'
    const page = nest ? '梦魇巢穴' : params.travelMode
    const names = String(nest ? params.nestNames : params.boss).split(/[,，]/)
    if ((!nest && (names.length !== 1 || params.bossLevel !== 0)) ||
        !names.every(n => routes.some(r => r.task === id && r.page === page && r.target === n.trim()))) {
      return '接近目标需要选择下方支持的路线，首领等级设为 0。'
    }
  }
  if (params.byOutput && !String(params.dungeonName || '').trim()) return '请填写产出名称。'
  if (id === 'nightmare-nest' && params.allNests && params.approachTarget) return '全部巢穴不支持指定路线，请关闭自动接近。'
  if (id === 'nightmare-nest' && !params.allNests) {
    const names = String(params.nestNames).split(/[,，]/).map(s => s.trim())
    if (names.some(n => !n || Array.from(n).length > 40) || new Set(names).size !== names.length || names.length > 10) return '请填写 1–10 个不重复的巢穴名称。'
  }
  if (id === 'use-daily-echo-box' && !['声骸', '箱'].every(t => String(params.boxName).includes(t))) return '请填写包含「声骸」和「箱」的道具名。'
  if (id === 'enhance-echoes' && selectedStats(params.effectiveStats).length < Number(params.minimumEffectiveStats)) return '请选择足够的有效词条。'
  if (Number(params.waveplateLimit) < (id === 'tacet' ? 60 : params.category === '声骸套装梦魇巢穴' ? 0 : 40)) return '波片上限不足以领取一次奖励。'
  return ''
}
export const stats = ['暴击', '暴击伤害', '攻击百分比', '生命百分比', '防御百分比', '攻击', '生命', '防御', '共鸣效率', '普攻伤害加成', '重击伤害加成', '共鸣解放伤害加成', '共鸣技能伤害加成']
export function selectedStats(value: unknown) {
  return String(value).split(/[、,，]/).map(s => s.trim()).filter(s => stats.includes(s))
}
