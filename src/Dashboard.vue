<script setup lang="ts">
import { computed } from 'vue'
import { ChevronDown, ChevronRight, Clock3, Play, Plus, Square } from '@lucide/vue'
import { attemptIndex, coverFor, game, resolveGroup, statusLabel, stepRows, weekdays, type Group, type Item, type Plugin, type Profile, type Run } from './model'
import GameIcon from './GameIcon.vue'
import HistoryView from './HistoryView.vue'

const props = defineProps<{
  groups: Group[]; profiles: Profile[]; plugins: Plugin[]; runs: Run[]; active?: Run
  current?: Group; ready: boolean; busy: boolean; today: number; hasGames: boolean
}>()
const emit = defineEmits<{ select: [id: string]; games: []; schedule: []; cancel: [id: string]; run: [group: Group]; locate: [gameId: string, profileId?: string] }>()
const plan = computed(() => props.active?.group ?? (props.current && resolveGroup(props.current, props.profiles, props.today)))
const items = computed(() => plan.value?.items ?? [])
const gameCount = computed(() => new Set(items.value.map(item => item.gameId)).size)
const taskCount = (item: Item) => Array.isArray(item.config?.tasks) ? item.config.tasks.filter(row => row.enabled !== false).length : 1
const total = computed(() => items.value.reduce((sum, item) => sum + taskCount(item), 0))
const last = computed(() => props.active?.attempts.at(-1))
const index = computed(() => props.active && last.value ? attemptIndex(props.active, last.value) : 0)
const focus = computed(() => items.value[index.value])
const artwork = computed(() => coverFor(focus.value?.gameId ?? props.current?.items[0]?.gameId ?? props.plugins[0]?.gameId ?? 'wuthering-waves'))
const message = computed(() => last.value?.status === 'running' ? last.value.message : '')
const rows = computed(() => focus.value ? stepRows(props.plugins, focus.value, last.value) : [])
const position = computed(() => rows.value.findIndex(r => r.result?.status === 'running'))
const step = computed(() => rows.value[position.value])
const progressNote = computed(() => {
  if (!step.value) return ''
  const note = step.value.result?.message || message.value
  return note?.replace(/^\d+\/\d+\s*/, '') === step.value.name ? '' : note
})
const next = computed(() => {
  const item = items.value[index.value + 1]
  return rows.value[position.value + 1]?.name ?? (item && game(item.gameId).title + ' ' + (item.profileName || ''))
})
const completed = computed(() => {
  const run = props.active
  if (!run) return 0
  const done = new Set(run.attempts.filter(a => a.status === 'success').map(a => attemptIndex(run, a)))
  return items.value.reduce((n, item, i) => n + (done.has(i) ? taskCount(item) : 0), 0)
})
const needsTable = computed(() => !props.profiles.length)
</script>

<template>
  <div>
    <header class="top"><h1>控制台</h1><small>{{ weekdays[today - 1] }} · 本地时间</small></header>
    <section class="hero">
      <img v-if="artwork" :src="artwork" alt="">
      <div v-if="active" class="content">
        <div class="meta on"><i/>{{ statusLabel(active.status) }} · {{ active.trigger === 'manual' ? '手动调度' : '定时调度' }}</div>
        <h2 class="truncate">{{ active.group.name }}</h2>
        <div v-if="focus" class="flex stage">
          <GameIcon :id="focus.gameId"/><b>{{ game(focus.gameId).title }}</b>
          <span class="truncate">{{ focus.profileName || '旧版任务' }}</span><ChevronRight :size="13"/>
          <span class="truncate" :title="message" data-testid="live-message">{{ step?.name || message || '等待执行' }}</span>
        </div>
        <small v-if="progressNote" class="progress-note" data-testid="live-detail" aria-live="polite">{{ progressNote }}</small>
        <progress :value="completed + Math.max(0,position)" :max="total || 1" aria-label="任务进度"/>
        <div class="flex actions">
          <button class="btn danger" data-testid="cancel-run" :disabled="busy" @click="emit('cancel', active.id)">
            <Square :size="12" fill="currentColor"/>取消本轮
          </button>
          <small class="truncate">
            {{ last && last.number > 1 ? '重试 ' + (last.number - 1) + ' · ' : '' }}
            {{ step ? '表内第 ' + (position + 1) + ' / ' + rows.length + ' 项' : '已完成 ' + completed + ' / ' + total + ' 项' }}
            {{ next ? ' · 下一步 ' + next : '' }}
          </small>
        </div>
      </div>
      <div v-else-if="current" class="content">
        <div class="meta"><i/>手动调度 · {{ weekdays[today - 1] }}</div>
        <label class="switcher">
          <span class="truncate" data-testid="group-title">{{ current.name }}</span><ChevronDown/>
          <select aria-label="选择调度表" data-testid="dashboard-select" :value="current.id"
            @change="emit('select', ($event.target as HTMLSelectElement).value)">
            <option v-for="group in groups" :key="group.id" :value="group.id">{{ group.name }}</option>
          </select>
        </label>
        <div class="flex info">
          <Clock3 :size="15"/><span data-testid="group-clock">{{ current.enabled ? '定时 ' + current.time : '定时关闭' }}</span>
          <span v-if="items.length">{{ gameCount }} 款游戏 · {{ items.length }} 张任务表 · {{ total }} 项任务</span>
          <span v-else>{{ plan ? '今天没有安排任务' : '请检查任务表引用' }}</span>
        </div>
        <div class="flex actions">
          <button class="btn primary" data-testid="run-group" :disabled="busy || !items.length" @click="emit('run',current)">
            <Play fill="currentColor" :size="13"/>立即运行
          </button>
          <button class="btn secondary" @click="emit('schedule')">管理调度表<ChevronRight :size="14"/></button>
        </div>
      </div>
      <div v-else-if="ready" class="content">
        <div class="meta"><i/>开始使用</div>
        <h2>{{ !hasGames ? '添加你的第一款游戏' : needsTable ? '创建第一张任务表' : '安排第一次调度' }}</h2>
        <p>{{ !hasGames ? '先安装游戏插件，再从预设中选择要执行的任务。' : needsTable ? '进入已安装的游戏，选择预设或自行编排任务。' : '把任务表加入调度表，就能手动运行或按周定时。' }}</p>
        <button v-if="!hasGames || needsTable" class="btn primary" data-testid="create-table-cta" @click="emit('games')">
          <Plus/>{{ hasGames ? '创建任务表' : '安装插件' }}
        </button>
        <button v-else class="btn primary" @click="emit('schedule')"><Plus/>前往调度中心</button>
      </div>
      <div v-else class="content">正在读取调度表…</div>
    </section>
    <HistoryView :runs="runs" :plugins="plugins" :busy="busy" @cancel="emit('cancel',$event)"
      @locate="(gameId,id) => emit('locate',gameId,id)"/>
  </div>
</template>

<style scoped>
.hero { position: relative; background: linear-gradient(100deg,#f2f5ff,#e4e9ff); border-radius: 17px; overflow: hidden; color: #212c58; }
.hero > img { position: absolute; right: 0; width: 60%; height: 100%; object-fit: cover; object-position: 74% 42%; mask-image: linear-gradient(100deg,transparent 5%,#0001 27%,black 70%); }
.content { position: relative; width: 59%; padding: 24px 28px; min-height: 220px; display: flex; flex-direction: column; align-items: flex-start; justify-content: center; animation: enter .2s ease-out; }
.meta, .info, p, .stage { color: #3e4f76; font-size: 13px; gap: 9px; }
.meta { display: flex; align-items: center; font-size: 12px; }
.meta i { width: 7px; height: 7px; background: #12ad83; border-radius: 50%; box-shadow: 0 0 0 3px #12ad8328; margin-left: 3px; }
.on i { background: var(--accent); box-shadow: 0 0 0 3px #5159cd33; }
.switcher, h2 { position: relative; max-width: 100%; display: flex; align-items: center; margin: 10px 0; font-size: 27px; font-weight: 700; gap: 9px; }
.switcher:focus-within { outline: 2px solid var(--accent); }
select { position: absolute; inset: 0; width: 100%; opacity: 0; font-size: 15px; }
.info span + span { margin-left: 4px; padding-left: 13px; border-left: 1px solid #c3cae2; }
p { margin: 0 0 20px; line-height: 1.7; }
.actions { margin-top: 20px; gap: 11px; max-width: 100%; }
.actions .btn { flex-shrink: 0; }
.btn { height: 40px; border-radius: 10px; padding-inline: 17px; gap: 9px; }
.secondary { background: #ffffffbc; border-color: #dfe2f3; }
.stage { max-width: 100%; }
.stage b { flex-shrink: 0; }
.progress-note { margin-top: 7px; font-size: 12px; line-height: 1.5; color: #3e4f76; overflow-wrap: anywhere; }
.on + h2 { font-size: 22px; display: block; }
.game-icon { width: 28px; border-radius: 8px; }
progress { width: min(100%,375px); height: 5px; margin-top: 13px; border: none; appearance: none; }
progress::-webkit-progress-bar { background: #dae0f4; border-radius: 5px; }
progress::-webkit-progress-value { background: var(--accent); border-radius: 5px; transition: width .25s; }
</style>
