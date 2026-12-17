// Summarize the chosen goal in the queue, not the navigation used to reach it.
export function goalSummary(id: string, params: Record<string, unknown>) {
  switch (id) {
    case 'claim-daily':
      return [params.claimGoals && '活跃度', params.claimMilestones && '里程碑'].filter(Boolean).join(' · ')
    case 'claim-mail': return String(params.mailSubject || '')
    case 'claim-all-mail': return '全部可领取附件'
    case 'claim-monthly-card': return '当日奖励'
    case 'claim-battle-pass': return '仅免费奖励'
    case 'use-daily-echo-box': return String(params.boxName || '')
    case 'tacet':
    case 'forgery':
    case 'simulation':
    case 'cultivation': {
      const target = params.dungeonName || [params.targetCharacter, params.material ?? params.category ?? ('目标 ' + params.guideIndex)].filter(Boolean).join(' · ')
      if (params.previewOnly) return target + ' · 仅查看缺口'
      return [target, params.untilDaily ? '按需补足' : params.runs + ' 次', params.useAvailable ? '按可用余额' : '', params.doubleReward && !params.untilDaily ? '允许双倍' : '', '上限 ' + params.waveplateLimit + ' 波片', params.reserveWaveplates ? '保留 ' + params.reserveWaveplates : ''].filter(Boolean).join(' · ')
    }
    case 'farm-echo': return params.boss + ' · ' + params.runs + ' 次'
    case 'nightmare-nest': return params.allNests ? '全部未开始巢穴' : String(params.nestNames || '')
    case 'whimpering-wastes':
    case 'weekly-garden': return '最多 ' + params.maxMinutes + ' 分钟'
    case 'merge-discarded-echoes': return '最多 ' + params.maxBatches + ' 批'
    case 'enhance-echoes': return '最多 ' + params.maxEchoes + ' 个'
    case 'reconstruct-echo-primary': return params.targetPrimaryStat + ' · 最多 ' + params.maxAttempts + ' 次'
    default: return ''
  }
}
