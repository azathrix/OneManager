import type { TrainingPlan } from './wutheringWorkspace'

export const levels = [20,40,50,60,70,80,90]
export const skills = ['常态攻击','共鸣技能','共鸣回路','共鸣解放','变奏技能']
export type Estimate = {
  version: 1
  caps: [number, number]
  abilities: [number, number][]
  weapon: [number, number]
  labels: Record<string,string>
  extra: { name: string; amount: number }[]
}
export function estimate(): Estimate {
  return { version:1, caps:[20,20], abilities:skills.map(() => [1,1]), weapon:[20,20], labels:{}, extra:[] }
}

// 3.8 reference paths and scope are documented in docs/plugins.md. Currency excludes XP.
const ascensions = [
  [0,0,1,4,5000],[3,4,2,4,10000],[6,8,2,8,15000],
  [9,12,3,4,20000],[12,16,3,8,40000],[16,20,4,4,80000],
]
const upgrades = [
  [1,2,1,2,0,1500],[1,3,1,3,0,2000],[2,2,2,2,0,4500],
  [2,3,2,3,0,6000],[3,3,3,2,0,16000],[3,5,3,3,1,30000],
  [4,2,4,2,1,50000],[4,3,4,3,1,70000],[4,6,4,4,1,100000],
]
const weaponItems = [['低频啸叫声核',''],['惰性金属液滴','中频啸叫声核'],['活性金属液滴','高频啸叫声核'],['极化金属液滴','高频啸叫声核'],['异构金属液滴','全频啸叫声核'],['异构金属液滴','全频啸叫声核']]
export const recipes: Record<string,string[]> = {
  今汐: ['哀歌声核','龙吐珠','啸叫声核','岁时之角刃','海蚀嵌合体210','海蚀嵌合体226','海蚀嵌合体235','海蚀嵌合体239'],
  莉莉: ['觊日者的指尖','绮梦百合','隧花声核','忆中沉金','缺损聚燃体','余音聚燃体','残响聚燃体','回音聚燃体'],
}
function material(label:string, name:string) {
  if (!Object.hasOwn(recipes,name)) return label
  const recipe=recipes[name]
  if (label==='突破首领材料') return recipe[0]
  if (label==='采集特产') return recipe[1]
  if (label==='周本材料') return recipe[3]
  if (label.startsWith('敌人掉落 ')) return ['低频','中频','高频','全频'][Number(label.slice(-1))-1]+recipe[2]
  if (label.startsWith('凝素材料 ')) return recipe[Number(label.slice(-1))+3]
  return label
}

const weaponCosts = [[6,0,10000],[6,6,20000],[8,4,40000],[6,6,60000],[8,4,80000],[12,8,120000]]

export function requirements(goal: Estimate) {
  const out = new Map<string,number>()
  function add(name:string, amount:number) {
    if (amount) out.set(name, (out.get(name) ?? 0) + amount)
  }
  const stages = (pair: number[]) => levels.slice(levels.indexOf(pair[0]), levels.indexOf(pair[1]))
  for (const cap of stages(goal.caps)) {
    const [boss, local, rarity, drop, credits] = ascensions[levels.indexOf(cap)]
    add('突破首领材料',boss)
    add('采集特产',local)
    add('敌人掉落 ' + rarity,drop)
    add('贝币',credits)
  }
  for (const [from,to] of goal.abilities) {
    for (const [tier,skill,rarity,drop,weekly,credits] of upgrades.slice(from-1,to-1)) {
      add('凝素材料 ' + tier,skill)
      add('敌人掉落 ' + rarity,drop)
      add('周本材料',weekly)
      add('贝币',credits)
    }
  }
  for (const cap of stages(goal.weapon)) {
    const [a,b,credits] = weaponCosts[levels.indexOf(cap)]
    add(weaponItems[levels.indexOf(cap)][0],a)
    add(weaponItems[levels.indexOf(cap)][1],b)
    add('贝币',credits)
  }
  return out
}

export function allocate(plans:TrainingPlan[], inventory: Record<string,number>) {
  const available = new Map(Object.entries(inventory))
  return plans.map(plan => {
    const goal = plan.estimate
    if (!goal) return []
    const merged = new Map<string,number>()
    const add = (name:string, n:number) => merged.set(name,(merged.get(name) ?? 0)+n)
    for (const [label,n] of requirements(goal)) add(goal.labels[label]?.trim() || material(label,plan.targetCharacter),n)
    for (const item of goal.extra) if (item.name.trim()) add(item.name.trim(),item.amount)
    return Array.from(merged, ([name,need]) => {
      // Anonymous categories from different characters never consume a shared item.
      const named = materialName(name) && !/^(敌人掉落 |凝素材料 |突破首领材料$|采集特产$|周本材料$)/.test(name)
      const used = named ? Math.min(available.get(name) ?? 0,need) : 0
      if (named) available.set(name, (available.get(name) ?? 0) - used)
      return { name, need, used, missing:need-used, named }
    })
  })
}

export function materialName(name:string) {
  return !!name.trim() && name.length <= 40 && !['__proto__','constructor','prototype'].includes(name.trim()) && !/\p{Cc}/u.test(name)
}
export function validAmount(n:number) { return Number.isSafeInteger(n) && n>=0 && n<=999999999 }
export function validEstimate(g:Estimate) {
  const range = ([a,b]:number[]) => levels.includes(a) && levels.includes(b) && a<=b
  return g.version===1 && range(g.caps) && range(g.weapon) && g.abilities.length===5 &&
    g.abilities.every(([a,b]) => Number.isInteger(a)&&Number.isInteger(b)&&a>=1&&a<=b&&b<=10) &&
    Object.values(g.labels).every(n=> !n || materialName(n)) &&
    g.extra.every(row=>materialName(row.name)&&validAmount(row.amount)&&row.amount>0)
}
