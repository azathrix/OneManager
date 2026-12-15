<script setup lang="ts">
import { computed, ref, shallowRef } from 'vue'
import {
  CircleAlert, Clock3, FlaskConical, History, Layers3, Pencil, Play, Plus,
  RotateCcw, Square, X, LoaderCircle, CalendarClock, ChevronRight,
} from '@lucide/vue'
import { isActive, period, runLabel, type Group } from './model'
import { useScheduler } from './useScheduler'
import GroupDialog from './GroupDialog.vue'
import HistoryView from './HistoryView.vue'
import QueueList from './QueueList.vue'
import brand from './assets/brand.svg'

const { data, busy, ready, error, clockError, save, remove, run, cancel } = useScheduler()
const selected = ref('')
const history = ref(false)
const historyTarget = ref<string>()
const editor = shallowRef<Group>()
const groups = computed(() => data.value.groups)
const current = computed(() => groups.value.find(g => g.id === selected.value) ?? groups.value[0])
const latest = computed(() => data.value.runs.find(r => r.group.id === current.value?.id))
const active = computed(() => isActive(latest.value))
const scheduleActive = (id: string) => data.value.runs.some(r => r.group.id === id && isActive(r))
const display = computed(() => active.value && latest.value ? latest.value.group : current.value)
const help = ref<HTMLDialogElement>()

function selectGroup(id: string) {
  selected.value = id
  history.value = false
}
function showHistory(id?: string) {
  historyTarget.value = id
  history.value = true
}
function edit(group?: Group) {
  error.value = ''
  editor.value = group ?? { id: '', name: '', time: '06:00', retries: 2, enabled: true, items: [] }
}
async function saveEditor(group: Group) {
  const response = await save(group)
  if (response) {
    selectGroup(response.result.id)
    editor.value = undefined
  }
}
async function removeGroup(id: string) {
  if (await remove(id)) {
    selected.value = ''
    editor.value = undefined
  }
}
</script>

<template>
  <div class="layout">
    <aside>
      <div class="brand flex"><img :src="brand" alt="">OneManager</div>
      <nav>
        <button data-testid="groups-nav" :class="{ selected: !history }" @click="history = false">
          <Layers3/>任务分组
        </button>
        <button data-testid="history-nav" :class="{ selected: history }" @click="showHistory()">
          <History/>运行记录
          <span v-if="data.runs.some(isActive)" class="pulse push"></span>
        </button>
      </nav>
      <div class="my-groups flex">我的分组 <span>{{ groups.length }}</span></div>
      <div class="links">
        <button v-for="group in groups" :key="group.id" data-testid="group-link" class="link"
          :class="{ chosen: current?.id === group.id && !history }" @click="selectGroup(group.id)">
          <component :is="period(group.time).icon" :size="18"/>
          <span class="truncate" :title="group.name">{{ group.name }}</span>
          <LoaderCircle v-if="scheduleActive(group.id)" :size="14" class="spin push"/>
          <small v-else class="push">{{ group.enabled ? group.time : '已关' }}</small>
        </button>
      </div>
      <button class="about" @click="help?.showModal()">
        <FlaskConical :size="18"/><span>演练模式<small>不会启动实际游戏</small></span><ChevronRight class="push" :size="15"/>
      </button>
      <small class="version">OneManager <span>v0.0.0</span></small>
    </aside>
    <main>
      <div class="inner">
        <div v-if="(error && !editor) || clockError" class="warning flex" role="alert">
          <CircleAlert/>{{ clockError || error }}
          <button v-if="!clockError" class="push" aria-label="关闭提示" @click="error=''"><X/></button>
        </div>
        <HistoryView v-if="history" :target="historyTarget" :runs="data.runs" :busy="busy" @cancel="cancel"/>
        <template v-else>
          <header class="top">
            <h1>任务分组</h1>
            <button class="btn outline" data-testid="new-group" :disabled="!ready || busy" @click="edit()">
              <Plus/>新建分组
            </button>
          </header>
          <div v-if="!ready" class="empty">{{ error ? '无法读取任务组，请检查本地数据后重启。' : '正在读取任务组…' }}</div>
          <div v-else-if="!current" class="empty">
            <Layers3 :size="38"/><h2>还没有任务组</h2><p>新建一个分组，选择每天要依次演练的游戏。</p>
          </div>
          <div v-else :key="current.id" class="group-page">
            <section class="hero" :class="period(current.time).name">
              <div class="heading flex">
                <h2 data-testid="group-title" class="truncate" :title="current.name">{{ current.name }}</h2>
                <button class="icon-btn" aria-label="编辑分组" title="编辑时间、重试次数和游戏" @click="edit(current)"><Pencil/></button>
              </div>
              <div class="facts flex">
                <span data-testid="group-clock" class="flex"><Clock3/>每天 {{ current.time }}</span>
                <span data-testid="group-retries" class="flex"><RotateCcw/>失败重试 {{ current.retries }} 次</span>
              </div>
              <div class="actions flex">
                <button v-if="active && latest" class="btn stop" data-testid="cancel-run"
                  :disabled="busy" @click="cancel(latest.id)"><Square :size="13" fill="currentColor"/>取消演练</button>
                <button v-else class="btn primary" data-testid="run-group" :disabled="busy"
                  @click="run(current.id)"><Play :size="15" fill="currentColor"/>开始演练</button>
                <button v-if="latest" class="run-result" data-testid="run-status" aria-live="polite" @click="showHistory(latest.id)">
                  {{ active ? '' : '上次 · ' }}{{ runLabel(latest) }}<ChevronRight :size="14"/>
                </button>
              </div>
              <button role="switch" class="switch" data-testid="group-enabled" :aria-checked="current.enabled"
                :disabled="busy" aria-label="每日定时" @click="save({ ...current, enabled: !current.enabled })">
                {{ current.enabled ? '定时已启用' : '定时已关闭' }}<i></i>
              </button>
            </section>
            <QueueList :group="display" :disabled="busy || active" :run="latest" @save="save"/>
          </div>
        </template>
      </div>
    </main>
  </div>
  <GroupDialog v-if="editor" :group="editor" :busy="busy" :active="scheduleActive(editor.id)"
    :error="error" @close="editor = undefined; error = ''" @save="saveEditor" @remove="removeGroup"/>
  <dialog ref="help" aria-labelledby="help-title" class="help">
    <header class="flex"><CalendarClock/><h2 id="help-title">演练模式</h2>
      <button class="icon-btn push" aria-label="关闭" @click="help?.close()"><X/></button>
    </header>
    <p>所有游戏均为模拟执行，每次尝试约 2 秒。不会启动游戏、登录账号或消耗资源。</p>
    <p>应用运行时按 Windows 本地时间每日触发一次，最小化不影响计时。关闭应用会中断演练，错过的时间不补跑。</p>
    <p>每组按顺序执行。选择“首次失败”可测试重试后恢复，选择“持续失败”可测试重试耗尽后继续下一款。</p>
    <p>其他组到点后自动排队。同组已在执行或排队时不会重复加入。关闭定时仍能手动演练。</p>
    <button class="btn primary push" @click="help?.close()">知道了</button>
  </dialog>
</template>

<style scoped>
.layout { display: grid; grid-template-columns: clamp(200px, 19.4vw, 256px) 1fr; height: 100vh; }
aside { background: #16171f; border-right: 1px solid #292933; display: flex; flex-direction: column; padding: 0 16px 20px; min-width: 0; }
.brand { height: 84px; padding-left: 9px; gap: 11px; font-weight: 700; font-size: 20px; letter-spacing: -.65px; }
.brand img { width: 33px; }
nav { border-bottom: 1px solid var(--line); padding-bottom: 19px; }
nav button, .link { width: 100%; gap: 12px; padding: 0 14px; height: 43px; border-radius: 9px; margin: 3px 0; font-weight: 500; color: #b7b9cb; }
nav button:hover, .link:hover { background: #22232d; }
nav button.selected { color: #bdb0ff; background: #302a4b; }
nav svg { width: 19px; height: 19px; }
.pulse { height: 7px; width: 7px; background: var(--lavender); border-radius: 50%; }
.my-groups { padding: 22px 12px 8px; gap: 8px; color: #9396a9; font-size: 12px; }
.my-groups span { font-size: 11px; background: #272831; padding: 1px 6px; border-radius: 5px; }
.links { flex: 1; min-height: 0; overflow-y: auto; }
.link { font-size: 13px; gap: 9px; padding: 0 12px; }
.link.chosen { background: #23242f; color: var(--white); }
.link.chosen svg { color: #c1b4ff; }
.link small { font-variant-numeric: tabular-nums; }
.about { gap: 10px; background: linear-gradient(115deg,#28263b,#21212d); color: #b9afff; padding: 13px; text-align: left; border-radius: 12px; border: 1px solid #363247; font-size: 13px; }
.about:hover { border-color: #666088; }
.about small { display: block; font-size: 11px; margin-top: 4px; color: #a6a4bf; }
.version { margin: 16px 7px 0; font-size: 11px; color: #84869a; }
.version span { float: right; }
main { min-width: 0; overflow-y: auto; }
.inner { max-width: 1160px; margin-inline: auto; padding: 0 clamp(22px, 3.1vw, 48px) 22px; }
.group-page { animation: enter .18s ease-out; }
.hero { isolation: isolate; position: relative; padding: 25px 30px; border-radius: 18px; background: #252039; overflow: hidden; border: 1px solid #ffffff12; }
.hero::before { content: ''; position: absolute; inset: 0; z-index: -1; background: url('./assets/dawn.svg') center / cover; }
.day::before { filter: hue-rotate(-38deg) brightness(1.1); }
.dusk::before { filter: hue-rotate(24deg) saturate(1.2); }
.night::before { filter: hue-rotate(-20deg) brightness(.66); }
.heading { gap: 7px; }
.heading h2 { max-width: 62%; font-size: 28px; letter-spacing: .5px; }
.heading button { color: #c6c3df; }
.facts { margin-top: 10px; color: #d2cfe7; font-size: 13px; font-variant-numeric: tabular-nums; }
.facts span { gap: 7px; }
.facts span + span { border-left: 1px solid #ffffff40; padding-left: 16px; margin-left: 16px; }
.actions { gap: 16px; margin-top: 24px; }
.actions .btn { padding: 0 20px; height: 37px; }
.run-result { gap: 2px; font-size: 13px; color: #e0ddf8; }
.switch { position: absolute; top: 19px; right: 20px; border: 1px solid #ffffff24; padding: 7px 10px 7px 13px; gap: 10px; background: #15152e80; border-radius: 18px; font-size: 12px; }
.switch i { background: #55556c; border-radius: 10px; width: 30px; padding: 3px; transition: background .2s; }
.switch i::after { content: ''; display: block; width: 12px; height: 12px; border-radius: 50%; background: white; transition: transform .18s; }
.switch[aria-checked=true] i { background: #9682ff; }
.switch[aria-checked=true] i::after { transform: translateX(12px); }
.warning { margin-top: 16px; background: #412832; padding: 10px 14px; border-radius: 9px; gap: 10px; color: #ffb6b7; }
.help { width: 430px; }
.help header { gap: 10px; }
.help p { line-height: 1.8; color: #b9bbd0; }
@media(max-width: 1000px) {
  aside { padding-inline: 10px; }
  .brand { font-size: 18px; }
  .hero { padding: 21px; }
  .hero::before { background-size: 100% 100%; }
}
</style>
