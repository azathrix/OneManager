<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { Check, Trash2, X } from '@lucide/vue'
import GameIcon from './GameIcon.vue'
import { game, games, profileItem, taskSummary, weekdays, type Group, type Item, type Plugin, type Profile } from './model'

const props = defineProps<{ group: Group; profiles: Profile[]; plugins: Plugin[]; busy: boolean; active: boolean; error: string }>()
const emit = defineEmits<{ close: []; save: [group: Group]; remove: [id: string] }>()
const dialog = ref<HTMLDialogElement>()
const draft = ref(structuredClone(props.group))
const deleting = ref(false)
const live = computed(() => draft.value.mode === 'live')
const choices = computed(() => live.value ? props.plugins.filter(p => p.tasks.length).map(p => ({
  id: p.gameId, title: p.name,
})) : games)
const options = (id: string) => props.profiles.filter(p => p.gameId === id)
const valid = computed(() => draft.value.name.trim() && draft.value.time && draft.value.items.length &&
  (!live.value || draft.value.items.every(item => options(item.gameId).some(p => p.id === item.profileId))))
const index = (id: string) => draft.value.items.findIndex(i => i.gameId === id)
function toggle(gameId: string) {
  const pos = index(gameId)
  if (pos >= 0) {
    draft.value.items.splice(pos, 1)
  } else if (live.value) {
    const first = options(gameId)[0]
    if (first) draft.value.items.push(profileItem(first))
  } else {
    draft.value.items.push({ gameId, outcome: 'success' })
  }
}
function chooseDefault(i: number, event: Event) {
  const old = draft.value.items[i]
  const profile = options(old.gameId).find(p => p.id === (event.target as HTMLSelectElement).value)
  if (!profile) return
  // 已指定的星期始终固定到原表，除非用户将该日改回“跟随默认”。
  draft.value.items[i] = { ...profileItem(profile), overrides: old.overrides }
}
function setDay(item: Item, day: number, event: Event) {
  const id = (event.target as HTMLSelectElement).value
  const overrides = { ...item.overrides }
  if (id) overrides[day] = id
  else delete overrides[day]
  item.overrides = overrides
}
onMounted(() => dialog.value?.showModal())
</script>

<template>
  <dialog ref="dialog" :class="{ live: live && !deleting }" aria-labelledby="edit-heading" @cancel.prevent="emit('close')">
    <form v-if="!deleting" @submit.prevent="valid && emit('save', draft)">
      <header class="flex"><h2 id="edit-heading">{{ live ? group.id ? '编辑真实任务组' : '创建真实任务组' : group.id ? '编辑分组' : '新建分组' }}</h2>
        <button type="button" class="icon-btn" aria-label="关闭" @click="emit('close')"><X/></button>
      </header>
      <section class="settings">
      <label>分组名称
        <input v-model="draft.name" data-testid="group-name" maxlength="24" placeholder="例如，晚间日常" autofocus required>
      </label>
      <div class="pair">
        <label>每日开始时间
          <input v-model="draft.time" type="time" data-testid="group-time" required>
        </label>
        <label>每款游戏失败后
          <select v-model.number="draft.retries" data-testid="retry-value">
            <option v-for="count in [0,1,2,3,4,5]" :key="count" :value="count">
              {{ count ? '额外重试 ' + count + ' 次' : '直接执行下一款' }}
            </option>
          </select>
        </label>
      </div>
      <label class="check"><input v-model="draft.enabled" type="checkbox" data-testid="schedule-enabled">
        {{ live ? '启用每日真实定时' : '启用每日定时演练' }}
      </label>
      <div class="subheading">选择游戏 <small>按选择顺序加入，保存后可拖动排序</small></div>
      <div class="choices">
        <button v-for="g in choices" :key="g.id" type="button" :data-testid="'pick-'+g.id"
          :aria-pressed="index(g.id) >= 0" :disabled="live && !options(g.id).length && index(g.id) < 0" @click="toggle(g.id)">
          <GameIcon :id="g.id"/>{{ g.title }}<small v-if="live && !options(g.id).length">请先创建任务表</small><span v-if="index(g.id) >= 0">{{ index(g.id) + 1 }}</span>
        </button>
      </div>
      </section>
      <div v-if="live" class="task-config">
        <p v-if="!draft.items.length" class="muted">在左侧选择游戏后，可以配置要执行的插件任务。</p>
        <fieldset v-for="(item, i) in draft.items" :key="item.gameId">
          <legend>{{ game(item.gameId).title }}</legend>
          <label>默认任务表
            <select :value="item.profileId ?? ''" data-testid="group-profile" @change="chooseDefault(i, $event)">
              <option value="" disabled>请选择任务表</option>
              <option v-for="p in options(item.gameId)" :key="p.id" :value="p.id">{{ p.name }}</option>
            </select>
          </label>
          <p class="muted" v-if="item.profileId">{{ taskSummary(plugins, item) }}</p>
          <button type="button" class="text-danger" v-else @click="toggle(item.gameId)">移除旧任务</button>
          <template v-if="item.profileId">
            <div class="exceptions">
              <strong>按星期替换</strong>
              <button type="button" :disabled="!Object.keys(item.overrides ?? {}).length" @click="item.overrides = {}">全部用默认</button>
            </div>
            <small v-if="options(item.gameId).length === 1" class="hint">所有日期使用默认表。添加另一张任务表后，可为周六等日期单独指定。</small>
            <div v-else class="days">
              <label v-for="(day, index) in weekdays" :key="day" :class="{ special: item.overrides?.[index + 1] }">
                {{ day }}
                <select :data-testid="'override-' + (index+1)" :aria-label="day + '任务表'"
                  :value="item.overrides?.[index + 1] ?? ''" @change="setDay(item, index + 1, $event)">
                  <option value="">跟随默认</option>
                  <option v-for="p in options(item.gameId)" :key="p.id" :value="p.id">{{ p.name }}</option>
                </select>
              </label>
            </div>
          </template>
        </fieldset>
      </div>
      <p v-if="active" class="muted">当前{{ live ? '运行' : '演练' }}按原设置继续，修改下次生效。</p>
      <p v-if="error" role="alert" class="failed">{{ error }}</p>
      <footer>
        <button v-if="group.id" :disabled="active || busy" type="button" class="text-danger"
          :title="active ? '组内任务结束后才能删除' : ''" @click="deleting = true"><Trash2/>删除分组</button>
        <button class="btn secondary push" type="button" @click="emit('close')">取消</button>
        <button class="btn primary" data-testid="save-group" :disabled="!valid || busy"><Check/>保存分组</button>
      </footer>
    </form>
    <div v-else>
      <h2 id="edit-heading">删除「{{ group.name }}」？</h2>
      <p>分组与定时设置将被删除，已保存的{{ live ? '运行' : '演练' }}记录会保留。</p>
      <p v-if="error" role="alert" class="failed">{{ error }}</p>
      <footer>
        <button class="btn secondary push" @click="deleting = false">返回</button>
        <button class="btn danger" :disabled="busy" @click="emit('remove', group.id)">确认删除</button>
      </footer>
    </div>
  </dialog>
</template>

<style scoped>
dialog { width: 510px; max-height: calc(100vh - 36px); overflow-y: auto; padding: 24px; }
.flex { justify-content: space-between; margin-bottom: 21px; }
label, .subheading { display: block; font-weight: 500; }
input:not([type=checkbox]), select {
  display: block; width: 100%; background: #fff; margin-top: 8px; padding: 0 12px;
  border: 1px solid #d5dce6; border-radius: 8px; color: var(--white); height: 40px;
}
.pair, .choices { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
.pair { margin: 16px 0; }
.check { display: flex; gap: 7px; align-items: center; margin-bottom: 22px; }
input[type=checkbox] { accent-color: var(--accent); width: 16px; height: 16px; margin: 0; }
small { color: var(--muted); font-weight: 400; margin-left: 5px; }
.choices { gap: 8px; margin-top: 10px; }
.choices button { border: 1px solid var(--line); padding: 8px; gap: 8px; border-radius: 9px; font-size: 13px; }
.choices button[aria-pressed=true] { border-color: #4096ff; background: #eaf4ff; }
.choices button:hover { background: #f3f8ff; }
.choices span:last-child:not(.game-icon) { margin-left: auto; color: var(--accent); padding: 0 4px; font-weight: 600; }
.game-icon { width: 29px; border-radius: 7px; }
footer { display: flex; gap: 10px; margin-top: 24px; }
.text-danger { color: #cf3148; gap: 6px; font-size: 13px; }
.task-config { display: grid; gap: 13px; margin-top: 16px; }
fieldset { min-width: 0; border: 1px solid var(--line); border-radius: 9px; padding: 12px; margin: 0; }
legend { padding: 0 5px; }
.days { display: grid; gap: 8px 12px; grid-template-columns: repeat(2, minmax(0, 1fr)); }
.days label { min-width: 0; display: grid; grid-template-columns: 32px minmax(0,1fr); align-items: center; font-size: 13px; }
.days select { height: 34px; padding: 0 6px; margin: 0; }
.special { color: var(--accent); }
.special select { color: #0958d9; border-color: #91caff; background: #eaf4ff; }
.exceptions { display: flex; justify-content: space-between; font-size: 13px; padding: 14px 0 10px; border-top: 1px solid var(--line); }
.exceptions button { color: var(--accent); }
.live .muted { overflow-wrap: anywhere; }
.hint { display: block; margin: 5px 0 0; line-height: 1.5; }
.live { width: min(856px, 95vw); }
.live form { display: grid; grid-template-columns: minmax(295px, .84fr) minmax(340px, 1fr); column-gap: 24px; }
.live form > :is(header, footer, p) { grid-column: 1 / -1; }
.live .choices { grid-template-columns: 1fr; margin-top: 12px; }
.live .choices button { padding: 10px 12px; gap: 12px; }
.live .task-config { margin: 0; min-width: 0; align-content: start; }
.live fieldset { padding: 14px 16px; background: #fafbfc; border-color: var(--line); }
.live legend { font-weight: 600; color: var(--accent); }
.live .muted, .live .hint { line-height: 1.55; color: var(--muted); }
.live footer { border-top: 1px solid var(--line); margin-top: 18px; padding-top: 16px; }
@media (max-width: 758px) {
  .live form { display: block; }
  .live .task-config { margin-top: 16px; }
}
</style>
