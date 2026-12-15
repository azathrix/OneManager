import * as Vue from 'vue'
import { invoke } from '@tauri-apps/api/core'
import type { Plugin } from './model'
import type { PluginUI } from './game-plugins/sdk/types'

interface Loaded { digest: string; version: string; ui: PluginUI; style: HTMLStyleElement }
const modules = Vue.shallowReactive(new Map<string, Loaded>())
const failures = Vue.shallowReactive(new Map<string, string>())

export function installedUI(plugin: Plugin) {
  const entry = modules.get(plugin.gameId)
  if (entry?.digest === plugin.uiSha256 && entry?.version === plugin.version) return entry?.ui
}
export function uiError(gameId: string) {
  return failures.get(gameId)
}

// As with native plugins, only install code from trusted repositories. No URL
// or script from a catalog entry is evaluated. Rust checks the local receipt.
async function load(plugin: Plugin, digest: string): Promise<Loaded> {
  const source = await invoke<string>('plugin_ui', {gameId: plugin.gameId, digest})
  const url = URL.createObjectURL(new Blob([source], {type:'text/javascript'}))
  try {
    const factory = await import(/* @vite-ignore */ url)
    const {ui, css}: {ui: PluginUI; css: string} = factory.default(Vue)
    if (ui.api !== 1 || ui.gameId !== plugin.gameId ||
        (ui.version !== plugin.version && !ui.compatibleVersions?.includes(plugin.version)) ||
        !ui.detail || typeof css !== 'string') throw Error('插件界面与已安装版本不匹配。')
    const style = document.createElement('style')
    style.textContent = css
    style.dataset.pluginUi = plugin.gameId
    return { digest, version: plugin.version, ui, style }
  } finally { URL.revokeObjectURL(url) }
}

export async function syncInterfaces(plugins: Plugin[]) {
  failures.clear()
  for (const [id, entry] of modules) {
    if (plugins.some(p => p.gameId === id && p.tasks.length && installedUI(p))) continue
    entry.style.remove()
    modules.delete(id)
  }
  await Promise.all(plugins.map(async plugin => {
    if (!plugin.uiSha256 || !plugin.tasks.length || installedUI(plugin)) return
    try {
      const entry = await load(plugin, plugin.uiSha256)
      document.head.append(entry.style)
      modules.set(plugin.gameId, entry)
    } catch (error) {
      failures.set(plugin.gameId, '无法加载插件界面。' + String(error))
    }
  }))
}
