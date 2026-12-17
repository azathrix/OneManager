<script setup lang="ts">
import { computed, ref } from 'vue'
import { allocate, estimate, levels, recipes, requirements, skills } from './materials'
import { fields } from './wutheringFields'
import type { TrainingPlan } from './wutheringWorkspace'

const plans = defineModel<TrainingPlan[]>({ default: () => [] })
const inventory = defineModel<Record<string,number>>('inventory',{default:()=>({})})
const selected = ref(0)
const plan = computed(() => plans.value[selected.value])
const goal = computed(() => plan.value?.estimate)
const costs = computed(() => allocate(plans.value,inventory.value)[selected.value] ?? [])
const tiers = Array.from({length:10},(_,i)=>i+1)
const labels = computed(()=>goal.value ? [...requirements(goal.value).keys()].filter(k=>k!=='贝币' && !Object.hasOwn(recipes,plan.value.targetCharacter) && /^(敌人掉落 |凝素材料 |突破首领材料$|采集特产$|周本材料$)/.test(k)) : [])
function stock(name:string, event:Event) {
  const input=event.target as HTMLInputElement
  inventory.value={...inventory.value,[name]:input.valueAsNumber}
}
function add(source?: TrainingPlan) {
  let n = plans.value.length + 1
  while (plans.value.some(p => p.name === '培养方案 ' + n)) n++
  const initial = source ?? { targetCharacter: '', category: '突破 → 技能', runs: 1, waveplateLimit: 60, reserveWaveplates: 0, untilDaily: false }
  selected.value = plans.value.length
  plans.value = [...plans.value, { ...JSON.parse(JSON.stringify(initial)), id: crypto.getRandomValues(new Uint32Array(4)).join('-'), name: '培养方案 ' + n }]
}
function move(index: number) {
  const list = [...plans.value]
  const [item] = list.splice(selected.value, 1)
  if (index >= 0) list.splice(index, 0, item)
  plans.value = list
  selected.value = Math.max(0, index)
}
</script>

<template>
  <section>
    <header><h3>培养方案</h3><button type="button" class="btn outline" data-testid="training-add" @click="add()">＋ 新建方案</button></header>
    <p>在「刷培养材料」中套用副本或关联方案。保存时同步关联任务，已入队的任务保持原配置。</p>
    <template v-if="plans.length">
      <header>
        <select aria-label="选择培养方案" v-model="selected">
          <option v-for="(p, i) in plans" :key="i" :value="i">{{ p.name }}</option>
        </select>
        <button type="button" class="btn" :disabled="!selected" @click="move(selected - 1)">上移</button>
        <button type="button" class="btn" :disabled="selected >= plans.length - 1" @click="move(selected + 1)">下移</button>
        <button type="button" class="btn" @click="add(plans[selected])">复制</button>
        <button type="button" class="btn danger" @click="move(-1)">移除</button>
      </header>
      <div v-if="plans[selected]" class="training">
        <label>方案名称<input v-model="plans[selected].name" maxlength="40" data-testid="training-name"></label>
        <label>共鸣者<input v-model.trim="plans[selected].targetCharacter" maxlength="40" placeholder="留空跟随当前指南" data-testid="training-character"></label>
        <label class="wide">培养顺序<select v-model="plans[selected].category"><option v-for="name in fields.category.choices" :key="name">{{ name }}</option></select></label>
        <label>最多轮数<input v-model.number="plans[selected].runs" type="number" min="1" max="20"></label>
        <label><input v-model="plans[selected].untilDaily" type="checkbox"> 日常已满就停止</label>
        <label>本次波片上限<input v-model.number="plans[selected].waveplateLimit" type="number" min="0" max="240"></label>
        <label>保留波片<input v-model.number="plans[selected].reserveWaveplates" type="number" min="0" max="240"></label>
        <label class="wide">每日共用培养上限<input type="number" min="0" max="240" v-model.number="plans[selected].dailyLimit" placeholder="0 不参与" data-testid="training-daily-limit"></label>
        <p class="wide">参与的方案共用当天消耗，按各自上限判断。本地 04:00 刷新，扣费结果不明确时当日暂停。</p>
        <label v-if="plans[selected].targetCharacter" class="wide"><input type="checkbox" v-model="plans[selected].selectTarget" data-testid="training-switch"> 允许在游戏指南切换培养角色（预览时不切换）</label>
      </div>
      <details v-if="plan" :key="plan.id" class="estimate">
        <summary data-testid="estimate-open">等级与材料测算</summary>
        <p>按方案顺序分配同名库存。测算只用于规划，刷取仍按指南缺口和任务限额执行。</p>
        <button v-if="!goal" class="btn outline" type="button" data-testid="estimate-add" @click="plan.estimate=estimate()">设置培养等级</button>
        <template v-else>
          <div class="range"><b>等级上限</b><span>当前</span><span>目标</span></div>
          <div class="range" v-for="(pair,i) in [goal.caps,...goal.abilities,goal.weapon]" :key="i">
            <span>{{ i===0?'角色突破':i===6?'千古洑流':skills[i-1] }}</span>
            <select v-for="n in [0,1]" :key="n" :data-testid="'level-'+i+'-'+n" :aria-label="(i===0?'角色':i===6?'千古洑流':skills[i-1])+(n?'目标':'当前')" v-model.number="pair[n]">
              <option v-for="v in (i===0 || i===6 ? levels : tiers)" :key="v" :value="v">{{ v }}</option>
            </select>
          </div>
          <p>3.8 参考表 · 今汐、莉莉自动匹配材料，其他角色按通用用量估算，请补充物品名。武器仅计算千古洑流。经验、固有技能及属性节点另计。</p>
          <label v-for="label in labels" :key="label" class="range">{{ label }}<input v-model.trim="goal.labels[label]" placeholder="材料名" maxlength="40"></label>
          <div v-for="(item,i) in goal.extra" :key="i" class="range">
            <input v-model.trim="item.name" maxlength="40" placeholder="材料或套装名"><input type="number" min="1" v-model.number="item.amount" aria-label="需求数量">
            <button type="button" class="btn" @click="goal.extra.splice(i,1)">移除</button>
          </div>
          <button type="button" class="btn outline" @click="goal.extra.push({name:'',amount:1})">＋ 手填材料或套装</button>
          <table v-if="costs.length" data-testid="costs">
            <thead><tr><th>材料</th><th>需求</th><th>共用库存</th><th>分配</th><th>缺口</th></tr></thead>
            <tbody><tr v-for="row in costs" :key="row.name">
              <td>{{ row.name }}</td><td>{{ row.need }}</td>
              <td><input v-if="row.named" :aria-label="row.name+'库存'" type="number" min="0" :value="inventory[row.name] ?? 0" @input="stock(row.name,$event)"><span v-else>请填名称</span></td>
              <td>{{ row.used }}</td><td>{{ row.missing }}</td>
            </tr></tbody>
          </table>
        </template>
      </details>
      <p>先在游戏指南设置材料需求。填写共鸣者后会核对当前选择，组合方向共用轮数和波片上限。</p>
    </template>
  </section>
</template>

<style scoped>
section {border-block:1px solid var(--line);padding:12px 0}
header {display:flex;align-items:center;gap:6px;flex-wrap:wrap}
header > :first-child {flex:1;min-width:130px}
p {font-size:12px;color:var(--muted);margin:8px 0}
.training {display:grid;grid-template-columns:1fr 1fr;gap:12px;margin:12px 0}
.training label {display:flex;align-items:center;gap:8px;min-width:0}
.training input:not([type=checkbox]),.training select {flex:1;min-width:0}
select,input:not([type=checkbox]) {border:1px solid var(--line);border-radius:8px;height:35px;padding:0 9px;min-width:0;color:inherit;background:white}
.estimate {padding:12px;background:#f6f8ff;border-radius:12px;font-size:13px}
summary {cursor:pointer;font-weight:600}
.range {display:grid;grid-template-columns:minmax(9em,2fr) 1fr 1fr;gap:8px;align-items:center;margin:6px 0}
table {width:100%;text-align:left;margin-top:12px;font-variant-numeric:tabular-nums}
td,th {padding:5px;border-bottom:1px solid var(--line)}
td input {width:100px}
.wide {grid-column:1/-1}
</style>
