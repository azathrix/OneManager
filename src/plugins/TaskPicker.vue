<script setup lang="ts">
import { computed, ref, useId, watch } from 'vue'
import { LayoutGrid, Plus, Search, X } from '@lucide/vue'
import type { PluginTask } from '../model'

interface TaskNotes {
  page: string
  effects: string
  verification?: string
}

const readOnly = '只读取画面，无资源消耗'
const noWaveplates = '不消耗波片'
const dailyPage = '索拉指南的活跃度页'
const needsGameCheck = '待实机验证'
const notes: Record<string, TaskNotes> = {
  'probe-window': { page: '已打开的鸣潮窗口，可要求停在活跃度页', effects: readOnly, verification: '已实机验证后台读图' },
  'inspect-daily': { page: dailyPage, effects: readOnly, verification: '已实机读取活跃度' },
  'review-rewards': { page: dailyPage, effects: readOnly, verification: '已实机核对可见状态，里程碑样本待补充' },
  'claim-daily': {
    page: '大世界、索拉指南或活跃度页。关闭自动导航时须先打开活跃度页',
    effects: '领取已达成的日常奖励，不消耗波片',
    verification: '已实机确认五档均已领取，实际领取和自动导航待验证',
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
  'weekly-garden': { page: '大世界、索拉指南或周常乐园主页', effects: '不消耗波片，默认关闭每周奖励领取' },
  'claim-mail': { page: '大世界、终端或邮件页', effects: '领取完整标题匹配的邮件附件，不删除邮件' },
  'claim-all-mail': { page: '大世界、终端或显示批量领取按钮的邮件列表', effects: '领取全部可领附件，不删除邮件' },
  'claim-monthly-card': { page: '已购月卡的当日领取画面', effects: '领取当日月卡奖励，不购买月卡' },
  'claim-battle-pass': { page: '大世界、终端或先约电台', effects: '仅领取免费奖励，不购买等级' },
  'use-daily-echo-box': { page: dailyPage, effects: '消耗 1 个指定的库存声骸箱' },
  'merge-discarded-echoes': { page: '标准融合页，须开启弃置筛选', effects: '每批消耗 100 个已弃置声骸，受批数上限约束' },
  'enhance-echoes': { page: '已选中的声骸强化页，或已核对筛选范围的未强化声骸列表', effects: '消耗强化材料，可按配置锁定或标记弃置' },
  'reconstruct-echo-primary': { page: '主音重构页，提前选好未锁定声骸及目标主属性', effects: '每个消耗 1 个调频仪' },
  'check-window': { page: '已打开的绝区零国服窗口，可要求停在快捷手册', effects: readOnly },
  'open-errands': { page: '从保留登录状态的客户端进入街区，自动打开快捷手册', effects: '只切换到日常页，无资源消耗' },
  'claim-engagement': { page: '自动前往快捷手册日常页，识别今日最大活跃度入口', effects: '尝试领取活跃度奖励，无资源消耗' },
}

const props = defineProps<{ gameName: string; tasks: PluginTask[]; full: boolean }>()
const emit = defineEmits<{ add: [taskId: string] }>()
const dialog = ref<HTMLDialogElement>()
const resultList = ref<HTMLDivElement>()
const titleId = useId()
const query = ref('')
const category = ref('')
const categories = computed(() => ['', ...new Set(props.tasks.map(task => task.category ?? '其他任务'))])
const results = computed(() => {
  const search = query.value.trim().toLowerCase()
  return props.tasks.map(task => ({
    ...task,
    category: task.category ?? '其他任务',
    notes: notes[task.id] ?? { page: '见任务说明', effects: '见任务参数' },
  })).filter(task => (!category.value || task.category === category.value) && [
    task.name, task.id, task.category, task.description, task.notes.page, task.notes.effects,
    task.notes.verification ?? needsGameCheck,
  ].some(value => value.toLowerCase().includes(search)))
})

function resetScroll() {
  if (resultList.value) resultList.value.scrollTop = 0
}
watch([query, category], resetScroll)

function open() {
  query.value = ''
  category.value = ''
  dialog.value?.showModal()
  resetScroll()
}

function add(taskId: string) {
  if (props.full) return
  emit('add', taskId)
  dialog.value?.close()
}
</script>

<template>
  <button class="btn picker-open" type="button" data-testid="task-picker-open"
    aria-haspopup="dialog" :disabled="!tasks.length" @click="open"><LayoutGrid :size="16"/>任务面板</button>

  <dialog ref="dialog" class="picker" data-testid="task-picker" :aria-labelledby="titleId">
    <header class="picker-heading">
      <span class="picker-icon"><LayoutGrid :size="21"/></span>
      <h3 :id="titleId">{{ gameName }}任务面板</h3>
      <button class="icon-btn" type="button" data-testid="task-picker-close" aria-label="关闭任务面板"
        @click="dialog?.close()"><X :size="18"/></button>
    </header>
    <div class="picker-filters">
      <div class="picker-search">
        <Search :size="17"/>
        <input v-model="query" type="search" data-testid="task-picker-search" aria-label="搜索任务"
          placeholder="搜索任务名称、入口或消耗" autofocus @keydown.enter.prevent>
      </div>
      <div class="picker-categories" role="group" aria-label="任务分类">
        <button v-for="name in categories" :key="name" type="button" data-testid="task-picker-category"
          :data-category="name" :aria-pressed="category === name" @click="category = name">{{ name || '全部' }}</button>
      </div>
    </div>
    <div ref="resultList" class="picker-results">
      <p class="result-count" role="status">
        {{ results.length ? `${results.length} 项任务` : '未找到匹配的任务。' }}
        <span v-if="full">任务表已满，请先移除一项。</span>
      </p>
      <ul v-if="results.length" class="picker-cards" aria-label="匹配的任务">
        <li v-for="task in results" :key="task.id" class="picker-card" data-testid="task-picker-card" :data-task-type="task.id">
          <div class="card-heading">
            <div>
              <small class="card-category">{{ task.category }}</small>
              <h4>{{ task.name }}</h4>
            </div>
            <button class="btn outline" type="button" data-testid="task-picker-add" :disabled="full"
              :aria-label="'添加' + task.name" @click="add(task.id)"><Plus :size="15"/>添加</button>
          </div>
          <p>{{ task.description }}</p>
          <dl>
            <dt>起始页面</dt><dd>{{ task.notes.page }}</dd>
            <dt>操作与消耗</dt><dd>{{ task.notes.effects }}</dd>
            <dt>实机状态</dt><dd class="verification" :class="{ verified: task.notes.verification }">
              {{ task.notes.verification ?? needsGameCheck }}
            </dd>
          </dl>
        </li>
      </ul>
    </div>
  </dialog>
</template>

<style scoped>
.picker-open {
  color: var(--plugin-accent, var(--accent)); border: 1px solid #d9dff7;
  background: #f3f5ff;
}
.picker-open:hover:not(:disabled) { border-color: #aab3ec; background: #ebeeff; }
.picker {
  width: min(900px, calc(100vw - 36px)); max-width: none; max-height: min(730px, calc(100dvh - 36px));
  padding: 0; overflow: hidden; background: #fff;
}
.picker[open] { display: grid; grid-template-rows: auto auto minmax(0, 1fr); }
.picker-heading { display: flex; gap: 12px; align-items: center; padding: 18px 22px 14px; }
.picker-heading h3 { margin: 0; font-size: 18px; font-weight: 650; }
.picker-heading button { margin-left: auto; align-self: start; }
.picker-icon {
  display: grid; place-items: center; width: 40px; height: 40px; border-radius: 12px;
  color: var(--plugin-accent, var(--accent)); background: #eef0ff;
}
.picker-filters { display: grid; gap: 11px; padding: 0 22px 14px; border-bottom: 1px solid var(--line); }
.picker-search {
  display: flex; align-items: center; gap: 9px; padding-inline: 12px; border: 1px solid #dbe2ee;
  border-radius: 8px; background: #f7f9fd; color: var(--muted);
}
.picker-search:focus-within { border-color: #8899df; box-shadow: 0 0 0 2px #c5d4fb; }
.picker-search input {
  width: 100%; min-width: 0; height: 39px; padding: 0; border: 0; outline: none;
  background: transparent; color: var(--white);
}
.picker-categories { display: flex; flex-wrap: wrap; gap: 5px 7px; }
.picker-categories button {
  min-height: 30px; padding: 4px 10px; border: 1px solid transparent;
  border-radius: 6px; color: var(--muted); font-size: 13px;
}
.picker-categories button:hover { background: #f4f6fd; }
.picker-categories button[aria-pressed=true] {
  background: #eef0ff; border-color: #dfe3ff; color: var(--plugin-accent, var(--accent)); font-weight: 600;
}
.picker-results { overflow: auto; padding: 12px 22px 22px; }
.result-count { margin: 0 0 9px; color: var(--muted); font-size: 12px; }
.result-count span { margin-left: 9px; color: #a5610a; }
.picker-cards {
  display: grid; grid-template-columns: repeat(auto-fit, minmax(min(325px, 100%), 1fr)); gap: 11px;
  padding: 0; margin: 0; list-style: none;
}
.picker-card { min-width: 0; padding: 14px; border: 1px solid var(--line); border-radius: 11px; box-shadow: var(--shadow); }
.card-heading { display: flex; justify-content: space-between; align-items: center; gap: 8px; }
.card-heading button { flex: none; height: 30px; padding-inline: 9px; }
.card-heading h4 { margin: 3px 0 0; font-size: 14px; font-weight: 650; }
.card-category { color: var(--plugin-accent, var(--accent)); font-size: 11px; }
.picker-card p { margin: 8px 0; color: var(--muted); font-size: 12px; line-height: 1.55; }
.picker-card dl {
  display: grid; grid-template-columns: max-content minmax(0, 1fr); gap: 4px 9px;
  margin: 0; padding: 9px 10px; border-radius: 7px; background: #f6f8fc; font-size: 12px; line-height: 1.5;
}
.picker-card dt { color: var(--muted); }
.picker-card dd { margin: 0; }
.verification { color: #8a540b; }
.verification.verified { color: #23654d; }
@media (max-width: 640px) {
  .picker-heading, .picker-filters, .picker-results { padding-inline: 14px; }
}
</style>
