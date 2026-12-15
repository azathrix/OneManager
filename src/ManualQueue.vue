<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ArrowDown, ArrowUp, ClipboardList, ListOrdered, Play, Plus, X } from '@lucide/vue'
import GameIcon from './GameIcon.vue'
import { game, type Plugin, type Profile } from './model'
import { moveTo } from './plugins/sortable'

const props = defineProps<{ profiles: Profile[]; installed: Plugin[]; busy: boolean }>()
const emit = defineEmits<{ run: [profiles: Profile[]]; games: []; createTable: [gameId: string] }>()

type QueueGame = { gameId: string; profileIds: string[] }
const queueKey = 'onemanager.manualQueue.v1'

function restoreQueue(): QueueGame[] {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(queueKey) ?? '[]')
    if (Array.isArray(stored)) {
      return stored.filter(entry => typeof entry?.gameId === 'string' && Array.isArray(entry.profileIds) &&
        entry.profileIds.length && entry.profileIds.every((id: unknown) => typeof id === 'string'))
    }
  } catch {
    // 本地存储无法读取时，本次会话从空队列开始。
  }
  return []
}

const queue = ref(restoreQueue())
watch(queue, value => {
  try {
    localStorage.setItem(queueKey, JSON.stringify(value))
  } catch {
    // 本地存储受限时，仍可使用本次会话的队列。
  }
}, { deep: true })

const choices = computed(() => props.installed.map(plugin => ({
  gameId: plugin.gameId, name: plugin.name,
  profiles: props.profiles.filter(profile => profile.gameId === plugin.gameId),
})))
const hasProfiles = computed(() => choices.value.some(entry => entry.profiles.length))
const rows = computed(() => queue.value.map(entry => {
  const plugin = choices.value.find(choice => choice.gameId === entry.gameId)
  return {
    gameId: entry.gameId, name: plugin?.name ?? game(entry.gameId).title,
    profiles: entry.profileIds.map(id => {
      const profile = props.profiles.find(profile => profile.id === id && profile.gameId === entry.gameId)
      return { id, name: profile?.name ?? '任务表已删除', profile: plugin ? profile : undefined }
    }),
  }
}))
const queuedCount = computed(() => rows.value.reduce((count, entry) => count + entry.profiles.length, 0))
const runnable = computed(() => rows.value.flatMap(entry => entry.profiles.flatMap(row => row.profile ? [row.profile] : [])))
const staleCount = computed(() => queuedCount.value - runnable.value.length)
const canRun = computed(() => !props.busy && queuedCount.value > 0 && !staleCount.value)

function isSelected(profile: Profile) {
  return queue.value.some(entry => entry.gameId === profile.gameId && entry.profileIds.includes(profile.id))
}

function remove(gameId: string, profileId: string) {
  const index = queue.value.findIndex(entry => entry.gameId === gameId)
  if (index < 0) return
  const entry = queue.value[index]
  entry.profileIds = entry.profileIds.filter(id => id !== profileId)
  if (!entry.profileIds.length) queue.value.splice(index, 1)
}

function toggle(profile: Profile) {
  if (props.busy) return
  if (isSelected(profile)) remove(profile.gameId, profile.id)
  else {
    const entry = queue.value.find(item => item.gameId === profile.gameId)
    if (entry) entry.profileIds.push(profile.id)
    else queue.value.push({ gameId: profile.gameId, profileIds: [profile.id] })
  }
}

function moveGame(index: number, offset: number) {
  const ordered = moveTo(queue.value, index, index + offset)
  if (ordered) queue.value = ordered
}

function moveProfile(gameIndex: number, index: number, offset: number) {
  const entry = queue.value[gameIndex]
  const ordered = moveTo(entry.profileIds, index, index + offset)
  if (ordered) entry.profileIds = ordered
}
</script>

<template>
  <section class="manual-queue" data-testid="manual-queue" aria-labelledby="manual-title">
    <header class="queue-header">
      <span class="queue-symbol"><ListOrdered :size="21"/></span>
      <div>
        <h2 id="manual-title">手动调度</h2>
        <p>选取已保存的任务表，按队列顺序运行本轮。</p>
      </div>
      <button type="button" class="btn primary" data-testid="run-manual" :disabled="!canRun" @click="emit('run', runnable)">
        <Play :size="15" fill="currentColor"/>运行队列
      </button>
    </header>
    <div class="queue-body">
      <section class="pane" aria-labelledby="manual-choices">
        <h3 id="manual-choices">可选任务表</h3>
        <div v-if="!choices.length" class="queue-empty">
          <p>安装游戏插件后，就可以创建并选择任务表。</p>
          <button type="button" class="btn secondary" data-testid="create-table-cta" @click="emit('games')"><Plus :size="15"/>去游戏中心</button>
        </div>
        <div v-else class="pane-list choices">
          <div v-for="(entry, index) in choices" :key="entry.gameId" class="choice-group">
            <div class="game-heading"><GameIcon :id="entry.gameId" :title="entry.name"/><strong class="truncate" :title="entry.name">{{ entry.name }}</strong></div>
            <label v-for="profile in entry.profiles" :key="profile.id" class="profile-choice">
              <input type="checkbox" data-testid="manual-profile" :data-game-id="entry.gameId" :data-profile-id="profile.id"
                :checked="isSelected(profile)" :disabled="busy" @change="toggle(profile)">
              <span class="truncate" :title="profile.name">{{ profile.name }}</span>
            </label>
            <div v-if="!entry.profiles.length" class="choice-empty">
              <small>暂无已保存的任务表</small>
              <button type="button" class="text-action" :data-testid="!hasProfiles && index === 0 ? 'create-table-cta' : 'manual-create-table'"
                :data-game-id="entry.gameId" :disabled="busy" @click="emit('createTable', entry.gameId)"><Plus :size="14"/>创建任务表</button>
            </div>
          </div>
        </div>
      </section>

      <section class="pane" aria-labelledby="manual-order">
        <div class="pane-heading"><h3 id="manual-order">执行队列</h3><small v-if="queuedCount" role="status">{{ queuedCount }} 张任务表</small></div>
        <div v-if="!rows.length" class="queue-empty order-empty"><ClipboardList :size="26"/><p>已选任务表会显示在这里。</p></div>
        <ol v-else class="pane-list game-list">
          <li v-for="(entry, gameIndex) in rows" :key="entry.gameId" data-testid="manual-queue-game" :data-game-id="entry.gameId" class="queue-game">
            <div class="game-heading">
              <GameIcon :id="entry.gameId" :title="entry.name"/><strong class="truncate" :title="entry.name">{{ entry.name }}</strong>
              <div v-if="rows.length > 1" class="row-actions">
                <button type="button" class="icon-btn" data-testid="manual-game-up" :aria-label="`上移${entry.name}`" title="上移游戏"
                  :disabled="busy || gameIndex === 0" @click="moveGame(gameIndex, -1)"><ArrowUp :size="15"/></button>
                <button type="button" class="icon-btn" data-testid="manual-game-down" :aria-label="`下移${entry.name}`" title="下移游戏"
                  :disabled="busy || gameIndex + 1 === rows.length" @click="moveGame(gameIndex, 1)"><ArrowDown :size="15"/></button>
              </div>
            </div>
            <ol class="profile-list">
              <li v-for="(row, index) in entry.profiles" :key="row.id" class="profile-row" data-testid="manual-queue-row"
                :data-game-id="entry.gameId" :data-profile-id="row.id">
                <span class="truncate" :title="row.name">{{ row.name }}</span>
                <small v-if="!row.profile" class="stale-label">不可用</small>
                <div class="row-actions">
                  <template v-if="entry.profiles.length > 1">
                    <button type="button" class="icon-btn" data-testid="manual-row-up" :aria-label="`上移${row.name}`" title="上移任务表"
                      :disabled="busy || index === 0" @click="moveProfile(gameIndex, index, -1)"><ArrowUp :size="14"/></button>
                    <button type="button" class="icon-btn" data-testid="manual-row-down" :aria-label="`下移${row.name}`" title="下移任务表"
                      :disabled="busy || index + 1 === entry.profiles.length" @click="moveProfile(gameIndex, index, 1)"><ArrowDown :size="14"/></button>
                  </template>
                  <button type="button" class="icon-btn remove" data-testid="manual-row-remove" :aria-label="`移除${row.name}`" title="移除任务表"
                    :disabled="busy" @click="remove(entry.gameId, row.id)"><X :size="15"/></button>
                </div>
              </li>
            </ol>
          </li>
        </ol>
      </section>
    </div>
    <p v-if="staleCount" class="queue-warning" data-testid="manual-queue-stale" role="status">
      {{ staleCount }} 张任务表已删除或所属游戏的插件不可用，请移除不可用项后再运行。
    </p>
  </section>
</template>

<style scoped>
.manual-queue { border: 1px solid var(--line); border-radius: 14px; background: #fff; box-shadow: var(--shadow); }
.queue-header { display: grid; grid-template-columns: auto minmax(0, 1fr) auto; align-items: center; gap: 11px; padding: 15px 17px; border-bottom: 1px solid var(--line); }
.queue-symbol { display: grid; place-items: center; width: 40px; height: 40px; border: 1px solid #e9e9fa; border-radius: 11px; background: #f3f3ff; color: var(--accent); }
.queue-header h2 { font-size: 17px; }
.queue-header p { margin: 3px 0 0; color: var(--muted); font-size: 12px; }
.queue-header .btn:disabled { border: 1px solid #e1e3ed; background: #f1f2f8; color: #5f6984; box-shadow: none; opacity: 1; }
.queue-body { display: grid; grid-template-columns: minmax(0, 5fr) minmax(0, 6fr); }
.pane { min-width: 0; padding: 12px 16px 15px; }
.pane + .pane { border-left: 1px solid var(--line); }
.pane h3 { flex: none; margin: 0; font-size: 13px; line-height: 20px; }
.pane-heading { display: flex; gap: 6px; align-items: center; justify-content: space-between; }
.pane-list { display: grid; align-content: start; gap: 8px; max-height: 315px; margin: 8px 0 0; overflow: auto; padding: 0 3px 3px 0; }
.choice-group, .queue-game { min-width: 0; border: 1px solid var(--line); border-radius: 9px; }
.game-heading, .profile-row, .profile-choice, .choice-empty { display: flex; align-items: center; gap: 8px; padding: 6px 9px; }
.game-heading { min-height: 37px; background: #f8f9fd; border-radius: 8px 8px 0 0; }
.game-heading .game-icon { width: 23px; border-radius: 6px; --game-monogram-size: 10px; }
.game-heading strong { font-size: 13px; }
.profile-choice, .profile-row, .choice-empty { min-height: 33px; border-top: 1px solid #edf0f5; font-size: 13px; }
.profile-choice { cursor: pointer; }
.profile-choice:hover, .profile-choice:focus-within { background: #f6f7ff; }
.profile-choice input { flex: none; margin: 0; accent-color: var(--accent); }
.choice-empty { justify-content: space-between; flex-wrap: wrap; }
.text-action { gap: 4px; color: var(--accent); font-size: 12px; }
.text-action:hover:not(:disabled) { text-decoration: underline; }
.profile-list, .game-list { list-style: none; }
.profile-list { margin: 0; padding: 0; }
.row-actions { display: flex; flex: none; gap: 1px; margin-left: auto; }
.row-actions .icon-btn { width: 25px; height: 24px; }
.row-actions .remove:hover:not(:disabled) { background: #fff0f2; color: #a92940; }
.queue-empty { display: grid; justify-items: start; align-content: center; gap: 9px; min-height: 101px; margin-top: 8px; padding: 12px; border: 1px dashed var(--line); border-radius: 9px; background: #fafbfe; color: var(--muted); }
.queue-empty p { margin: 0; font-size: 13px; line-height: 1.4; }
.order-empty { justify-items: center; text-align: center; }
.order-empty svg { color: #727cb2; }
.stale-label { flex: none; color: #993447; }
.queue-warning { margin: 0 16px 13px; padding: 7px 9px; border-radius: 7px; color: #993447; background: #fff2f3; font-size: 12px; }
@media (max-width: 750px) {
  .queue-body { grid-template-columns: minmax(0, 1fr); }
  .pane + .pane { border-left: 0; border-top: 1px solid var(--line); }
}
</style>
