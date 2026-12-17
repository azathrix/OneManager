<script setup lang="ts">
import { ref } from 'vue'
import { fields } from './wutheringFields'
import type { TrainingPlan } from './wutheringWorkspace'

const plans = defineModel<TrainingPlan[]>({ default: () => [] })
const selected = ref(0)
function add(source?: TrainingPlan) {
  let n = plans.value.length + 1
  while (plans.value.some(p => p.name === '培养方案 ' + n)) n++
  const initial = source ?? { targetCharacter: '', category: '突破 → 技能', runs: 1, waveplateLimit: 60, reserveWaveplates: 0, untilDaily: false }
  selected.value = plans.value.length
  plans.value = [...plans.value, { ...initial, id: crypto.getRandomValues(new Uint32Array(4)).join('-'), name: '培养方案 ' + n }]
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
      </div>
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
.wide {grid-column:1/-1}
</style>
