<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { Cpu, Download, GitFork, LoaderCircle, Package, Plus, RefreshCw, Trash2, Wrench } from '@lucide/vue'
import packageInfo from '../package.json'
import type { EnvironmentReport } from './model'
import { isNewer, type RepositoryPreferences, type UpdatePolicy } from './updatePolicy'

interface Release {
  version: string
  notes: string
  sha256: string
}

interface PluginRelease extends Release {
  id: string
  name: string
  repo: string
  installedVersion?: string | null
}

const props = defineProps<{
  status?: { warnings: string[]; app?: Release | null; plugins: PluginRelease[] } | null
  loading: boolean
  busy: boolean
  updatingPlugin: string
  downloading: boolean
  downloadPath: string
  downloadError: string
  devToolsEnabled?: boolean
  active?: boolean
}>()
const emit = defineEmits<{ refresh: []; update: [id: string]; saved: [policy: UpdatePolicy, sourcesChanged: boolean]; download: []; toggleDevTools: [enabled: boolean] }>()

const debugBridge = ref<{
  enabled: boolean
  running: boolean
  port: number
  url: string
  skipClaimDebug: boolean
}>({
  enabled: false,
  running: false,
  port: 17420,
  url: 'http://127.0.0.1:17420',
  skipClaimDebug: false,
})
const debugBridgeError = ref('')
const debugBridgeBusy = ref(false)

async function refreshDebugBridge() {
  try {
    const res = await invoke<typeof debugBridge.value>('dev_debug_bridge_status')
    debugBridge.value = res
    debugBridgeError.value = ''
  } catch {
    // 旧宿主无此命令时静默
  }
}

async function updateDebugBridge(enabled: boolean, skipClaimDebug: boolean) {
  debugBridgeBusy.value = true
  debugBridgeError.value = ''
  try {
    const res = await invoke<typeof debugBridge.value>('dev_set_debug_bridge', {
      enabled,
      port: debugBridge.value.port || 17420,
      skipClaimDebug,
    })
    debugBridge.value = res
    try {
      localStorage.setItem('om_debug_bridge_enabled', res.enabled ? 'true' : 'false')
      localStorage.setItem('om_debug_skip_claim', res.skipClaimDebug ? 'true' : 'false')
    } catch {
      // 忽略存储受限场景
    }
  } catch (e) {
    debugBridgeError.value = String(e)
  } finally {
    debugBridgeBusy.value = false
  }
}

function onDebugBridgeToggle(event: Event) {
  const checked = (event.target as HTMLInputElement).checked
  void updateDebugBridge(checked, debugBridge.value.skipClaimDebug)
}

function onSkipClaimToggle(event: Event) {
  const checked = (event.target as HTMLInputElement).checked
  void updateDebugBridge(debugBridge.value.enabled, checked)
}

function onDevToolsChange(event: Event) {
  const checked = (event.target as HTMLInputElement).checked
  try {
    localStorage.setItem('om_dev_tools_enabled', checked ? 'true' : 'false')
  } catch {
    // 忽略存储受限场景
  }
  emit('toggleDevTools', checked)
}

const official = 'azathrix/OneManager'
const maxSources = 8
const localVersion = packageInfo.version
const sources = ref<{ key: number; value: string }[]>([])
const proxy = ref('')
const updatePolicy = ref<UpdatePolicy>('auto')
const original = ref<RepositoryPreferences>()
const sourceList = ref<HTMLElement>()
const reading = ref(false)
const saving = ref(false)
const settingsError = ref('')
const settingsMessage = ref('')
let sourceKey = 0

const envReport = ref<EnvironmentReport | null>(null)
const envLoading = ref(false)
const envError = ref('')

function formatBytes(bytes: number) {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B'
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
}

async function loadEnvironment() {
  envLoading.value = true
  envError.value = ''
  try {
    envReport.value = await invoke<EnvironmentReport>('check_environment')
  } catch (error) {
    envError.value = `检测运行环境失败：${String(error)}`
  } finally {
    envLoading.value = false
  }
}

const preferences = computed<RepositoryPreferences>(() => ({
  sources: sources.value.map(row => row.value.trim()), proxy: proxy.value.trim(), updatePolicy: updatePolicy.value,
}))
const changed = computed(() => Boolean(original.value) && JSON.stringify(preferences.value) !== JSON.stringify(original.value))
const hasOfficial = computed(() => sources.value.some(row => row.value.trim().toLowerCase() === official.toLowerCase()))
const sourceError = computed(() => {
  const repos = preferences.value.sources
  if (!repos.length) return '请至少保留 1 个注册表或插件仓库。'
  if (repos.some(repo => repo.length > 160 || !/^[a-z\d._-]+\/[a-z\d._-]+$/i.test(repo) || repo.split('/').some(part => part === '.' || part === '..'))) {
    return '请按 owner/repo 格式填写每个仓库。'
  }
  if (new Set(repos.map(repo => repo.toLowerCase())).size !== repos.length) return '请移除重复的仓库。'
  return ''
})
const proxyError = computed(() => {
  const address = preferences.value.proxy
  if (!address || address === 'direct') return ''
  const formatError = '请输入有效的 HTTP、HTTPS、SOCKS5 或 SOCKS5H 代理地址。'
  if (!/^(https?|socks5h?):\/\//i.test(address) || /\s/.test(address)) return formatError
  if (address.includes('@')) return '代理地址不能包含账号或密码。'
  try {
    const url = new URL(address)
    if (!url.hostname || (url.pathname !== '' && url.pathname !== '/') || url.search || url.hash) return formatError
    return ''
  } catch {
    return formatError
  }
})
const canSave = computed(() => changed.value && !sourceError.value && !proxyError.value && !saving.value && !props.loading)
const managerRelease = computed(() => props.status?.app)
const managerUpdate = computed(() => Boolean(managerRelease.value && isNewer(managerRelease.value.version, localVersion)))

function setPreferences(settings: RepositoryPreferences) {
  const list = settings.sources.length ? [...settings.sources] : [official]
  sources.value = list.map(value => ({ key: ++sourceKey, value }))
  proxy.value = settings.proxy
  updatePolicy.value = settings.updatePolicy ?? 'auto'
  original.value = { sources: list, proxy: settings.proxy, updatePolicy: updatePolicy.value }
}

async function load() {
  reading.value = true
  settingsError.value = ''
  try {
    setPreferences(await invoke<RepositoryPreferences>('repository_settings'))
  } catch (error) {
    settingsError.value = String(error)
  } finally {
    reading.value = false
  }
}

async function addSource() {
  sources.value.push({ key: ++sourceKey, value: '' })
  await nextTick()
  sourceList.value?.querySelector<HTMLInputElement>('li:last-child input')?.focus()
}

function restoreOfficial() {
  if (hasOfficial.value || sources.value.length >= maxSources) return
  sources.value.unshift({ key: ++sourceKey, value: official })
}

async function save() {
  if (!canSave.value) return
  saving.value = true
  settingsError.value = ''
  settingsMessage.value = ''
  try {
    const settings = preferences.value
    const sourcesChanged = settings.proxy !== original.value?.proxy ||
      JSON.stringify(settings.sources) !== JSON.stringify(original.value?.sources)
    await invoke('save_repository_settings', { settings })
    setPreferences(settings)
    settingsMessage.value = '仓库设置已保存。'
    emit('saved', settings.updatePolicy, sourcesChanged)
  } catch (error) {
    settingsError.value = String(error)
  } finally {
    saving.value = false
  }
}

defineExpose({ hasDraft: () => changed.value || saving.value })
watch(() => props.active, active => {
  if (active) void loadEnvironment()
})
onMounted(() => {
  void load()
  void loadEnvironment()
  void refreshDebugBridge()
})
</script>

<template>
  <section class="repository-settings" data-testid="repository-settings" aria-labelledby="repository-settings-title">
    <header class="top">
      <h1 id="repository-settings-title">设置</h1>
      <button type="button" class="btn secondary" data-testid="repository-refresh" :disabled="loading || saving" @click="emit('refresh')">
        <RefreshCw :class="{ spin: loading }" :size="15"/>{{ loading ? '正在刷新' : '刷新索引' }}
      </button>
    </header>

    <div class="settings-grid">
      <section class="card" aria-labelledby="repository-sources-title">
        <header class="card-title"><span class="card-icon"><GitFork :size="18"/></span><h2 id="repository-sources-title">仓库与代理</h2></header>
        <form class="config" @submit.prevent="save">
          <fieldset :disabled="!original || saving">
            <label class="field-label" for="repository-update-policy">启动时更新</label>
            <select id="repository-update-policy" v-model="updatePolicy" data-testid="repository-update-policy" aria-describedby="update-policy-help">
              <option value="auto">自动更新</option>
              <option value="notify">仅提醒</option>
              <option value="manual">手动检查</option>
            </select>
            <p id="update-policy-help" class="muted help">
              {{ updatePolicy === 'auto' ? '启动时下载新版管理器并更新已启用的官方插件。重启和第三方更新需确认。'
                : updatePolicy === 'notify' ? '启动时检查并显示新版，由你决定何时下载或安装。'
                : '启动时读取本地缓存。点「刷新索引」检查更新。' }}
            </p>
            <label class="field-label" for="repository-proxy">应用内代理</label>
            <input id="repository-proxy" v-model="proxy" data-testid="repository-proxy" type="text" maxlength="256"
              placeholder="http://127.0.0.1:7890" spellcheck="false" autocomplete="off" :aria-invalid="Boolean(proxyError)"
              aria-describedby="proxy-help">
            <p id="proxy-help" class="muted help">留空使用系统代理。填 direct 使用直连，也支持 socks5h:// 代理地址。</p>
            <p v-if="proxyError" class="form-error">{{ proxyError }}</p>

            <div class="source-heading">
              <h3>注册表与插件仓库</h3>
              <div class="flex">
                <button v-if="!hasOfficial && sources.length < maxSources" type="button" class="text-action" data-testid="repository-source-restore" @click="restoreOfficial">
                  恢复官方
                </button>
                <button type="button" class="text-action" data-testid="repository-source-add" :disabled="sources.length >= maxSources" @click="addSource">
                  <Plus :size="15"/>添加仓库
                </button>
              </div>
            </div>
            <ul ref="sourceList" class="source-list">
              <li v-for="(source, index) in sources" :key="source.key" class="source-row">
                <input v-model="source.value" data-testid="repository-source" :aria-label="source.value.trim().toLowerCase() === official.toLowerCase() ? '官方仓库' : `仓库 ${index + 1}`" type="text"
                  placeholder="owner/repo" spellcheck="false" autocomplete="off" maxlength="160">
                <span v-if="source.value.trim().toLowerCase() === official.toLowerCase()" class="official">官方</span>
                <button type="button" class="icon-btn remove" data-testid="repository-source-remove"
                  :disabled="sources.length <= 1" :aria-label="`移除仓库 ${index + 1}`" @click="sources.splice(index, 1)"><Trash2 :size="15"/></button>
              </li>
            </ul>
            <p class="muted help">可自由修改注册表或插件仓库（owner/repo），注册表会自动指引其下属插件仓库。管理器本体更新仅来自官方仓库 {{ official }}。</p>
            <p v-if="sourceError" class="form-error">{{ sourceError }}</p>
          </fieldset>
          <p v-if="settingsError" class="form-error" role="alert">{{ settingsError }}</p>
          <footer class="form-footer">
            <span v-if="reading" class="muted" role="status">正在读取仓库设置…</span>
            <span v-else-if="changed" class="muted">有未保存的更改</span>
            <span v-else-if="settingsMessage" class="muted" role="status">{{ settingsMessage }}</span>
            <button v-if="!original && !reading" type="button" class="btn secondary push" @click="load">重新读取</button>
            <div v-else class="flex push form-actions">
              <button v-if="changed" type="button" class="btn secondary" :disabled="saving" @click="original && setPreferences(original)">取消</button>
              <button type="submit" class="btn primary" data-testid="repository-settings-save" :disabled="!canSave">
                {{ saving ? '正在保存' : '保存设置' }}
              </button>
            </div>
          </footer>
        </form>
      </section>

      <section class="card" aria-labelledby="repository-manager-title">
        <header class="card-title"><span class="card-icon"><Download :size="18"/></span><h2 id="repository-manager-title">管理器更新</h2></header>
        <div class="manager-update">
          <div class="versions">
            <div><small>当前版本</small><strong data-testid="repository-app-local">{{ localVersion }}</strong></div>
            <div><small>远程版本</small><strong data-testid="repository-app-version">{{ managerRelease?.version || '—' }}</strong></div>
          </div>
          <p class="muted">更新包来自官方仓库 {{ official }}。下载完成后可在顶部重启更新。</p>
          <div v-if="managerRelease?.notes" class="manager-notes">
            <h3>更新说明</h3><p data-testid="repository-app-notes" class="release-notes">{{ managerRelease.notes }}</p>
          </div>
          <p v-else class="muted">{{ loading ? '正在读取更新索引…' : managerRelease ? '暂无更新说明。' : '暂无远程版本信息。' }}</p>
          <button type="button" class="btn secondary download" data-testid="repository-download-manager"
            :disabled="!managerUpdate || downloading || !!downloadPath || loading || busy" @click="emit('download')">
            <LoaderCircle v-if="downloading" class="spin" :size="15"/><Download v-else :size="15"/>{{ downloading ? '正在下载' : '下载更新包' }}
          </button>
          <p v-if="downloadError" class="form-error" role="alert">{{ downloadError }}</p>
          <div v-if="downloadPath" class="download-result" role="status">
            <strong>更新包已保存</strong>
            <span data-testid="repository-download-path">{{ downloadPath }}</span>
          </div>
        </div>
      </section>
    </div>

    <section class="card index" aria-labelledby="repository-plugins-title">
      <header class="card-title"><span class="card-icon"><Package :size="18"/></span><h2 id="repository-plugins-title">插件索引</h2></header>
      <p class="trust-note">请仅添加信任的仓库。插件会在本机运行，更新前请核对发布仓库和版本。</p>
      <ul v-if="status?.warnings.length" class="warnings" role="status">
        <li v-for="(warning, index) in status.warnings" :key="index" data-testid="repository-warning">{{ warning }}</li>
      </ul>
      <ul v-if="status?.plugins.length" class="plugin-list">
        <li v-for="plugin in status.plugins" :key="plugin.id" class="plugin-row" data-testid="repository-plugin-row" :data-plugin-id="plugin.id">
          <div class="plugin-info">
            <h3>{{ plugin.name }} <small>{{ plugin.version }}</small></h3>
            <p class="muted">{{ plugin.repo }}</p>
            <details v-if="plugin.notes">
              <summary>更新说明</summary><p class="release-notes">{{ plugin.notes }}</p>
            </details>
          </div>
          <div class="plugin-actions">
            <span class="muted">{{ plugin.installedVersion ? `已安装 ${plugin.installedVersion}` : '未安装' }}</span>
            <button v-if="plugin.installedVersion && isNewer(plugin.version, plugin.installedVersion)" type="button"
              class="btn secondary" data-testid="repository-plugin-update" :disabled="busy || loading || updatingPlugin === plugin.id"
              @click="emit('update', plugin.id)">{{ updatingPlugin === plugin.id ? '正在更新' : '更新' }}</button>
          </div>
        </li>
      </ul>
      <p v-else class="muted no-plugins flex" role="status"><LoaderCircle v-if="loading" class="spin" :size="16"/>
        {{ loading ? '正在读取插件索引…' : '暂无远程插件。' }}</p>
    </section>

    <section class="card env-card" data-testid="env-report" aria-labelledby="repository-env-title">
      <header class="card-title">
        <span class="card-icon"><Cpu :size="18"/></span>
        <h2 id="repository-env-title">运行环境与共享依赖</h2>
        <button type="button" class="btn secondary push" data-testid="env-report-refresh" :disabled="envLoading" @click="loadEnvironment">
          <RefreshCw :class="{ spin: envLoading }" :size="14"/>{{ envLoading ? '正在检测' : '重新检测' }}
        </button>
      </header>
      <div class="env-body">
        <p v-if="envError" class="form-error" role="alert">{{ envError }}</p>
        <p v-else-if="envLoading && !envReport" class="muted" role="status">正在检测运行环境…</p>
        <template v-else-if="envReport">
          <div class="env-metrics">
            <div class="env-metric">
              <small>Windows 简中 OCR</small>
              <strong :class="envReport.windowsOcrZhHans ? 'env-ok' : 'env-warn'">{{ envReport.windowsOcrZhHans ? '可用' : '不可用' }}</strong>
            </div>
            <div class="env-metric">
              <small>WGC 图形捕获</small>
              <strong :class="envReport.wgcSupported ? 'env-ok' : 'env-warn'">{{ envReport.wgcSupported ? '支持' : '不支持' }}</strong>
            </div>
            <div class="env-metric">
              <small>当前进程权限</small>
              <strong>{{ envReport.elevated ? '管理员' : '标准用户' }}</strong>
            </div>
          </div>
          <div class="env-runtimes">
            <h3>已缓存共享运行库（{{ envReport.cachedRuntimes.length }}）</h3>
            <ul v-if="envReport.cachedRuntimes.length" class="runtime-list">
              <li v-for="rt in envReport.cachedRuntimes" :key="rt.id + ':' + rt.sha256" class="runtime-row">
                <div class="runtime-head">
                  <strong>{{ rt.id }}</strong>
                  <code class="runtime-sha">{{ rt.sha256.slice(0, 12) }}</code>
                  <span class="muted">{{ formatBytes(rt.sizeBytes) }}</span>
                </div>
                <small class="muted runtime-path">{{ rt.localPath }}</small>
              </li>
            </ul>
            <p v-else class="muted">暂无已缓存的共享运行库。</p>
          </div>
        </template>
      </div>
    </section>

    <section class="card dev-tools-card" aria-labelledby="repository-devtools-title">
      <header class="card-title"><span class="card-icon"><Wrench :size="18"/></span><h2 id="repository-devtools-title">开发者工具</h2></header>
      <div class="dev-tools-row">
        <div class="dev-tools-info">
          <h3>开发者调试工具</h3>
          <p class="muted">开启后在顶栏显示「调试工具」入口，用于窗口静默采样、坐标标注、模板裁剪与实时识别预览。</p>
        </div>
        <label class="dev-switch">
          <input type="checkbox" data-testid="dev-tools-toggle" :checked="Boolean(devToolsEnabled)" @change="onDevToolsChange">
          <span>{{ devToolsEnabled ? '已开启' : '已关闭' }}</span>
        </label>
      </div>
      <div class="dev-tools-row" style="margin-top: 12px; padding-top: 12px; border-top: 1px solid #ebedf7;">
        <div class="dev-tools-info">
          <h3>本地调试桥接（MCP / 热加载）</h3>
          <p class="muted">
            仅监听本机 <code>{{ debugBridge.url }}</code>，允许编辑器 MCP 实时抓帧、OCR、发按键、热加载本地 Lua 源码并拉取控制台日志，无需反复打包。
          </p>
          <p v-if="debugBridgeError" class="form-error">{{ debugBridgeError }}</p>
        </div>
        <label class="dev-switch">
          <input type="checkbox" data-testid="debug-bridge-toggle" :disabled="debugBridgeBusy" :checked="debugBridge.enabled" @change="onDebugBridgeToggle">
          <span>{{ debugBridge.running ? '运行中' : '已关闭' }}</span>
        </label>
      </div>
      <div class="dev-tools-row" style="margin-top: 12px; padding-top: 12px; border-top: 1px solid #ebedf7;">
        <div class="dev-tools-info">
          <h3>调试免领奖模式（0 消耗）</h3>
          <p class="muted">开启后刷取/培养任务打完战斗直接跳过领奖并退出，不消耗波片/体力，方便反复实机调试。</p>
        </div>
        <label class="dev-switch">
          <input type="checkbox" data-testid="debug-skip-claim-toggle" :disabled="debugBridgeBusy" :checked="debugBridge.skipClaimDebug" @change="onSkipClaimToggle">
          <span>{{ debugBridge.skipClaimDebug ? '已开启' : '已关闭' }}</span>
        </label>
      </div>
    </section>
  </section>
</template>

<style scoped>
.settings-grid { display: grid; grid-template-columns: minmax(0, 1.14fr) minmax(0, 1fr); gap: 14px; align-items: start; }
.card { min-width: 0; background: #fff; border: 1px solid var(--line); border-radius: 13px; box-shadow: var(--shadow); }
.card-title { display: flex; gap: 9px; align-items: center; padding: 13px 15px; border-bottom: 1px solid var(--line); }
.card-title h2 { font-size: 16px; }
.card-icon { display: grid; place-items: center; width: 32px; height: 32px; color: var(--accent); background: #eff1fd; border-radius: 8px; }
.config, .manager-update { padding: 13px 15px; }
fieldset { margin: 0; padding: 0; min-width: 0; border: 0; }
.field-label { display: block; margin-bottom: 6px; font-size: 13px; font-weight: 600; }
input, select { width: 100%; min-width: 0; height: 34px; padding-inline: 9px; border: 1px solid #dbe0ed; border-radius: 7px; background: #fff; }
label[for=repository-proxy] { margin-top: 13px; }
.form-actions { gap: 6px; }
input[readonly] { background: #f7f8fc; color: #4f5d76; }
input[aria-invalid=true] { border-color: #d75463; }
p { margin: 0; overflow-wrap: anywhere; }
.help, .form-error, .manager-update > .muted { margin-top: 6px; line-height: 1.5; }
.form-error { color: #a92e45; font-size: 12px; }
.source-heading, .form-footer { display: flex; align-items: center; justify-content: space-between; gap: 9px; margin-top: 14px; }
h3 { margin: 0; font-size: 13px; }
.source-list, .plugin-list { margin: 0; padding: 0; list-style: none; }
.source-list { display: grid; gap: 6px; margin-top: 6px; }
.source-row { display: grid; grid-template-columns: minmax(0, 1fr) 32px; gap: 7px; align-items: center; }
.official { color: var(--muted); font-size: 12px; text-align: center; }
.text-action { gap: 5px; min-height: 27px; color: var(--accent); font-size: 12px; }
.text-action:hover:not(:disabled) { text-decoration: underline; }
.remove:hover:not(:disabled) { color: #a92e45; background: #fff0f2; }
.versions { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); padding: 9px 10px; border: 1px solid #ebedf7; border-radius: 9px; background: #f8f9fe; }
.versions > div { display: grid; gap: 4px; min-width: 0; }
.versions > div + div { padding-left: 10px; border-left: 1px solid #e0e5f2; }
.versions strong { font-size: 17px; font-variant-numeric: tabular-nums; overflow-wrap: anywhere; }
.manager-notes { margin-top: 14px; }
.release-notes { margin-top: 4px; white-space: pre-wrap; font-size: 13px; line-height: 1.55; color: #4c5a77; user-select: text; }
.download { margin-top: 12px; }
.download-result { display: grid; gap: 4px; margin-top: 10px; padding: 8px 10px; border-radius: 7px; background: #eef8f3; color: #276146; font-size: 12px; }
.download-result span { overflow-wrap: anywhere; user-select: text; }
.index { margin-top: 14px; }
.trust-note { padding: 10px 15px; color: #4c5a77; font-size: 13px; }
.warnings { margin: 0 15px 9px; padding: 8px 12px 8px 27px; border-radius: 7px; background: #fff6eb; color: #89511c; font-size: 12px; line-height: 1.55; overflow-wrap: anywhere; }
.plugin-row { display: flex; align-items: flex-start; justify-content: space-between; gap: 10px; padding: 11px 15px; border-top: 1px solid var(--line); }
.plugin-info { min-width: 0; }
.plugin-info h3 { overflow-wrap: anywhere; }
.plugin-info h3 small { margin-left: 4px; font-weight: 500; }
.plugin-info > p { margin-top: 4px; user-select: text; }
.plugin-actions { display: flex; align-items: center; flex: none; min-height: 32px; gap: 8px; }
.plugin-actions .btn { height: 30px; }
details { margin-top: 5px; }
summary { cursor: pointer; color: var(--accent); font-size: 12px; }
.no-plugins { padding: 14px 15px; border-top: 1px solid var(--line); }
.dev-tools-card, .env-card { margin-top: 14px; }
.env-body { padding: 13px 15px; display: grid; gap: 12px; }
.env-metrics { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 10px; }
.env-metric { display: grid; gap: 4px; padding: 9px 11px; border: 1px solid #ebedf7; border-radius: 9px; background: #f8f9fe; }
.env-metric small { color: var(--muted); font-size: 12px; }
.env-metric strong { font-size: 14px; }
.env-ok { color: #128357; }
.env-warn { color: #9a5b13; }
.env-runtimes { display: grid; gap: 8px; }
.runtime-list { margin: 0; padding: 0; list-style: none; display: grid; gap: 6px; }
.runtime-row { display: grid; gap: 3px; padding: 8px 10px; border: 1px solid var(--line); border-radius: 8px; background: #fafbfe; }
.runtime-head { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; font-size: 13px; }
.runtime-sha { font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace; font-size: 11px; color: #4c5a77; background: #eef1f8; padding: 1px 6px; border-radius: 4px; }
.runtime-path { font-size: 11px; overflow-wrap: anywhere; user-select: text; }
.dev-tools-row { display: flex; align-items: center; justify-content: space-between; gap: 14px; padding: 13px 15px; }
.dev-tools-info { min-width: 0; }
.dev-tools-info p { margin-top: 4px; line-height: 1.5; }
.dev-switch { display: inline-flex; align-items: center; gap: 8px; flex: none; font-size: 13px; font-weight: 500; cursor: pointer; }
.dev-switch input[type='checkbox'] { width: 16px; height: 16px; margin: 0; padding: 0; accent-color: var(--accent); cursor: pointer; }
@media (max-width: 730px) {
  .settings-grid { grid-template-columns: minmax(0, 1fr); }
}
</style>
