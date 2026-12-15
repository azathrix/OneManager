import { ref, shallowRef, onMounted, onUnmounted } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import type { Group, Plugin, Profile, Snapshot } from './model'

export function useScheduler() {
  const data = shallowRef<Snapshot>({ groups: [], runs: [], profiles: [] })
  const busy = ref(false)
  const ready = ref(false)
  const error = ref('')
  const clockError = ref('')
  const plugins = shallowRef<Plugin[]>([])
  const pluginsLoading = ref(false)
  const pluginsError = ref('')
  let revision = 0
  async function refresh() {
    const request = ++revision
    try {
      const snapshot = await invoke<Snapshot>('snapshot')
      if (request === revision) {
        data.value = snapshot
        ready.value = true
      }
    } catch (e) { error.value = String(e) }
  }

  async function refreshPlugins() {
    if (pluginsLoading.value) return
    pluginsLoading.value = true
    pluginsError.value = ''
    try { plugins.value = await invoke<Plugin[]>('plugin_catalog') }
    catch (e) { pluginsError.value = String(e) }
    finally { pluginsLoading.value = false }
  }

  async function change<T>(command: string, payload: Record<string, unknown>) {
    if (busy.value) return
    busy.value = true
    error.value = ''
    try {
      const result = await invoke<T>(command, payload)
      await refresh()
      return { result }
    } catch (e) { error.value = String(e) }
    finally { busy.value = false }
  }

  const handlers: UnlistenFn[] = []
  onMounted(async () => {
    void refreshPlugins()
    try {
      handlers.push(await listen('scheduler-changed', () => {
        clockError.value = ''
        void refresh()
      }))
      handlers.push(await listen<string>('scheduler-error', e => { clockError.value = e.payload }))
      await refresh()
    } catch (e) { error.value = String(e) }
  })
  onUnmounted(() => handlers.forEach(fn => fn()))
  return {
    data, ready, busy, error, clockError,
    plugins, pluginsLoading, pluginsError, refreshPlugins,
    save: (group: Group, confirmedWeek?: Group[]) => change<Group>('save_group', { group, confirmedWeek }),
    remove: (id: string) => change('delete_group', { id }),
    saveProfile: async (profile: Profile, confirmedGroups: string[]) =>
      (await change<Profile>('save_profile', { profile, confirmedGroups }))?.result,
    deleteProfile: async (id: string) => Boolean(await change('delete_profile', { id })),
    run: (id: string, confirmedGroup?: Group, confirmedSelection?: Group) =>
      change('run_group', { id, confirmedGroup, confirmedSelection }),
    cancel: (id: string) => change('cancel_run', { id }),
  }
}
