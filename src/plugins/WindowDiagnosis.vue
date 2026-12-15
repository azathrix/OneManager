<script setup lang="ts">
import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { ScanLine, LoaderCircle, CircleCheck, CircleAlert } from '@lucide/vue'

const props = defineProps<{ gameId:string; disabled:boolean; blocked:string }>()
type Check = { Ok:string } | { Err:string }
const report = ref<{capture:Check; inputAccess:Check}>()
const error = ref('')
const running = ref(false)
const labels = { capture:'后台画面', inputAccess:'操作权限' }
async function diagnose() {
  if (running.value || props.disabled || props.blocked) return
  error.value = ''
  report.value = undefined
  running.value = true
  try {
    report.value = await invoke('diagnose_game', { gameId:props.gameId })
  } catch (e) { error.value = String(e) }
  finally { running.value = false }
}
</script>

<template>
  <section aria-label="后台诊断">
    <div class="flex">
      <div><h2>后台诊断</h2>
        <p class="muted">{{ blocked || '只读取游戏窗口画面和进程权限，不发送按键或点击。' }}</p>
      </div>
      <button type="button" class="btn outline push" data-testid="diagnose-game"
        :disabled="disabled || !!blocked || running" @click="diagnose">
        <LoaderCircle v-if="running" class="spin"/><ScanLine v-else/>{{ running ? '检查中' : '检查后台' }}
      </button>
    </div>
    <div aria-live="polite" data-testid="diagnostic-result">
      <p v-if="error" class="failed">{{ error }}</p>
      <template v-if="report">
        <div class="row" v-for="(label,key) in labels" :key="key">
          <b>{{ label }}</b>
          <span v-if="'Ok' in report[key]" class="success"><CircleCheck/>{{ report[key].Ok }}</span>
          <span v-else class="failed"><CircleAlert/>{{ report[key].Err }}</span>
        </div>
      </template>
    </div>
  </section>
</template>

<style scoped>
p { margin: 6px 0 0; }
.btn { flex-shrink: 0; }
.row { display: grid; grid-template-columns: 72px 1fr; gap: 12px; margin-top: 14px; line-height: 1.65; font-size: 13px; }
.row span { display: flex; align-items: flex-start; gap: 7px; user-select: text; }
.row svg { margin-top: 3px; }
</style>
