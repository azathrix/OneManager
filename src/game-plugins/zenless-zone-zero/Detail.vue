<script setup lang="ts">
import { computed, ref, shallowRef, useId, watch } from 'vue'
import type { PluginTask } from '../../model'
import StandardDetail from '../sdk/StandardDetail.vue'
import type { DetailProps } from '../sdk/types'
import { isRecord, maxInterval, minInterval, readDefaults, validInterval } from './defaults'
import { parameters } from './parameters'
import ZenlessSettings, { validZenlessConfig } from './ZenlessSettings.vue'
import { zenlessPresets } from './zenlessPresets'

const props = defineProps<DetailProps>()
const detail = ref<InstanceType<typeof StandardDetail>>()
const uid = useId()
const workspace = computed(() => props.settings.workspace ?? null)
const saved = computed(() => readDefaults(workspace.value))
const expected = shallowRef(workspace.value)
const original = computed(() => readDefaults(expected.value))
const sampleIntervalMs = ref<number | ''>(original.value.sampleIntervalMs)
const requireHandbook = ref(original.value.requireHandbook)
const dirty = computed(() => sampleIntervalMs.value !== original.value.sampleIntervalMs ||
  requireHandbook.value !== original.value.requireHandbook)
const saving = ref(false)
const saveError = ref('')
const status = ref('')

function readSavedSettings() {
  expected.value = workspace.value
  sampleIntervalMs.value = saved.value.sampleIntervalMs
  requireHandbook.value = saved.value.requireHandbook
}

watch(workspace, () => {
  if (!dirty.value) readSavedSettings()
})

function clearFeedback() {
  saveError.value = ''
  status.value = ''
}

function resetSettings() {
  readSavedSettings()
  clearFeedback()
}

function defaults(task: PluginTask) {
  return {
    ...task.defaults,
    sampleIntervalMs: saved.value.sampleIntervalMs,
    ...(task.id === 'check-window' ? { requireHandbook: saved.value.requireHandbook } : {}),
  }
}

async function saveSettings() {
  const interval = sampleIntervalMs.value
  if (props.disabled || saving.value || !dirty.value || !validInterval(interval)) return

  const current = expected.value
  const next = { ...(isRecord(current) ? current : {}), sampleIntervalMs: interval, requireHandbook: requireHandbook.value }
  clearFeedback()
  saving.value = true
  try {
    if (await props.api.saveWorkspace({ expected: current, workspace: next, changes: [], confirmedGroups: [] })) {
      expected.value = next
      status.value = '快捷手册设置已保存'
    } else {
      saveError.value = props.error || '保存快捷手册设置失败。'
    }
  } catch (error) {
    saveError.value = String(error)
  } finally {
    saving.value = false
  }
}

defineExpose({
  locate: (id?: string) => detail.value?.locate(id),
  createTable: () => detail.value?.createTable(resetSettings),
  leave: (action: () => void) => detail.value?.leave(() => {
    resetSettings()
    action()
  }),
})
</script>

<template>
  <StandardDetail class="zenless-detail" ref="detail" v-bind="$props" :editor="ZenlessSettings" :validate="validZenlessConfig"
    :presets="zenlessPresets" :defaults="defaults" :extra-dirty="dirty" :ui="{ parameters }"
    settings-hint="绝区零支持国服简体中文客户端。请使用 16:9 窗口，可被其他应用遮挡，需保持窗口未最小化。">
    <template #game-settings>
      <form class="handbook-settings" :aria-labelledby="uid + '-heading'" @submit.prevent="saveSettings" @input="clearFeedback">
        <h2 :id="uid + '-heading'">快捷手册</h2>
        <p class="muted">默认值用于此后添加的任务。每项任务仍可单独调整。</p>
        <fieldset :disabled="disabled || saving">
          <label class="interval-control">
            <span>两次识别的默认间隔（毫秒）</span>
            <input v-model.number="sampleIntervalMs" type="number" :min="minInterval" :max="maxInterval" step="1" required
              :aria-invalid="!validInterval(sampleIntervalMs)" :aria-describedby="uid + '-interval-hint'"
              data-testid="zenless-default-interval">
            <small :id="uid + '-interval-hint'" :class="{ failed: !validInterval(sampleIntervalMs) }">300–3000 毫秒</small>
          </label>
          <label class="handbook-control">
            <input v-model="requireHandbook" type="checkbox" role="switch" data-testid="zenless-default-handbook">
            <span>窗口检查默认要求识别快捷手册</span>
          </label>
          <footer>
            <span class="feedback" :class="{ failed: saveError, success: status }" role="status">
              {{ saveError || status || (dirty ? '有未保存的更改' : '') }}
            </span>
            <button v-if="dirty" class="btn outline" type="button" @click="resetSettings">取消</button>
            <button class="btn primary" type="submit" data-testid="zenless-settings-save"
              :disabled="!dirty || !validInterval(sampleIntervalMs)">保存快捷手册设置</button>
          </footer>
        </fieldset>
      </form>
    </template>
  </StandardDetail>
</template>

<style scoped>
@container (min-width: 960px) {
  .zenless-detail :deep(.game-settings) {
    width: 100%;
    grid-template-columns: minmax(565px, 1.65fr) minmax(350px, 1fr);
    align-items: start;
  }
  .zenless-detail :deep(form.settings-card) { grid-row: span 3; }
  .zenless-detail .handbook-settings { background: linear-gradient(120deg, #f3f6ff, #fff); }
  .interval-control span { flex-basis: 100%; }
}
.handbook-settings { padding: 17px 18px; border: 1px solid var(--line); border-radius: 12px; background: var(--surface); }
h2 { margin: 0; font-size: 15px; }
p { margin: 6px 0 14px; line-height: 1.6; }
fieldset { display: grid; gap: 12px; min-width: 0; margin: 0; padding: 0; border: 0; }
.interval-control { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 12px; font-size: 13px; }
.interval-control input {
  width: 86px; height: 35px; padding: 0 9px; border: 1px solid var(--line); border-radius: 7px; background: var(--surface);
}
.interval-control input[aria-invalid=true] { border-color: #d45c63; }
.handbook-control { display: flex; align-items: center; gap: 9px; font-size: 13px; }
.handbook-control input { margin: 0; accent-color: var(--plugin-accent, var(--accent)); }
footer { display: flex; align-items: center; flex-wrap: wrap; justify-content: flex-end; gap: 8px; border-top: 1px solid var(--line); padding-top: 12px; }
.feedback { margin-right: auto; font-size: 12px; overflow-wrap: anywhere; }
.feedback:not(.success, .failed) { color: var(--muted); }
.feedback:empty { display: none; }
</style>
