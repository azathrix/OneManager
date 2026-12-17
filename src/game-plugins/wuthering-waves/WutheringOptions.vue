<script setup lang="ts">
import { computed } from 'vue'
import { Backpack, Crosshair, FastForward, LogIn, MousePointer2, Navigation, Play, Square } from '@lucide/vue'
import TrainingPlans from './TrainingPlans.vue'
import { assistOptions, type WutheringWorkspace } from './wutheringWorkspace'

const props = defineProps<{ page: 'resident' | 'options'; running: boolean; blocked: string; disabled: boolean }>()
defineEmits<{ start: []; stop: [] }>()
const data = defineModel<WutheringWorkspace>('data', { required: true })
const icons = { autoPickup: Backpack, autoCombat: Crosshair, fastTravel: Navigation, skipDialog: FastForward, autoLogin: LogIn, resetMouse: MousePointer2 }
const keyOptions = Array.from('BCEFGHIJKLMNOPQRTUVXYZ')
function changeKey(index: number, event: Event) {
  const keys = Array.from(data.value.hotkeys ?? 'EQRF')
  keys[index] = (event.target as HTMLSelectElement).value
  data.value.hotkeys = keys.join('')
}
const count = computed(() => assistOptions.filter(([key]) => data.value.resident[key]).length)
const startIssue = computed(() => props.blocked || (!count ? '请开启至少一项辅助。' : ''))
</script>

<template>
  <section v-if="page === 'resident'" class="assist">
    <header>
      <div>
        <h2>{{ running ? '常驻辅助运行中' : '常驻辅助' }} <small>{{ count }} 项已选</small></h2>
        <p>{{ running ? '当前使用启动时的配置。修改后请停止并重新开启。' : startIssue || '连接已打开的鸣潮。手动或定时调度开始前，辅助会自动停止。' }}</p>
      </div>
      <button v-if="running" type="button" class="btn danger" data-testid="resident-stop" @click="$emit('stop')"><Square/>停止辅助</button>
      <button v-else type="button" class="btn primary" data-testid="resident-start" :disabled="disabled || !!startIssue" @click="$emit('start')"><Play/>开启辅助</button>
    </header>
    <div class="cards">
      <article v-for="[key, title, hint] in assistOptions" :key="key" :class="{ selected: data.resident[key] }">
        <label class="check-control switch-control">
          <component :is="icons[key]" :size="17"/><b>{{ title }}</b>
          <input v-model="data.resident[key]" type="checkbox" role="switch" :data-testid="'resident-' + key" :disabled="disabled">
        </label>
        <p>{{ hint }}</p>
        <template v-if="data.resident[key]">
          <div v-if="key === 'autoPickup'" class="extras">
            <label class="check-control"><input type="checkbox" v-model="data.resident.pickUpEchoes" :disabled="disabled">同时拾取声骸</label>
            <input v-model="data.resident.allowList" placeholder="白名单，逗号分隔，留空不限" aria-label="拾取白名单" maxlength="200" :disabled="disabled">
            <input v-model="data.resident.blockList" placeholder="黑名单，逗号分隔" aria-label="拾取黑名单" maxlength="200" :disabled="disabled">
          </div>
          <select v-if="key === 'autoCombat'" v-model="data.residentTeamId" aria-label="常驻战斗队伍" data-testid="resident-team" :disabled="disabled">
            <option value="">当前角色 · 普攻与共鸣技能</option>
            <option v-for="team in data.library.teams" :key="team.id" :value="team.id">{{ team.name }}</option>
          </select>
          <input v-if="key === 'fastTravel'" v-model="data.resident.destination" placeholder="目的地，留空允许当前所选信标" maxlength="40" aria-label="目的地" :disabled="disabled">
        </template>
      </article>
    </div>
  </section>
  <fieldset v-else class="defaults" :disabled="disabled">
    <h2>任务默认值</h2>
    <p>新建任务和复制预设时使用这些设置。已保存的任务保留原参数。</p>
    <label>默认战斗队伍
      <select v-model="data.defaultTeamId" data-testid="default-team">
        <option value="">在任务内单独配置</option>
        <option v-for="team in data.library.teams" :key="team.id" :value="team.id">{{ team.name }}</option>
      </select>
    </label>
    <label>识别间隔（毫秒）
      <input v-model.number="data.sampleIntervalMs" type="number" min="300" max="3000" step="1" data-testid="default-interval">
    </label>
    <p>适用于常驻辅助及支持调整识别间隔的新任务。范围为 300–3000 毫秒。</p>
    <TrainingPlans v-model="data.training" v-model:inventory="data.inventory" />
    <h3>游戏键位</h3>
    <div class="hotkeys">
      <label v-for="(action, i) in ['共鸣技能','声骸','共鸣解放','交互']" :key="action">{{ action }}
        <select :data-testid="'hotkey-' + i" :value="(data.hotkeys ?? 'EQRF')[i]" @change="changeKey(i, $event)">
          <option v-for="key in keyOptions" :key="key">{{ key }}</option>
        </select>
      </label>
    </div>
    <p>用于常驻辅助和新建任务表。旧表保留原键位。</p>
    <h3>日常领奖范围</h3>
    <label class="check-control switch-control"><input v-model="data.claimGoals" type="checkbox" role="switch" data-testid="default-goals">任务活跃度</label>
    <label class="check-control switch-control"><input v-model="data.claimMilestones" type="checkbox" role="switch">里程碑奖励</label>
  </fieldset>
</template>

<style scoped>
.hotkeys { display:grid; grid-template-columns:repeat(4,minmax(0,1fr));gap:10px }
.hotkeys label {display:grid;gap:6px}
header,article,.defaults { padding: 17px 19px; border: 1px solid var(--line); border-radius: 14px; background: white; }
header { display: flex; align-items: center; justify-content: space-between; gap: 12px; background: linear-gradient(105deg,#f1f4ff,#fcfcff); }
h2 { font-size: 16px; } h3 { font-size: 14px; margin-top: 8px; }
small { font-size: 12px; background: white; color: var(--plugin-accent); margin-left: 6px; padding: 3px 8px; border-radius: 8px; }
p { font-size: 13px; color: var(--muted); line-height: 1.6; margin: 5px 0 0; }
.cards { display: grid; grid-template-columns: repeat(auto-fit,minmax(min(100%,315px),1fr)); align-items: stretch; gap: 14px; margin-top: 14px; }
.selected { border-color: #bdc7ff; box-shadow: 0 3px 12px #4c5ac00b; }
article label { display: flex; align-items: center; gap: 8px; cursor: pointer; }
article label b { flex: 1; }
article svg { color: var(--plugin-accent); }
article select, article input:not([type=checkbox]) { width: 100%; margin-top: 10px; }
.extras { margin-top: 10px; }
.defaults { display: grid; gap: 13px; max-width: 740px; }
.defaults > label:not(.check-control) { display: grid; grid-template-columns: 150px 1fr; align-items: center; }
.defaults p { margin: 0; }
.defaults .switch-control { display: flex; flex-direction: row-reverse; align-items: center; justify-content: space-between; }
.check-control input { margin: 0; accent-color: var(--plugin-accent); }
.switch-control input {
  appearance: none; cursor: pointer; flex: none; width: 32px; height: 18px; border-radius: 10px;
  border: 1px solid #77849b; background: radial-gradient(circle at 8px 50%, #fff 5px, transparent 5.5px) #77849b;
  transition: background-color .16s, border-color .16s;
}
.switch-control input:checked {
  border-color: var(--plugin-accent);
  background: radial-gradient(circle at 22px 50%, #fff 5px, transparent 5.5px) var(--plugin-accent);
}
select, input:not([type=checkbox]) { border: 1px solid var(--line); border-radius: 8px; height: 35px; padding: 0 9px; min-width: 0; color: inherit; background: #fff; }
article { transition: border-color .16s, box-shadow .16s; }
article.selected { background: linear-gradient(135deg, #f7f8ff, white); }
@media (forced-colors: active) {
  .switch-control input { appearance: auto; width: auto; height: auto; }
}
</style>
