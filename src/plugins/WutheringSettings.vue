<script lang="ts">
import type { Plugin, Profile } from '../model'

type TaskRow = { id: string; taskId: string; params: Record<string, unknown> }

const maxTasks = 32
const minInterval = 300
const maxInterval = 3000
const maxScore = 999

function isTaskRow(value: unknown): value is TaskRow {
  if (!value || typeof value !== 'object') return false
  const { id, taskId, params } = value as Partial<TaskRow>
  return typeof id === 'string' && typeof taskId === 'string' &&
    Boolean(params && typeof params === 'object' && !Array.isArray(params))
}

function taskRows(value: unknown) {
  return Array.isArray(value) ? value.filter(isTaskRow) : []
}

function validNumber(value: unknown, min: number, max: number) {
  return typeof value === 'number' && Number.isInteger(value) && value >= min && value <= max
}

function validPath(value: unknown) {
  return typeof value === 'string' && new TextEncoder().encode(value).length <= 1024 && !/\p{Cc}/u.test(value)
}

function validParams({ taskId, params }: TaskRow) {
  switch (taskId) {
    case 'probe-window':
      return typeof params.requireDailyPage === 'boolean'
    case 'inspect-daily':
      return validNumber(params.sampleIntervalMs, minInterval, maxInterval) && validNumber(params.minimumScore, 0, maxScore)
    case 'review-rewards':
      return validNumber(params.sampleIntervalMs, minInterval, maxInterval) && typeof params.requireExplicitStatus === 'boolean'
    default:
      return false
  }
}

export function validWutheringConfig(config: Profile['config'], plugin: Plugin) {
  const rows = taskRows(config.tasks)
  return validPath(config.gamePath) && Array.isArray(config.tasks) && rows.length === config.tasks.length &&
    rows.length >= 1 && rows.length <= maxTasks && new Set(rows.map(row => row.id)).size === rows.length &&
    rows.every(row => row.id.trim() && plugin.tasks.some(task => task.id === row.taskId) && validParams(row))
}
</script>

<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import { ArrowDown, ArrowUp, Plus, Trash2 } from '@lucide/vue'

const props = defineProps<{ plugin: Plugin }>()
const config = defineModel<Profile['config']>('config', { required: true })
const rows = computed(() => taskRows(config.value.tasks))
const taskTypes = computed(() => new Map(props.plugin.tasks.map(task => [task.id, task])))
const typeToAdd = ref(props.plugin.tasks[0]?.id ?? '')
const selectedId = ref('')
const selected = computed(() => rows.value.find(row => row.id === selectedId.value) ?? rows.value[0])
const selectedType = computed(() => selected.value && taskTypes.value.get(selected.value.taskId))
const selectedIndex = computed(() => rows.value.findIndex(row => row.id === selected.value?.id))
const detectedPath = computed(() => typeof props.plugin.defaultConfig.gamePath === 'string' ? props.plugin.defaultConfig.gamePath : '')
const taskList = ref<HTMLOListElement>()

function setPath(gamePath: string) {
  config.value = { ...config.value, gamePath }
}

function updateRows(tasks: TaskRow[]) {
  config.value = { ...config.value, tasks }
}

async function addTask() {
  const task = taskTypes.value.get(typeToAdd.value)
  if (!task || rows.value.length >= maxTasks) return
  const id = Array.from(crypto.getRandomValues(new Uint32Array(3)), value => value.toString(16).padStart(8, '0')).join('')
  updateRows([...rows.value, { id, taskId: task.id, params: { ...task.defaults } }])
  selectedId.value = id
  await nextTick()
  if (taskList.value) taskList.value.scrollTop = taskList.value.scrollHeight
}

function removeTask(index: number) {
  if (rows.value.length <= 1) return
  const remaining = rows.value.filter((_, position) => position !== index)
  if (rows.value[index]?.id === selected.value?.id) {
    selectedId.value = remaining[Math.min(index, remaining.length - 1)].id
  }
  updateRows(remaining)
}

function moveTask(index: number, direction: -1 | 1) {
  const to = index + direction
  if (to < 0 || to >= rows.value.length) return
  const next = [...rows.value]
  const [row] = next.splice(index, 1)
  next.splice(to, 0, row)
  updateRows(next)
}

function setParam(key: string, event: Event) {
  const row = selected.value
  if (!row) return
  const input = event.target as HTMLInputElement
  const value = input.type === 'checkbox' ? input.checked : Number.isNaN(input.valueAsNumber) ? '' : input.valueAsNumber
  const updated = { ...row, params: { ...row.params, [key]: value } }
  updateRows(rows.value.map(entry => entry.id === row.id ? updated : entry))
}
</script>

<template>
  <div class="wuthering-settings">
    <section class="window-settings" aria-labelledby="wuthering-window-heading">
      <h3 id="wuthering-window-heading">游戏窗口</h3>
      <div class="path-line">
        <label class="control">鸣潮客户端路径
          <input type="text" data-testid="field-gamePath" :value="config.gamePath" :aria-invalid="!validPath(config.gamePath)"
            aria-describedby="wuthering-path-hint" spellcheck="false" placeholder="Wuthering Waves.exe 的完整路径"
            @input="setPath(($event.target as HTMLInputElement).value)">
        </label>
        <button v-if="detectedPath && detectedPath !== config.gamePath" class="btn outline reset-path" type="button"
          data-testid="field-use-detected-path" @click="setPath(detectedPath)">使用检测路径</button>
      </div>
      <small id="wuthering-path-hint" :class="{ failed: !validPath(config.gamePath) }">
        {{ !validPath(config.gamePath) ? '请填写有效的客户端路径。' : detectedPath ? '已检测到客户端，也可填写其他安装路径。' : '暂未检测到客户端。运行前请填好安装路径。' }}
      </small>
      <p class="window-hint">请使用简体中文、16:9 游戏窗口。切回其他应用后可以遮挡游戏，请勿最小化。结果不明确时停止检查。</p>
    </section>

    <section class="task-settings" aria-labelledby="wuthering-task-heading">
      <header class="flex task-heading">
        <div>
          <h3 id="wuthering-task-heading">执行顺序</h3>
          <small>按下列顺序执行。选择一行可编辑该项参数。</small>
        </div>
        <small>{{ rows.length }} / {{ maxTasks }} 项</small>
      </header>
      <ol ref="taskList" class="task-order" data-testid="task-order" aria-label="执行顺序">
        <li v-for="(row, index) in rows" :key="row.id" class="task-row" data-testid="task-row"
          :data-task-id="row.id" :data-task-type="row.taskId" :data-selected="selected?.id === row.id">
          <button class="task-select" type="button" data-testid="task-select" :aria-pressed="selected?.id === row.id"
            @click="selectedId = row.id">
            <span class="position">{{ index + 1 }}</span>
            <span>{{ taskTypes.get(row.taskId)?.name ?? row.taskId }}</span>
            <small v-if="!validParams(row)" class="failed">参数无效</small>
          </button>
          <div class="flex row-actions">
            <button class="icon-btn" type="button" data-testid="task-move-up" :disabled="index === 0"
              :aria-label="`上移第 ${index + 1} 项`" title="上移" @click="moveTask(index, -1)"><ArrowUp/></button>
            <button class="icon-btn" type="button" data-testid="task-move-down" :disabled="index === rows.length - 1"
              :aria-label="`下移第 ${index + 1} 项`" title="下移" @click="moveTask(index, 1)"><ArrowDown/></button>
            <button class="icon-btn remove-task" type="button" data-testid="task-remove" :disabled="rows.length === 1"
              :aria-label="`移除第 ${index + 1} 项`" :title="rows.length === 1 ? '至少保留一项任务' : '移除任务'"
              @click="removeTask(index)"><Trash2/></button>
          </div>
        </li>
      </ol>
      <div class="task-add">
        <select v-model="typeToAdd" data-testid="task-type-to-add" aria-label="选择要添加的任务"
          :disabled="rows.length >= maxTasks">
          <option v-for="task in plugin.tasks" :key="task.id" :value="task.id">{{ task.name }}</option>
        </select>
        <button class="btn outline" type="button" data-testid="task-add" :disabled="!typeToAdd || rows.length >= maxTasks"
          @click="addTask"><Plus/>添加任务</button>
      </div>

      <section v-if="selected && selectedType" :key="selected.id" class="task-details" aria-labelledby="wuthering-parameters-heading">
        <h4 id="wuthering-parameters-heading">{{ selectedIndex + 1 }}. {{ selectedType.name }}</h4>
        <p>{{ selectedType.description }}</p>
        <template v-if="selected.taskId === 'probe-window'">
          <label class="check-control">
            <input type="checkbox" data-testid="field-requireDailyPage" :checked="selected.params.requireDailyPage === true"
              @change="setParam('requireDailyPage', $event)">
            要求当前显示活跃度页
          </label>
          <small>开启后，请先打开索拉指南的活跃度页。</small>
        </template>
        <div v-else class="task-parameters">
          <label class="control">两次识别间隔（毫秒）
            <input type="number" :min="minInterval" :max="maxInterval" step="1" required
              data-testid="field-sampleIntervalMs" :value="selected.params.sampleIntervalMs"
              :aria-invalid="!validNumber(selected.params.sampleIntervalMs, minInterval, maxInterval)"
              @input="setParam('sampleIntervalMs', $event)">
            <small>300–3000 毫秒</small>
          </label>
          <label v-if="selected.taskId === 'inspect-daily'" class="control">最低活跃度
            <input type="number" min="0" :max="maxScore" step="1" required
              data-testid="field-minimumScore" :value="selected.params.minimumScore"
              :aria-invalid="!validNumber(selected.params.minimumScore, 0, maxScore)"
              @input="setParam('minimumScore', $event)">
            <small>0–999，填 0 时只读取数值</small>
          </label>
          <div v-else class="review-option">
            <label class="check-control">
              <input type="checkbox" data-testid="field-requireExplicitStatus" :checked="selected.params.requireExplicitStatus === true"
                @change="setParam('requireExplicitStatus', $event)">
              仅接受明确的领取状态
            </label>
            <small>开启后，只有明确识别出已领取或可领取才确认结果。画面全部为「前往」时无法确认。</small>
          </div>
        </div>
      </section>
    </section>
  </div>
</template>

<style scoped>
.wuthering-settings { margin-top: 18px; }
.window-settings, .task-settings { border-top: 1px solid var(--line); padding-top: 15px; }
.task-settings { margin-top: 16px; }
h3, h4 { margin: 0; font-size: 14px; font-weight: 600; }
.path-line { display: flex; flex-wrap: wrap; align-items: end; gap: 7px; margin: 9px 0 4px; }
.path-line .control { flex: 1 1 245px; }
.control { display: grid; gap: 5px; min-width: 0; font-size: 13px; font-weight: 500; }
.control small { font-weight: 400; }
.control input, select {
  height: 35px; min-width: 0; padding: 0 9px; border: 1px solid var(--line); border-radius: 7px;
  background: var(--surface); font-weight: 400;
}
.control input { width: 100%; }
.control input[aria-invalid=true] { border-color: #d45c63; }
.reset-path { font-size: 12px; padding-inline: 9px; }
.window-hint {
  border-radius: 7px; background: #eef5ff; color: #2d527c; margin: 12px 0 0;
  padding: 9px 11px; line-height: 1.65; font-size: 12px;
}
.task-heading { justify-content: space-between; gap: 12px; margin-bottom: 8px; }
.task-heading h3 { margin-bottom: 3px; }
.task-heading > small { white-space: nowrap; }
.task-order { list-style: none; max-height: 205px; overflow-y: auto; margin: 0 -3px; padding: 3px; }
.task-row {
  display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: center; gap: 5px;
  margin-bottom: 5px; border: 1px solid var(--line); border-radius: 8px; padding-right: 5px;
}
.task-row:last-child { margin-bottom: 0; }
.task-row[data-selected=true] { color: #145cc3; background: #eaf3ff; border-color: #a7ccff; }
.task-select { gap: 8px; min-width: 0; min-height: 40px; padding: 5px 8px; text-align: left; line-height: 1.35; }
.task-select small { flex-shrink: 0; }
.position {
  display: grid; place-items: center; min-width: 23px; min-height: 23px; flex-shrink: 0;
  background: #f0f3f8; color: var(--muted); border-radius: 5px; font-size: 12px; font-variant-numeric: tabular-nums;
}
.task-row[data-selected=true] .position { color: #145cc3; background: #dbeaff; }
.row-actions .icon-btn { width: 29px; height: 29px; }
.row-actions .icon-btn:not(:disabled):hover { color: #145cc3; background: #dbeaff; }
.row-actions .remove-task:not(:disabled):hover { color: #ad2434; background: #fce9ed; }
.task-add { display: flex; flex-wrap: wrap; gap: 7px; margin-top: 8px; }
.task-add select { flex: 1 1 135px; font-size: 13px; }
.task-add .btn { padding-inline: 10px; }
.task-details { margin-top: 12px; padding: 12px; border: 1px solid var(--line); border-radius: 8px; background: #f8fafc; }
.task-details h4 { color: #145cc3; }
.task-details p { margin: 5px 0 11px; color: var(--muted); font-size: 12px; line-height: 1.55; }
.task-parameters { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(150px, 100%), 1fr)); gap: 9px 12px; }
.check-control { display: flex; align-items: center; gap: 6px; font-size: 13px; }
.check-control input { margin: 0; accent-color: var(--accent); }
.check-control + small { display: block; margin-top: 5px; line-height: 1.55; }
</style>
