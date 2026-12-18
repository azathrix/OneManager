<script lang="ts">
import type { SchemaField as Field } from '../model'

type Values = Record<string, unknown>

export function isRecord(value: unknown): value is Values {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
}

function same(a: unknown, b: unknown) {
  return a === b || JSON.stringify(a) === JSON.stringify(b)
}

function clone<T>(value: T): T {
  return value === undefined ? value : JSON.parse(JSON.stringify(value))
}

// 与 manifest 约定一致：条件只看同一层级的字段。
export function fieldVisible(field: Field, values: Values) {
  const condition = field.visibleWhen
  if (!condition) return true
  const value = values[condition.field]
  if ('eq' in condition && !same(value, condition.eq)) return false
  if ('ne' in condition && same(value, condition.ne)) return false
  if (Array.isArray(condition.in) && !condition.in.some(entry => same(value, entry))) return false
  return true
}

export function fieldDefault(field: Field): unknown {
  if (field.type === 'object') {
    const base = schemaDefaults(field.fields)
    return isRecord(field.default) ? { ...base, ...clone(field.default) } : base
  }
  if (field.default !== undefined) return clone(field.default)
  switch (field.type) {
    case 'boolean': return false
    case 'integer': case 'number': return field.min ?? 0
    case 'select': return field.options[0]?.value ?? ''
    case 'multiselect': case 'stringList': case 'array': return []
    default: return ''
  }
}

export function schemaDefaults(fields: Field[] = []): Values {
  return Object.fromEntries(fields.map(field => [field.key, fieldDefault(field)]))
}

// 单个按键名，与 om-engine KeyMap 的命名一致。
export const keyNames = new Set([
  ...'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789',
  ...Array.from({ length: 12 }, (_, i) => 'F' + (i + 1)),
  'SPACE', 'SHIFT', 'CTRL', 'ALT', 'ESC', 'ENTER', 'TAB',
])

function testPattern(pattern: string | undefined, value: string) {
  if (!pattern) return true
  try { return new RegExp(pattern, 'u').test(value) } catch { return true }
}

function range(min?: number, max?: number) {
  if (min !== undefined && max !== undefined) return `请输入 ${min}～${max} 之间的值。`
  return min !== undefined ? `不能小于 ${min}。` : `不能大于 ${max}。`
}

// 返回中文错误；空字符串表示有效。context 为同层字段，用于按键冲突检查。
export function fieldError(field: Field, value: unknown, context: Field[] = [], values: Values = {}): string {
  switch (field.type) {
    case 'boolean':
      return typeof value === 'boolean' ? '' : '请选择是或否。'
    case 'integer': case 'number': {
      if (typeof value !== 'number' || !Number.isFinite(value)) return '请输入数字。'
      if (field.type === 'integer' && !Number.isInteger(value)) return '请输入整数。'
      if ((field.min !== undefined && value < field.min) || (field.max !== undefined && value > field.max)) return range(field.min, field.max)
      return ''
    }
    case 'string': {
      if (typeof value !== 'string') return '请输入文本。'
      const length = Array.from(value).length
      if (field.minLength !== undefined && length < field.minLength) return field.minLength === 1 ? '请填写此项。' : `至少 ${field.minLength} 个字符。`
      if (field.maxLength !== undefined && length > field.maxLength) return `最多 ${field.maxLength} 个字符。`
      if (value && !testPattern(field.pattern, value)) return '格式不正确。'
      return ''
    }
    case 'select':
      return field.options.some(option => same(option.value, value)) ? '' : '请选择有效的选项。'
    case 'multiselect':
      if (!Array.isArray(value)) return '请选择选项。'
      return value.every(entry => field.options.some(option => same(option.value, entry))) ? '' : '包含无效的选项。'
    case 'stringList': {
      if (!Array.isArray(value) || value.some(entry => typeof entry !== 'string')) return '请输入文本列表。'
      if (field.maxItems !== undefined && value.length > field.maxItems) return `最多 ${field.maxItems} 项。`
      if (value.some(entry => !entry.trim())) return '请删除空白项。'
      if (value.some(entry => !testPattern(field.itemPattern, entry))) return '有项目格式不正确。'
      return ''
    }
    case 'hotkey': {
      if (typeof value !== 'string') return '请设置按键。'
      if (!value) return ''
      if (!keyNames.has(value)) return '不支持此按键。'
      if (field.forbidden?.includes(value)) return '此按键不可使用。'
      if (field.conflictGroup) {
        const other = context.find(entry => entry !== field && entry.type === 'hotkey' &&
          entry.conflictGroup === field.conflictGroup && fieldVisible(entry, values) && values[entry.key] === value)
        if (other) return `与「${other.label}」的按键冲突。`
      }
      return ''
    }
    case 'object':
      if (!isRecord(value)) return '格式无效，请恢复默认值。'
      return schemaValid(field.fields, value) ? '' : '请修正其中标记的项目。'
    case 'array': {
      if (!Array.isArray(value)) return '格式无效，请恢复默认值。'
      if (field.minItems !== undefined && value.length < field.minItems) return `至少 ${field.minItems} 项。`
      if (field.maxItems !== undefined && value.length > field.maxItems) return `最多 ${field.maxItems} 项。`
      return value.every(item => !fieldError(field.itemSchema, item)) ? '' : '请修正其中标记的项目。'
    }
  }
  return ''
}

export function schemaValid(fields: Field[] = [], values: unknown): boolean {
  if (!isRecord(values)) return false
  return fields.every(field => !fieldVisible(field, values) || !fieldError(field, values[field.key], fields, values))
}

// 计划与确认单中显示的值。
export function fieldText(field: Field, value: unknown): string {
  if (field.sensitive) return value ? '已设置' : '未设置'
  if (typeof value === 'boolean') return value ? '是' : '否'
  if (field.type === 'select') return field.options.find(option => same(option.value, value))?.label ?? String(value ?? '未设置')
  if (field.type === 'multiselect' && Array.isArray(value)) {
    return value.map(entry => field.options.find(option => same(option.value, entry))?.label ?? String(entry)).join('、') || '无'
  }
  if (field.type === 'stringList' && Array.isArray(value)) return value.join('、') || '无'
  if ((field.type === 'integer' || field.type === 'number') && typeof value === 'number') return value + (field.unit ? ' ' + field.unit : '')
  if (typeof value === 'string') return value || '未设置'
  return JSON.stringify(value) ?? '未设置'
}

function keyName(event: KeyboardEvent) {
  const code = event.code
  if (/^Key[A-Z]$/.test(code)) return code.slice(3)
  if (/^Digit\d$/.test(code)) return code.slice(5)
  if (/^Numpad\d$/.test(code)) return code.slice(6)
  if (/^F([1-9]|1[0-2])$/.test(code)) return code
  return ({
    Space: 'SPACE', Escape: 'ESC', Enter: 'ENTER', NumpadEnter: 'ENTER',
    ShiftLeft: 'SHIFT', ShiftRight: 'SHIFT', ControlLeft: 'CTRL', ControlRight: 'CTRL', AltLeft: 'ALT', AltRight: 'ALT',
  } as Record<string, string>)[code]
}
</script>

<script setup lang="ts">
import { computed, useId } from 'vue'
import { Plus, Trash2, X } from '@lucide/vue'

const props = defineProps<{
  fields: Field[]
  modelValue: Values
  prefix?: string
  // 高级区复用本组件时传入完整同层字段，用于冲突检查；flat 时不再折叠。
  context?: Field[]
  flat?: boolean
}>()
const emit = defineEmits<{ 'update:modelValue': [value: Values] }>()
const uid = useId()

const siblings = computed(() => props.context ?? props.fields)
const visible = computed(() => props.fields.filter(field => fieldVisible(field, props.modelValue)))
const basic = computed(() => {
  const rows = props.flat ? visible.value : visible.value.filter(field => !field.advanced)
  return rows.map((field, index) => ({ field, heading: field.group && field.group !== rows[index - 1]?.group ? field.group : '' }))
})
const advanced = computed(() => props.flat ? [] : props.fields.filter(field => field.advanced))
const advancedVisible = computed(() => visible.value.some(field => field.advanced))
const advancedInvalid = computed(() => visible.value.some(field => field.advanced && error(field)))

function path(key: string | number) {
  return props.prefix ? props.prefix + '.' + key : String(key)
}
function error(field: Field) {
  return fieldError(field, props.modelValue[field.key], siblings.value, props.modelValue)
}
// 嵌套字段自行显示错误，容器只显示自身层级的问题（项数等）。
function ownError(field: Field) {
  const message = error(field)
  return message === '请修正其中标记的项目。' ? '' : message
}
function set(key: string, value: unknown) {
  emit('update:modelValue', { ...props.modelValue, [key]: value })
}
function list(field: Field): unknown[] {
  const value = props.modelValue[field.key]
  return Array.isArray(value) ? value : []
}
function text(value: unknown) {
  return typeof value === 'string' || typeof value === 'number' ? value : ''
}

function setNumber(field: Field, event: Event) {
  const number = (event.target as HTMLInputElement).valueAsNumber
  set(field.key, Number.isNaN(number) ? null : number)
}
function setText(field: Field, event: Event) {
  set(field.key, (event.target as HTMLInputElement | HTMLTextAreaElement).value)
}
function optionIndex(field: Field) {
  if (field.type !== 'select') return -1
  return field.options.findIndex(option => same(option.value, props.modelValue[field.key]))
}
function setOption(field: Field, event: Event) {
  if (field.type !== 'select') return
  const option = field.options[Number((event.target as HTMLSelectElement).value)]
  if (option) set(field.key, option.value)
}
function toggleOption(field: Field, value: unknown, checked: boolean) {
  if (field.type !== 'multiselect') return
  const current = list(field)
  set(field.key, field.options.map(option => option.value)
    .filter(entry => same(entry, value) ? checked : current.some(item => same(item, entry))))
}
function setItem(field: Field, index: number, value: unknown) {
  set(field.key, list(field).map((item, position) => position === index ? value : item))
}
function removeItem(field: Field, index: number) {
  set(field.key, list(field).filter((_, position) => position !== index))
}
function addItem(field: Field) {
  const item = field.type === 'array' ? fieldDefault(field.itemSchema) : ''
  set(field.key, [...list(field), item])
}
function canAdd(field: Field) {
  const max = field.type === 'array' || field.type === 'stringList' ? field.maxItems : undefined
  return max === undefined || list(field).length < max
}
function canRemove(field: Field) {
  return field.type !== 'array' || field.minItems === undefined || list(field).length > field.minItems
}
function captureKey(field: Field, event: KeyboardEvent) {
  // Tab 保留给焦点切换。
  if (event.key === 'Tab' && !event.shiftKey && !event.ctrlKey && !event.altKey) return
  const name = keyName(event)
  event.preventDefault()
  event.stopPropagation()
  if (name) set(field.key, name)
}
function itemField(field: Field, index: number): Field[] {
  if (field.type !== 'array') return []
  return [{ ...field.itemSchema, key: 'value', label: field.itemSchema.label || `第 ${index + 1} 项` }]
}
</script>

<template>
  <div class="schema-fields">
    <template v-for="({ field, heading }, index) in basic" :key="field.key">
      <h4 v-if="heading" class="schema-group">{{ heading }}</h4>
      <div class="schema-field" :class="'type-' + field.type" :data-invalid="!!error(field)">
        <label v-if="field.type === 'boolean'" class="boolean-field">
          <input type="checkbox" :checked="modelValue[field.key] === true" :data-testid="'field-' + path(field.key)"
            :aria-invalid="!!error(field)" :aria-describedby="uid + '-' + index + '-note'"
            @change="set(field.key, ($event.target as HTMLInputElement).checked)">
          {{ field.label }}
        </label>

        <template v-else-if="field.type === 'object' || field.type === 'array' || field.type === 'multiselect' || field.type === 'stringList'">
          <fieldset class="schema-set" :data-testid="'field-' + path(field.key)" :aria-invalid="!!ownError(field)"
            :aria-describedby="uid + '-' + index + '-note'">
            <legend>{{ field.label }}</legend>
            <SchemaField v-if="field.type === 'object'" :fields="field.fields" :prefix="path(field.key)"
              :model-value="isRecord(modelValue[field.key]) ? modelValue[field.key] as Values : {}"
              @update:model-value="set(field.key, $event)"/>
            <template v-else-if="field.type === 'multiselect'">
              <label v-for="option in field.options" :key="String(option.value)" class="boolean-field" :title="option.description">
                <input type="checkbox" :checked="list(field).some(item => item === option.value)"
                  :data-testid="'field-' + path(field.key) + '-' + option.value"
                  @change="toggleOption(field, option.value, ($event.target as HTMLInputElement).checked)">
                {{ option.label }}
              </label>
            </template>
            <template v-else-if="field.type === 'stringList'">
              <div v-for="(item, position) in list(field)" :key="position" class="list-item">
                <input type="text" spellcheck="false" :value="text(item)" :aria-label="`${field.label}第 ${position + 1} 项`"
                  :data-testid="'field-' + path(field.key) + '-' + position" :aria-invalid="typeof item !== 'string' || !item.trim()"
                  @input="setItem(field, position, ($event.target as HTMLInputElement).value)">
                <button type="button" class="icon-btn" :aria-label="`移除第 ${position + 1} 项`" @click="removeItem(field, position)">
                  <Trash2 :size="15"/>
                </button>
              </div>
              <button type="button" class="btn outline add-item" :disabled="!canAdd(field)" @click="addItem(field)">
                <Plus :size="15"/>添加
              </button>
            </template>
            <template v-else-if="field.type === 'array'">
              <div v-for="(item, position) in list(field)" :key="position" class="array-item">
                <SchemaField v-if="field.itemSchema.type === 'object'" :fields="field.itemSchema.fields" :prefix="path(field.key) + '.' + position"
                  :model-value="isRecord(item) ? item : {}" @update:model-value="setItem(field, position, $event)"/>
                <SchemaField v-else :fields="itemField(field, position)" :prefix="path(field.key) + '.' + position"
                  :model-value="{ value: item }" @update:model-value="setItem(field, position, $event.value)"/>
                <button type="button" class="icon-btn" :disabled="!canRemove(field)" :aria-label="`移除第 ${position + 1} 项`"
                  @click="removeItem(field, position)"><Trash2 :size="15"/></button>
              </div>
              <button type="button" class="btn outline add-item" :disabled="!canAdd(field)" @click="addItem(field)">
                <Plus :size="15"/>添加
              </button>
            </template>
          </fieldset>
        </template>

        <label v-else class="value-field">
          <span>{{ field.label }}</span>
          <span class="control">
            <input v-if="field.type === 'integer' || field.type === 'number'" type="number"
              :min="field.min" :max="field.max" :step="field.step ?? (field.type === 'integer' ? 1 : 'any')"
              :value="text(modelValue[field.key])" :data-testid="'field-' + path(field.key)" :aria-invalid="!!error(field)"
              :aria-describedby="uid + '-' + index + '-note'" @input="setNumber(field, $event)">
            <select v-else-if="field.type === 'select'" :value="String(optionIndex(field))" :data-testid="'field-' + path(field.key)"
              :aria-invalid="!!error(field)" :aria-describedby="uid + '-' + index + '-note'" @change="setOption(field, $event)">
              <option v-if="optionIndex(field) < 0" value="-1" disabled>请选择</option>
              <option v-for="(option, position) in field.options" :key="position" :value="String(position)">{{ option.label }}</option>
            </select>
            <span v-else-if="field.type === 'hotkey'" class="hotkey">
              <input type="text" readonly :value="text(modelValue[field.key])" placeholder="点击后按下按键"
                :data-testid="'field-' + path(field.key)" :aria-invalid="!!error(field)"
                :aria-describedby="uid + '-' + index + '-note'" @keydown="captureKey(field, $event)">
              <button type="button" class="icon-btn" :aria-label="'清除' + field.label" :disabled="!modelValue[field.key]"
                @click="set(field.key, '')"><X :size="15"/></button>
            </span>
            <textarea v-else-if="field.type === 'string' && field.multiline" rows="3" :value="text(modelValue[field.key])"
              :placeholder="field.placeholder" :maxlength="field.maxLength" :data-testid="'field-' + path(field.key)"
              :aria-invalid="!!error(field)" :aria-describedby="uid + '-' + index + '-note'" @input="setText(field, $event)"/>
            <input v-else :type="field.sensitive ? 'password' : 'text'" :autocomplete="field.sensitive ? 'off' : undefined"
              spellcheck="false" :value="text(modelValue[field.key])"
              :placeholder="field.sensitive ? '敏感信息，确认单中不会显示' : field.type === 'string' ? field.placeholder : undefined"
              :data-testid="'field-' + path(field.key)" :aria-invalid="!!error(field)"
              :aria-describedby="uid + '-' + index + '-note'" @input="setText(field, $event)">
            <small v-if="(field.type === 'integer' || field.type === 'number') && field.unit" class="unit">{{ field.unit }}</small>
          </span>
        </label>

        <div :id="uid + '-' + index + '-note'">
          <small v-if="ownError(field)" class="failed field-error" role="alert">{{ ownError(field) }}</small>
          <small v-if="field.type === 'select' && field.options[optionIndex(field)]?.description" class="muted help">
            {{ field.options[optionIndex(field)].description }}
          </small>
          <small v-if="field.help" class="muted help">{{ field.help }}</small>
        </div>
      </div>
    </template>
    <details v-if="advanced.length && advancedVisible" class="schema-advanced" :open="advancedInvalid || undefined">
      <summary>高级选项</summary>
      <SchemaField flat :fields="advanced" :context="fields" :prefix="prefix" :model-value="modelValue"
        @update:model-value="emit('update:modelValue', $event)"/>
    </details>
  </div>
</template>

<style scoped>
.schema-fields { display: grid; gap: 10px; min-width: 0; }
.schema-group { margin: 6px 0 0; font-size: 13px; color: #435673; }
.schema-field { display: grid; gap: 4px; min-width: 0; font-size: 13px; overflow-wrap: anywhere; }
.value-field { display: grid; gap: 5px; }
.control { display: flex; align-items: center; gap: 6px; min-width: 0; }
.control > input, .control > select, .control > textarea, .hotkey input, .list-item input {
  flex: 1; min-width: 0; min-height: 34px; padding: 6px 8px;
  border: 1px solid var(--line); border-radius: 7px; background: var(--surface); font: inherit; color: inherit;
}
.control textarea { resize: vertical; }
.hotkey { display: flex; flex: 1; gap: 4px; min-width: 0; }
.hotkey input { cursor: pointer; text-transform: uppercase; }
.unit { flex: none; }
.boolean-field { display: flex; gap: 8px; align-items: center; }
.boolean-field input { accent-color: var(--plugin-accent, var(--accent)); }
.schema-set { display: grid; gap: 8px; min-width: 0; margin: 0; padding: 9px 10px 10px; border: 1px solid var(--line); border-radius: 9px; }
.schema-set legend { padding: 0 4px; font-weight: 600; }
.list-item, .array-item { display: flex; align-items: flex-start; gap: 6px; min-width: 0; }
.array-item > :first-child { flex: 1; padding: 8px; border-radius: 8px; background: color-mix(in srgb, var(--line) 35%, transparent); }
.add-item { justify-self: start; height: 30px; padding-inline: 10px; }
.help, .field-error { display: block; line-height: 1.5; }
[aria-invalid=true] { border-color: #bb4e58 !important; outline: 1px solid #bb4e58; }
fieldset[aria-invalid=true] { outline: none; }
.schema-advanced summary { cursor: pointer; color: var(--plugin-accent, var(--accent)); font-size: 13px; margin-bottom: 8px; }
</style>
