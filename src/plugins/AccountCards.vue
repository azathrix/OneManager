<script lang="ts">
export type AccountCard = {
  loginHint: string
  uidSuffix: string
  useShared: boolean
  claimGoals: boolean
  claimMilestones: boolean
  tasks: unknown[]
}

export function cardIssue(cards: AccountCard[], shared: Record<string, unknown>) {
  if (!cards?.length) return '请至少添加一张账号卡。'
  if (cards.length > 8) return '最多 8 张账号卡。'
  const hints = new Set<string>()
  const suffixes = new Set<string>()
  for (const [i, card] of cards.entries()) {
    const label = '账号 ' + (i + 1)
    const hint = card.loginHint?.toLowerCase().replaceAll('＊', '*')
    if (!hint || hint.length > 60 || !/^(?:\d{3}\*{3,}\d{4}|[a-z0-9]{1,4}\*{3,}[a-z0-9]{0,4}@[a-z0-9.-]+\.[a-z0-9.-]+)$/.test(hint)) return label + ' 请填写客户端显示的脱敏账号。'
    if (!/^\d{6}$/.test(card.uidSuffix)) return label + ' 请填写 UID 末 6 位。'
    if (hints.has(hint) || suffixes.has(card.uidSuffix)) return label + ' 账号或 UID 尾号重复。'
    hints.add(hint)
    suffixes.add(card.uidSuffix)
    const rewards = card.useShared ? shared : card
    if (!rewards.claimGoals && !rewards.claimMilestones && !card.tasks?.length) return label + ' 请启用领奖或添加任务。'
  }
  return ''
}
</script>

<script setup lang="ts">
import { ArrowDown, ArrowUp, Plus, Trash2 } from '@lucide/vue'
const props = defineProps<{ cards: AccountCard[]; shared: Record<string, unknown> }>()
const emit = defineEmits<{ change: [cards: AccountCard[]] }>()
function patch(index: number, values: Partial<AccountCard>) {
  emit('change', props.cards.map((card, i) => i === index ? { ...card, ...values } : card))
}
function move(index: number, target: number) {
  const cards = [...props.cards]
  const [card] = cards.splice(index, 1)
  cards.splice(target, 0, card)
  emit('change', cards)
}
function add() {
  emit('change', [...props.cards, { loginHint: '', uidSuffix: '', useShared: true, claimGoals: true, claimMilestones: true, tasks: [] }])
}
function tasks(index: number, value: unknown) {
  if (Array.isArray(value)) patch(index, { tasks: value })
}
</script>
<template>
  <section class="cards">
    <header><strong>账号顺序 · {{ cards.length }} / 8</strong>
      <button type="button" class="btn outline" data-testid="add-card" :disabled="cards.length >= 8" @click="add"><Plus/>添加账号</button>
    </header>
    <small>只填写客户端显示的脱敏标识和 UID 尾号。请勿填写密码或完整账号。每个账号先执行领奖设置，再执行附加任务。</small>
    <article v-for="(card, i) in cards" :key="i" data-testid="account-card">
      <header>
        <strong>账号 {{ i + 1 }}</strong>
        <button type="button" class="icon-btn" :disabled="!i" aria-label="上移账号" @click="move(i,i-1)"><ArrowUp/></button>
        <button type="button" class="icon-btn" :disabled="i === cards.length - 1" aria-label="下移账号" @click="move(i,i+1)"><ArrowDown/></button>
        <button type="button" class="icon-btn" aria-label="移除账号" @click="emit('change', cards.filter((_, n) => i !== n))"><Trash2/></button>
      </header>
      <div class="identity">
        <label>脱敏手机号或邮箱<input data-testid="login-hint" :value="card.loginHint" maxlength="60" autocomplete="off" placeholder="138****1234"
          @input="patch(i,{ loginHint: ($event.target as HTMLInputElement).value })"></label>
        <label>UID 末 6 位<input data-testid="uid-suffix" :value="card.uidSuffix" maxlength="6" autocomplete="off" inputmode="numeric"
          @input="patch(i,{ uidSuffix: ($event.target as HTMLInputElement).value })"></label>
      </div>
      <label><input type="checkbox" data-testid="use-shared" :checked="card.useShared" @change="patch(i,{ useShared: !card.useShared })">使用上方共用领奖设置</label>
      <div v-if="!card.useShared">
        <label><input type="checkbox" :checked="card.claimGoals" @change="patch(i,{ claimGoals: !card.claimGoals })">领取任务活跃度</label>
        <label><input type="checkbox" :checked="card.claimMilestones" @change="patch(i,{ claimMilestones: !card.claimMilestones })">领取里程碑奖励</label>
      </div>
      <details>
        <summary>附加任务 · {{ card.tasks.length }} / 8</summary>
        <slot :rows="card.tasks" :update="(value: unknown) => tasks(i, value)"/>
      </details>
    </article>
    <small class="failed" v-if="cardIssue(cards,shared)">{{ cardIssue(cards,shared) }}</small>
  </section>
</template>
<style scoped>
.cards { margin-top: 14px; font-size: 13px; line-height: 1.6; }
header { display: flex; align-items: center; margin-bottom: 6px; }
header strong { margin-right: auto; }
article { background: var(--surface); padding: 10px; border: 1px solid var(--line); border-radius: 8px; margin-top: 10px; }
.identity { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 130px), 1fr)); gap: 8px; margin-bottom: 8px; }
.identity input { display: block; border: 1px solid var(--line); width: 100%; margin-top: 4px; padding: 7px; border-radius: 6px; }
input[type=checkbox] { accent-color: var(--accent); margin-right: 6px; }
label { display: block; }
summary { color: var(--accent); cursor: pointer; padding-top: 7px; }
small { display: block; margin-top: 6px; }
</style>
