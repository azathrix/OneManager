<script setup lang="ts">
import { computed } from 'vue'
import { ChevronRight, LoaderCircle, Plus, RotateCw } from '@lucide/vue'
import type { FeedEntry } from '../useScheduler'
import GameIcon from '../GameIcon.vue'
import { coverFor, game, type Plugin } from '../model'

const props = defineProps<{
  plugins: Plugin[]
  installed: string[]
  reloadNeeded: boolean
  installing: boolean
  busy: boolean
  activeRun?: boolean
  loading: boolean
  checking: boolean
  loadingArtwork: Set<string>
  updatingPlugin: string
  feed: FeedEntry[]
}>()
const emit = defineEmits<{ open: [id: string]; install: [id: string]; reload: [] }>()
const onlyInstalled = defineModel<boolean>('onlyInstalled', { required: true })
const icons = defineModel<boolean>('icons', { required: true })
const artwork = computed(() => new Map(props.feed.map(entry => [entry.id,
  icons.value ? entry.iconSha256 ?? entry.coverSha256 : entry.coverSha256 ?? entry.iconSha256])))
const visibleGames = computed(() => props.plugins
  .filter(plugin => !onlyInstalled.value || props.installed.includes(plugin.gameId))
  .map(plugin => ({
    ...game(plugin.gameId, plugin.name),
    version: plugin.version,
    installed: props.installed.includes(plugin.gameId),
    cover: coverFor(plugin.gameId),
    pending: props.loadingArtwork.has(artwork.value.get(plugin.gameId) ?? ''),
  })))
</script>

<template>
  <header class="catalog-heading">
    <h1>游戏中心</h1>
    <span v-if="installing" class="catalog-progress" role="status"><LoaderCircle class="spin" :size="16"/>正在下载并校验插件</span>
    <span v-else-if="checking && plugins.length" class="catalog-progress" role="status" data-testid="catalog-checking">
      <LoaderCircle class="spin" :size="16"/>正在检查更新
    </span>
    <button v-else-if="reloadNeeded && !loading && !checking" type="button" class="btn secondary" data-testid="catalog-reload"
      title="部分内容加载失败，详情请查看设置" :disabled="busy" @click="emit('reload')"><RotateCw/>重新加载</button>
    <div class="choice" role="group" aria-label="游戏布局">
      <button type="button" :aria-pressed="!icons" data-testid="game-view-cover" @click="icons = false">封面</button>
      <button type="button" :aria-pressed="icons" data-testid="game-view-icons" @click="icons = true">图标</button>
    </div>
  </header>
  <div class="choice" role="group" aria-label="筛选游戏">
    <button type="button" :aria-pressed="!onlyInstalled" data-testid="game-filter-all" @click="onlyInstalled = false">全部游戏</button>
    <button type="button" :aria-pressed="onlyInstalled" data-testid="game-filter-installed"
      @click="onlyInstalled = true">已安装 {{ installed.length }}</button>
  </div>

  <ul v-if="visibleGames.length" class="game-cards" :class="{ icons }">
    <li v-for="entry in visibleGames" :key="entry.id">
      <button class="game-card" :class="{ 'has-art': !icons && entry.cover }" type="button"
        :style="{ '--game-color': entry.color }" :data-testid="'plugin-' + entry.id"
        :aria-label="(entry.installed ? '进入 ' : '安装插件 ') + entry.title"
        :disabled="busy || updatingPlugin === entry.id || (!entry.installed && (activeRun || loading))"
        :title="updatingPlugin === entry.id ? '正在更新插件' : activeRun && !entry.installed ? '运行结束后可安装插件' : undefined"
        @click="entry.installed ? emit('open', entry.id) : emit('install', entry.id)">
        <LoaderCircle v-if="entry.pending" class="spin art-spinner" aria-label="正在加载图片" :size="24"/>
        <GameIcon v-else-if="icons || !entry.cover" :id="entry.id" :title="entry.title"/>
        <img v-else class="game-cover" :src="entry.cover" alt="" draggable="false">
        <span class="card-caption">
          <span class="card-name">
            <strong>{{ entry.title }}</strong>
            <small v-if="!entry.installed && entry.version" data-testid="catalog-plugin-version">v{{ entry.version }}</small>
          </span>
          <ChevronRight v-if="entry.installed" :size="17" class="enter-icon" aria-hidden="true"/>
          <span v-else class="card-status"><Plus :size="14"/>安装插件</span>
        </span>
      </button>
    </li>
  </ul>
  <div v-else-if="loading || (checking && !plugins.length)" class="catalog-empty catalog-wait" role="status" data-testid="catalog-loading">
    <LoaderCircle class="spin" :size="28" aria-hidden="true"/>
    <span>正在加载插件</span>
  </div>
  <div v-else class="catalog-empty">
    <p>{{ onlyInstalled ? '还没有已安装的游戏。' : reloadNeeded ? '暂时无法加载插件。' : '游戏目录暂无插件。' }}</p>
    <button v-if="onlyInstalled" class="btn primary" type="button" @click="onlyInstalled = false"><Plus/>安装插件</button>
  </div>
</template>

<style scoped>
.catalog-heading { display: flex; justify-content: space-between; align-items: center; gap: 12px; margin: 5px 0 16px; }
.catalog-progress { display: inline-flex; align-items: center; gap: 7px; color: var(--muted); font-size: 12px; }
.catalog-wait { align-content: center; gap: 12px; min-height: 220px; font-size: 13px; }
.catalog-progress svg, .catalog-wait svg { color: var(--plugin-accent); }
.art-spinner { margin: auto; }
h1 { color: var(--white); font-size: 25px; margin-right: auto; }
.choice { display: inline-flex; gap: 3px; padding: 3px; border-radius: 10px; background: #eef0f6; }
.choice button { border-radius: 8px; min-height: 29px; padding: 4px 11px; color: #485675; font-size: 13px; }
.choice button[aria-pressed=true] { color: var(--plugin-accent); background: #fff; box-shadow: 0 1px 4px #2930641c; font-weight: 600; }
.game-cards {
  display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 16px;
  list-style: none; margin: 18px 0 0; padding: 0;
}
.game-card {
  position: relative; isolation: isolate; display: flex; align-items: end;
  width: 100%; aspect-ratio: 2; overflow: hidden; text-align: left;
  border-radius: 14px; padding: 12px 14px; color: #fff;
  background: linear-gradient(125deg, color-mix(in srgb, var(--game-color) 38%, #223257), #171f39);
  box-shadow: 0 4px 12px #20294818; transition: box-shadow .16s, transform .16s;
}
.game-card:disabled { opacity: 1; }
.game-card:not(:disabled):hover { transform: translateY(-2px); box-shadow: 0 7px 17px #20294838; }
.game-card.has-art::after {
  position: absolute; inset: 0; z-index: -1; content: '';
  background: linear-gradient(0deg, #0e132bea 0%, #11173088 37%, #11173000 76%);
}
.game-cover { position: absolute; inset: 0; z-index: -2; width: 100%; height: 100%; object-fit: cover; }
.game-cards:not(.icons) .game-card:not(.has-art) {
  flex-direction: column; align-items: stretch; justify-content: space-between; gap: 10px;
}
.game-cards:not(.icons) .game-card :deep(.game-icon) {
  --game-monogram-size: 23px; width: 56px; border-radius: 13px; margin: auto;
}
.card-caption { display: flex; gap: 5px 8px; flex-wrap: wrap; justify-content: space-between; align-items: center; width: 100%; }
.card-name { display: grid; gap: 2px; }
.card-caption strong { font-size: 16px; line-height: 1.25; overflow-wrap: anywhere; }
.card-name small { color: #e0e7fc; font-size: 11px; }
.card-status {
  display: inline-flex; align-items: center; gap: 3px; color: #fff; padding: 4px 7px; font-size: 12px; font-weight: 600;
  border: 1px solid #d5ddf380; border-radius: 7px; background: #101939a6; white-space: nowrap;
}
.enter-icon { margin-left: auto; }
.game-cards.icons { grid-template-columns: repeat(auto-fill, minmax(min(145px, 100%), 1fr)); }
.icons .game-card {
  aspect-ratio: auto; min-height: 146px; flex-direction: column; align-items: center; justify-content: center;
  gap: 10px; background: #fff; border: 1px solid var(--line); color: var(--white);
}
.icons .game-card :deep(.game-icon) { --game-monogram-size: 22px; width: 56px; border-radius: 13px; }
.icons .card-caption { flex-direction: column; text-align: center; }
.icons .card-name small { color: var(--muted); }
.icons .card-status { color: var(--plugin-accent); border-color: #d8ddfe; background: #f1f2ff; }
.icons .enter-icon { display: none; }
.catalog-empty { display: grid; justify-items: center; padding: 45px 12px; color: var(--muted); }
@container (max-width: 780px) {
  .game-cards { grid-template-columns: repeat(2, minmax(0, 1fr)); }
}
@container (max-width: 460px) {
  .game-cards { grid-template-columns: minmax(0, 1fr); }
}
</style>
