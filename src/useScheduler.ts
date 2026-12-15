import { ref, shallowRef, onMounted, onUnmounted } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import type { Group, Snapshot } from './model'

export function useScheduler() {
  const data = shallowRef<Snapshot>({ groups: [], runs: [] })
  const busy = ref(false)
  const ready = ref(false)
  const error = ref('')
  const clockError = ref('')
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
    save: (group: Group) => change<Group>('save_group', { group }),
    remove: (id: string) => change('delete_group', { id }),
    run: (id: string) => change('run_group', { id }),
    cancel: (id: string) => change('cancel_run', { id }),
  }
}
