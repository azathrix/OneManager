<script setup lang="ts">
import { computed, nextTick, ref, useId, watch } from 'vue'
import { ArrowDown, ArrowUp, Braces, ChevronRight, Clipboard, Copy, GripVertical, Plus, Repeat, Swords, Trash2, Users, X } from '@lucide/vue'
import { characterGroups } from './wutheringFields'
import { moveTo, useSortable } from '../../plugins/sortable'
import {
  combatCharacters, combatSlots, createStrategy, libraryIssue, maxRotationMs, maxRotationSteps, minRotationMs, rotationActions,
  type CombatLibrary, type CombatStrategy, type CombatTeam, type RotationStep,
} from './combatLibrary'

const props = defineProps<{ page: 'teams' | 'combat'; disabled: boolean; dirty: boolean }>()
const library = defineModel<CombatLibrary>('library', { required: true })
const uid = useId()
const selectedTeamId = ref('')
const selectedStrategyId = ref('')
const team = computed(() => library.value.teams.find(item => item.id === selectedTeamId.value) ?? library.value.teams[0])
const strategy = computed(() => library.value.strategies.find(item => item.id === selectedStrategyId.value) ?? library.value.strategies[0])
const strategyById = computed(() => new Map(library.value.strategies.map(item => [item.id, item])))
const strategyTeams = computed(() => library.value.teams.filter(item => item.strategyId === strategy.value?.id))
const strategyTeamNames = computed(() => strategyTeams.value.map(item => item.name).join('、'))
const rotation = computed(() => strategy.value?.rotation ?? [])
const settings = [
  { key: 'useResonanceSkill', label: '共鸣技能' },
  { key: 'useLiberation', label: '共鸣解放' },
  { key: 'useEchoSkill', label: '声骸技能' },
  { key: 'rotateTeam', label: '队伍轮换' },
  { key: 'autoTarget', label: '自动锁敌（每场一次）' },
] as const
const numbers = [
  { key: 'healBelowPercent', label: '治疗触发血量', min: 1, max: 99, unit: '%', hint: '低于此血量时切换治疗位' },
  { key: 'heavyAttackMs', label: '重击按住时长', min: 0, max: 1500, unit: '毫秒', hint: '0 关闭，或填 200–1500' },
] as const

const jsonMode = ref<'import' | 'export'>()
const pastedJson = ref('')
const exportText = computed(() => JSON.stringify({ formatVersion: 1, ...library.value }, null, 2))
const issue = computed(() => libraryIssue(library.value))
const jsonInput = ref<HTMLTextAreaElement>()
const jsonStatus = ref('')
const undo = ref<{ before: CombatLibrary; after: string; team: string; strategy: string }>()
const canUndo = computed(() => props.dirty && undo.value?.after === JSON.stringify(library.value))
watch(() => props.dirty, dirty => {
  if (!dirty) {
    undo.value = undefined
    jsonStatus.value = ''
  }
})
function rollbackImport() {
  if (!canUndo.value || !undo.value || props.disabled) return
  const snapshot = undo.value
  library.value = snapshot.before
  selectedTeamId.value = snapshot.team
  selectedStrategyId.value = snapshot.strategy
  undo.value = undefined
  jsonStatus.value = '已撤销本次导入。'
}
const nameInput = ref<HTMLInputElement>()
const moveStatus = ref('')

const sortable = useSortable((from, to) => moveStep(Number(from), Number(to)))
const { source: draggedStep, target: hoveredStep } = sortable
watch([selectedStrategyId, () => props.page], () => {
  sortable.finish()
  moveStatus.value = ''
})

function newId() {
  return Array.from(crypto.getRandomValues(new Uint8Array(12)), byte => byte.toString(16).padStart(2, '0')).join('')
}

function availableName(base: string, entries: { name: string }[]) {
  const names = new Set(entries.map(item => item.name.trim()))
  let candidate = base
  for (let number = 2; names.has(candidate); number++) {
    const suffix = ` ${number}`
    candidate = `${Array.from(base).slice(0, 40 - suffix.length).join('')}${suffix}`
  }
  return candidate
}

async function focusName() {
  await nextTick()
  nameInput.value?.focus()
  nameInput.value?.select()
}

function addTeam(source?: CombatTeam) {
  if (props.disabled) return
  const { teams, strategies } = library.value
  const first = strategies[0] ?? createStrategy(newId(), '智能战斗')
  const name = availableName(source ? `${Array.from(source.name).slice(0, 37).join('')} 副本` : '新队伍', teams)
  const next: CombatTeam = source
    ? { ...source, id: newId(), name, characters: [...source.characters] }
    : { id: newId(), name, characters: ['通用', '通用', '通用'], healerSlot: 0, strategyId: first.id }
  selectedTeamId.value = next.id
  library.value = { teams: [...teams, next], strategies: strategies.length ? strategies : [first] }
  void focusName()
}

function addStrategy(source?: CombatStrategy) {
  if (props.disabled) return
  const name = availableName(source ? `${Array.from(source.name).slice(0, 37).join('')} 副本` : '新战斗方案', library.value.strategies)
  const next = source
    ? { ...source, id: newId(), name, rotation: source.rotation.map(step => ({ ...step })) }
    : createStrategy(newId(), name)
  selectedStrategyId.value = next.id
  library.value = { ...library.value, strategies: [...library.value.strategies, next] }
  void focusName()
}

function updateTeam(change: Partial<CombatTeam>) {
  if (props.disabled || !team.value) return
  const id = team.value.id
  library.value = { ...library.value, teams: library.value.teams.map(item => item.id === id ? { ...item, ...change } : item) }
}

function updateCharacter(slot: number, event: Event) {
  const name = (event.target as HTMLSelectElement).value
  const character = combatCharacters.find(item => item === name)
  if (!team.value || !character) return
  const characters: CombatTeam['characters'] = [...team.value.characters]
  characters[slot - 1] = character
  updateTeam({ characters })
}

function removeTeam() {
  if (props.disabled || !team.value) return
  const { teams } = library.value
  const id = team.value.id
  const index = teams.indexOf(team.value)
  selectedTeamId.value = (teams[index + 1] ?? teams[index - 1])?.id ?? ''
  library.value = { ...library.value, teams: teams.filter(item => item.id !== id) }
}

function updateStrategy(change: Partial<CombatStrategy>) {
  if (props.disabled || !strategy.value) return
  const id = strategy.value.id
  library.value = { ...library.value, strategies: library.value.strategies.map(item => item.id === id ? { ...item, ...change } : item) }
}

function removeStrategy() {
  if (props.disabled || !strategy.value || strategyTeams.value.length) return
  const { strategies } = library.value
  const id = strategy.value.id
  const index = strategies.indexOf(strategy.value)
  selectedStrategyId.value = (strategies[index + 1] ?? strategies[index - 1])?.id ?? ''
  library.value = { ...library.value, strategies: strategies.filter(item => item.id !== id) }
}

function setMode(mode: CombatStrategy['mode']) {
  updateStrategy({ mode, rotation: mode === 'custom' && !rotation.value.length ? [{ slot: 1, action: 'basic', ms: 350 }] : rotation.value })
}

function moveStep(from: number, to: number) {
  if (props.disabled) return
  const reordered = moveTo(rotation.value, from, to)
  if (!reordered) return
  updateStrategy({ rotation: reordered })
  moveStatus.value = `第 ${from + 1} 步已移至第 ${to + 1} 步`
}

function updateStep(index: number, change: Partial<RotationStep>) {
  updateStrategy({ rotation: rotation.value.map((item, offset) => offset === index ? { ...item, ...change } : item) })
}

function addStep() {
  if (rotation.value.length >= maxRotationSteps) return
  updateStrategy({ rotation: [...rotation.value, { slot: rotation.value.at(-1)?.slot ?? 1, action: 'basic', ms: 350 }] })
}

function removeStep(index: number) {
  updateStrategy({ rotation: rotation.value.filter((_, offset) => offset !== index) })
}

async function showJson(mode: 'import' | 'export') {
  jsonMode.value = mode
  jsonStatus.value = ''
  await nextTick()
  jsonInput.value?.focus()
}

async function copyJson() {
  try {
    await navigator.clipboard.writeText(exportText.value)
    jsonStatus.value = '已复制 JSON。'
  } catch {
    jsonInput.value?.focus()
    jsonInput.value?.select()
    jsonStatus.value = '已选中文本，按 Ctrl+C 复制。'
  }
}

const preview = computed(() => {
  if (!pastedJson.value.trim()) return
  let parsed: unknown
  try {
    parsed = JSON.parse(pastedJson.value)
  } catch {
    return { problem: '无法读取 JSON，请检查粘贴的文本是否完整。' }
  }
  if (parsed && typeof parsed === 'object' && 'formatVersion' in parsed && parsed.formatVersion !== 1) {
    return { problem: '该配置版本不受支持，当前支持版本 1 和旧版无版本号配置。' }
  }
  const problem = libraryIssue(parsed)
  if (problem) return { problem }

  const imported = parsed as CombatLibrary
  const strategies = [...library.value.strategies]
  const teams = [...library.value.teams]
  const replacedIds = new Map<string, string>()
  for (const source of imported.strategies) {
    const id = newId()
    replacedIds.set(source.id, id)
    strategies.push({ ...source, id, name: availableName(source.name.trim(), strategies) })
  }
  for (const source of imported.teams) {
    teams.push({ ...source, id: newId(), name: availableName(source.name.trim(), teams), strategyId: replacedIds.get(source.strategyId)! })
  }
  const nextTeam = teams[library.value.teams.length]
  const nextStrategy = strategies[library.value.strategies.length]
  const names = [...teams.slice(library.value.teams.length), ...strategies.slice(library.value.strategies.length)].map(item => item.name)
  return { problem: '', names, nextTeam, nextStrategy, teams, strategies, imported }
})
function importJson() {
  const plan = preview.value
  if (props.disabled || !plan?.imported) return
  const { teams, strategies, imported, nextTeam, nextStrategy } = plan
  undo.value = {
    before: JSON.parse(JSON.stringify(library.value)),
    after: JSON.stringify({ teams, strategies }),
    team: selectedTeamId.value, strategy: selectedStrategyId.value,
  }
  if (nextTeam) selectedTeamId.value = nextTeam.id
  if (nextStrategy) selectedStrategyId.value = nextStrategy.id
  library.value = { teams, strategies }
  pastedJson.value = ''
  jsonMode.value = undefined
  jsonStatus.value = `已导入 ${imported.teams.length} 支队伍和 ${imported.strategies.length} 套战斗方案。`
}
</script>

<template>
  <div class="combat-library" :data-testid="page === 'teams' ? 'team-library' : 'combat-library'">
    <header class="library-heading">
      <div>
        <h3>{{ page === 'teams' ? '队伍管理' : '战斗配置' }}</h3>
        <p>{{ page === 'teams' ? '按游戏内的顺序设置角色，再为队伍选择战斗方案。' : '设置技能和轮换，或按顺序编排自定义战斗轴。' }}</p>
      </div>
      <button class="btn outline json-button" type="button" data-testid="combat-json-toggle" :aria-expanded="Boolean(jsonMode)"
        :aria-controls="uid + '-json'" @click="jsonMode ? jsonMode = undefined : showJson('export')"><Braces/>导入 / 导出</button>
    </header>

    <section v-if="jsonMode" :id="uid + '-json'" class="json-panel" aria-label="导入或导出 JSON">
      <header class="section-heading">
        <div class="segmented" aria-label="JSON 操作">
          <button type="button" data-testid="combat-json-export" :aria-pressed="jsonMode === 'export'" @click="showJson('export')">导出配置</button>
          <button type="button" data-testid="combat-json-import" :aria-pressed="jsonMode === 'import'" @click="showJson('import')">导入配置</button>
        </div>
        <button class="icon-btn" type="button" aria-label="关闭导入导出" @click="jsonMode = undefined"><X :size="16"/></button>
      </header>
      <p>{{ jsonMode === 'import' ? '粘贴导出的配置，队伍和方案将添加到当前列表。' : '复制这段 JSON，即可备份或分享队伍和战斗方案。' }}</p>
      <textarea v-if="jsonMode === 'export'" ref="jsonInput" :value="exportText" rows="7" spellcheck="false" readonly
        data-testid="combat-json-output" aria-label="导出的 JSON"/>
      <textarea v-else ref="jsonInput" v-model="pastedJson" rows="7" spellcheck="false" :disabled="disabled"
        data-testid="combat-json-input" aria-label="要导入的 JSON" placeholder="粘贴队伍与战斗方案 JSON"/>
      <template v-if="jsonMode === 'import' && preview">
        <p v-if="preview.problem" class="failed" role="alert">{{ preview.problem }}</p>
        <p v-else data-testid="combat-preview">将新增 {{ preview.imported?.teams.length }} 支队伍和 {{ preview.imported?.strategies.length }} 套方案，保留原配置。重名自动编号，保存前可取消更改。</p>
        <p v-if="preview.names">{{ preview.names.join('、') }}</p>
      </template>
      <div v-if="jsonMode === 'export'" class="json-actions">
        <button class="btn outline" type="button" data-testid="combat-json-copy" :disabled="Boolean(issue)" @click="copyJson"><Clipboard/>复制 JSON</button>
        <small v-if="issue">修正配置后即可复制。</small>
      </div>
      <button v-else class="btn outline" type="button" data-testid="combat-json-apply" :disabled="disabled || !preview?.imported" @click="importJson">确认导入</button>
    </section>
    <p v-if="jsonStatus" class="message" role="status">{{ jsonStatus }}
      <button v-if="canUndo" class="btn outline" type="button" data-testid="undo-import" :disabled="disabled" @click="rollbackImport">撤销本次导入</button>
    </p>

    <div v-if="page === 'teams'" class="library-grid">
      <aside class="entry-panel" aria-label="队伍列表">
        <div class="section-heading"><h4>我的队伍</h4><small>{{ library.teams.length }} 支</small></div>
        <ul v-if="library.teams.length" class="entries">
          <li v-for="item in library.teams" :key="item.id">
            <button class="entry" type="button" data-testid="team-select" :aria-pressed="team?.id === item.id" @click="selectedTeamId = item.id">
              <span class="entry-icon"><Users :size="16"/></span>
              <span class="entry-text"><strong>{{ item.name || '未命名队伍' }}</strong><small>{{ item.characters.join(' · ') }}</small></span>
              <ChevronRight class="entry-chevron" :size="15"/>
            </button>
          </li>
        </ul>
        <button class="btn outline add-entry" type="button" data-testid="team-add" :disabled="disabled" @click="addTeam()"><Plus/>新建队伍</button>
      </aside>

      <section v-if="team" class="editor" aria-label="编辑队伍">
        <div class="section-heading">
          <h4>队伍设置</h4>
          <div class="entry-actions">
            <button class="icon-btn" type="button" data-testid="team-copy" aria-label="复制队伍" title="复制队伍" :disabled="disabled" @click="addTeam(team)"><Copy :size="16"/></button>
            <button class="icon-btn remove" type="button" data-testid="team-remove" aria-label="删除队伍" title="删除队伍" :disabled="disabled" @click="removeTeam"><Trash2 :size="16"/></button>
          </div>
        </div>
        <label class="control">队伍名称
          <input ref="nameInput" type="text" data-testid="team-name" :value="team.name" maxlength="40" :disabled="disabled"
            @input="updateTeam({ name: ($event.target as HTMLInputElement).value })">
        </label>
        <div class="roster">
          <label v-for="slot in combatSlots" :key="slot" class="control slot">
            <span><span class="slot-icon" aria-hidden="true">{{ slot }}</span><span class="sr-only">{{ slot }}</span>号位</span>
            <select :data-testid="'team-character-' + slot" :value="team.characters[slot - 1]" :disabled="disabled" @change="updateCharacter(slot, $event)">
              <option value="通用">通用</option>
              <option value="自动识别">自动识别头像</option>
              <optgroup v-for="group in characterGroups" :key="group.label" :label="group.label">
                <option v-for="character in group.names" :key="character" :value="character">{{ character }}</option>
              </optgroup>
            </select>
          </label>
        </div>
        <small v-if="team.characters.includes('自动识别')" class="roster-hint" data-testid="portrait-hint">
          开战时核对头像。漂泊者属性、六链和主输出变体请手动选择。头像不明确时暂停出招，10 秒后停止。
        </small>
        <small v-if="strategyById.get(team.strategyId)?.mode === 'smart'" class="roster-hint" data-testid="team-profile-summary">
          {{ team.characters.every(name => name === '通用') ? '三个栏位均使用通用动作' : team.characters.join(' → ') }} · 按游戏内栏位顺序配置
        </small>
        <div class="form-pair">
          <label class="control">治疗位
            <select data-testid="team-healer-slot" :value="team.healerSlot" :disabled="disabled"
              @change="updateTeam({ healerSlot: Number(($event.target as HTMLSelectElement).value) as CombatTeam['healerSlot'] })">
              <option value="0">不指定</option>
              <option v-for="slot in combatSlots" :key="slot" :value="slot">{{ slot }} 号位 · {{ team.characters[slot - 1] }}</option>
            </select>
          </label>
          <label class="control">战斗方案
            <select data-testid="team-strategy" :value="team.strategyId" :disabled="disabled"
              @change="updateTeam({ strategyId: ($event.target as HTMLSelectElement).value })">
              <option v-for="item in library.strategies" :key="item.id" :value="item.id">{{ item.name || '未命名方案' }}</option>
            </select>
            <small>{{ strategyById.get(team.strategyId)?.mode === 'custom' ? '按自定义战斗轴循环' : '按角色策略、技能状态和协奏轮换' }}</small>
          </label>
        </div>
      </section>
      <div v-else class="blank-editor"><Users :size="22"/><p>新建队伍后即可指定角色和战斗方案。</p></div>
    </div>

    <div v-else class="library-grid">
      <aside class="entry-panel" aria-label="战斗方案列表">
        <div class="section-heading"><h4>战斗方案</h4><small>{{ library.strategies.length }} 套</small></div>
        <ul v-if="library.strategies.length" class="entries">
          <li v-for="item in library.strategies" :key="item.id">
            <button class="entry" type="button" data-testid="strategy-select" :aria-pressed="strategy?.id === item.id" @click="selectedStrategyId = item.id">
              <span class="entry-icon"><Swords :size="16"/></span>
              <span class="entry-text"><strong>{{ item.name || '未命名方案' }}</strong><small>{{ item.mode === 'smart' ? '智能战斗' : `自定义轴 · ${item.rotation.length} 步` }}</small></span>
              <ChevronRight class="entry-chevron" :size="15"/>
            </button>
          </li>
        </ul>
        <button class="btn outline add-entry" type="button" data-testid="strategy-add" :disabled="disabled" @click="addStrategy()"><Plus/>新建方案</button>
      </aside>

      <section v-if="strategy" class="editor" aria-label="编辑战斗方案">
        <div class="section-heading">
          <h4>方案设置</h4>
          <div class="entry-actions">
            <button class="icon-btn" type="button" data-testid="strategy-copy" aria-label="复制方案" title="复制方案" :disabled="disabled" @click="addStrategy(strategy)"><Copy :size="16"/></button>
            <button class="icon-btn remove" type="button" data-testid="strategy-remove" aria-label="删除方案"
              :title="strategyTeams.length ? '请先在队伍中更换战斗方案' : '删除方案'"
              :disabled="disabled || Boolean(strategyTeams.length)" @click="removeStrategy"><Trash2 :size="16"/></button>
          </div>
        </div>
        <label class="control">方案名称
          <input ref="nameInput" type="text" data-testid="strategy-name" :value="strategy.name" maxlength="40" :disabled="disabled"
            @input="updateStrategy({ name: ($event.target as HTMLInputElement).value })">
          <small v-if="strategyTeamNames">使用队伍 · {{ strategyTeamNames }}</small>
        </label>
        <div v-if="strategy.mode === 'smart' || issue" class="settings-heading"><h4>智能战斗选项</h4><small v-if="strategy.mode === 'custom'">切回智能战斗时生效</small></div>
        <div v-if="strategy.mode === 'smart' || issue" class="switches">
          <label v-for="setting in settings" :key="setting.key" class="switch">
            {{ setting.label }}
            <input type="checkbox" role="switch" :data-testid="'strategy-' + setting.key" :checked="strategy[setting.key]" :disabled="disabled"
              @change="updateStrategy({ [setting.key]: ($event.target as HTMLInputElement).checked })">
          </label>
        </div>
        <div v-if="strategy.mode === 'smart' || issue" class="form-pair">
          <label v-for="setting in numbers" :key="setting.key" class="control">{{ setting.label }}
            <span class="unit-input">
              <input type="number" :data-testid="'strategy-' + setting.key" :value="strategy[setting.key]" :min="setting.min" :max="setting.max"
                required step="1" :disabled="disabled" @input="updateStrategy({ [setting.key]: ($event.target as HTMLInputElement).valueAsNumber })">
              <span aria-hidden="true">{{ setting.unit }}</span>
            </span>
            <small>{{ setting.hint }}</small>
          </label>
        </div>
        <section class="rotation" :aria-labelledby="uid + '-rotation'">
          <div class="section-heading rotation-heading">
            <h4 :id="uid + '-rotation'"><Repeat :size="17"/>战斗轴</h4>
            <div class="segmented" role="group" aria-label="战斗模式">
              <button type="button" data-testid="rotation-mode-smart" :aria-pressed="strategy.mode === 'smart'" :disabled="disabled" @click="setMode('smart')">智能战斗</button>
              <button type="button" data-testid="rotation-mode-custom" :aria-pressed="strategy.mode === 'custom'" :disabled="disabled" @click="setMode('custom')">自定义轴</button>
            </div>
          </div>
          <p v-if="strategy.mode === 'smart'">根据战斗画面和技能状态选择动作。</p>
          <template v-else>
            <p>按顺序循环，技能冷却时跳过该步。长按和重击使用指定时长，条件等待到时继续下一步。其余时长为最短间隔。</p>
            <div v-if="rotation.length" class="axis-labels" aria-hidden="true">
              <span></span><span>角色位</span><span>动作</span><span>时长（毫秒）</span><span></span>
            </div>
            <ol class="axis-steps" data-testid="rotation-steps">
              <li v-for="(step, index) in rotation" :key="index" class="axis-step" data-testid="rotation-step"
                :data-dragged="draggedStep === String(index)" :data-drop-target="hoveredStep === String(index)"
                @dragover="sortable.over($event, String(index))" @drop="sortable.drop($event, String(index))">
                <span class="axis-index"><span>{{ index + 1 }}</span></span>
                <select :value="step.slot" :disabled="disabled" :aria-label="`第 ${index + 1} 步的角色位`" data-testid="rotation-slot"
                  @change="updateStep(index, { slot: Number(($event.target as HTMLSelectElement).value) as RotationStep['slot'] })">
                  <option v-for="slot in combatSlots" :key="slot" :value="slot">{{ slot }} 号位</option>
                </select>
                <select :value="step.action" :disabled="disabled" :aria-label="`第 ${index + 1} 步的动作`" data-testid="rotation-action"
                  @change="updateStep(index, { action: ($event.target as HTMLSelectElement).value as RotationStep['action'] })">
                  <option v-for="(label, action) in rotationActions" :key="action" :value="action">{{ label }}</option>
                </select>
                <input type="number" :value="step.ms" :min="minRotationMs" :max="maxRotationMs" step="1" required :disabled="disabled"
                  :aria-label="`第 ${index + 1} 步的时长（毫秒）`" data-testid="rotation-ms"
                  @input="updateStep(index, { ms: ($event.target as HTMLInputElement).valueAsNumber })">
                <div class="step-actions">
                  <button class="icon-btn" type="button" data-testid="rotation-up" :aria-label="`第 ${index + 1} 步上移`" title="上移"
                    :disabled="disabled || index === 0" @click="moveStep(index, index - 1)"><ArrowUp :size="14"/></button>
                  <button class="icon-btn" type="button" data-testid="rotation-down" :aria-label="`第 ${index + 1} 步下移`" title="下移"
                    :disabled="disabled || index === rotation.length - 1" @click="moveStep(index, index + 1)"><ArrowDown :size="14"/></button>
                  <button class="icon-btn remove" type="button" data-testid="rotation-remove" :aria-label="`删除第 ${index + 1} 步`" title="删除"
                    :disabled="disabled" @click="removeStep(index)"><Trash2 :size="14"/></button>
                </div>
                <span class="axis-grip" :draggable="!disabled" title="拖动调整顺序" data-testid="rotation-grip" aria-hidden="true"
                  @dragstart="sortable.start($event, String(index))" @dragend="sortable.finish"><GripVertical :size="15"/></span>
              </li>
            </ol>
            <div class="section-heading axis-footer">
              <button class="btn outline" type="button" data-testid="rotation-add" :disabled="disabled || rotation.length >= maxRotationSteps" @click="addStep"><Plus/>添加动作</button>
              <small>{{ rotation.length }} / {{ maxRotationSteps }} 步</small>
            </div>
            <span class="sr-only" role="status">{{ moveStatus }}</span>
          </template>
        </section>
      </section>
      <div v-else class="blank-editor"><Swords :size="22"/><p>新建方案后即可设置技能和战斗轴。</p></div>
    </div>
  </div>
</template>

<style scoped>
.roster-hint { color: var(--muted); line-height: 1.6; }
.combat-library {
  --combat-tone: var(--plugin-accent, var(--accent));
  --combat-tint: color-mix(in srgb, var(--combat-tone) 8%, white);
  --axis-columns: 18px 25px minmax(67px, .75fr) minmax(86px, 1.3fr) minmax(76px, .75fr) auto;
  container-type: inline-size;
  display: grid;
  gap: 14px;
  min-width: 0;
}
.library-heading, .section-heading, .entry-actions, .step-actions, .json-actions {
  display: flex;
  align-items: center;
  gap: 10px;
}
.library-heading, .section-heading { justify-content: space-between; }
.library-heading h3 { margin: 0; font-size: 16px; font-weight: 650; }
.library-heading p, .rotation p, .json-panel p, .message { margin: 4px 0 0; color: var(--muted); font-size: 12px; line-height: 1.55; }
.json-button { flex-shrink: 0; }
.library-grid {
  display: grid;
  grid-template-columns: minmax(160px, .8fr) minmax(0, 2.2fr);
  align-items: start;
  gap: 14px;
}
.entry-panel, .editor, .blank-editor, .json-panel { min-width: 0; border: 1px solid var(--line); border-radius: 12px; background: var(--surface); }
.entry-panel, .editor, .json-panel { display: grid; gap: 12px; padding: 14px; }
.entry-panel { background: #f8f9fd; }
.section-heading h4, .settings-heading h4 { display: flex; align-items: center; gap: 7px; margin: 0; font-size: 14px; font-weight: 650; }
.settings-heading { display: flex; align-items: baseline; flex-wrap: wrap; gap: 7px; }
.section-heading small { flex-shrink: 0; }
.entries { display: grid; gap: 6px; margin: 0; padding: 0; list-style: none; }
.entry {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr) auto;
  gap: 8px;
  width: 100%;
  min-height: 53px;
  padding: 8px;
  border: 1px solid var(--line);
  border-radius: 8px;
  background: var(--surface);
  text-align: left;
}
.entry:hover, .entry[aria-pressed=true] { border-color: color-mix(in srgb, var(--combat-tone) 32%, white); background: var(--combat-tint); }
.entry[aria-pressed=true] strong, .entry[aria-pressed=true] .entry-chevron { color: var(--combat-tone); }
.entry-icon { display: grid; place-items: center; width: 27px; height: 27px; border-radius: 7px; color: var(--combat-tone); background: var(--combat-tint); }
.entry[aria-pressed=true] .entry-icon { background: var(--surface); }
.entry-text { display: grid; gap: 2px; min-width: 0; overflow-wrap: anywhere; }
.entry-text strong { font-size: 13px; line-height: 1.35; }
.entry-text small { font-size: 11px; line-height: 1.35; }
.entry-chevron { color: var(--muted); }
.add-entry { justify-self: stretch; }
.entry-actions, .step-actions { gap: 2px; }
.entry-actions .icon-btn { width: 28px; height: 28px; }
.remove:not(:disabled):hover { color: #ad2434; background: #fce9ed; }
.control { display: grid; align-content: start; gap: 6px; min-width: 0; font-size: 13px; font-weight: 500; }
.control small { min-width: 0; overflow-wrap: anywhere; font-weight: 400; }
.combat-library input:not([type=checkbox]), .combat-library select, .combat-library textarea {
  width: 100%;
  min-width: 0;
  height: 35px;
  padding: 0 8px;
  border: 1px solid #dbe0ec;
  border-radius: 7px;
  color: inherit;
  background: var(--surface);
  font-weight: 400;
  font-size: 13px;
}
.combat-library input:invalid:not(:disabled) { border-color: #d45c63; }
.roster { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 8px; }
.slot { padding: 8px; border-radius: 9px; background: #f6f7fc; }
.slot > span { display: flex; align-items: center; gap: 5px; }
.slot-icon {
  display: grid;
  place-items: center;
  width: 20px;
  height: 20px;
  border-radius: 6px;
  background: var(--combat-tint);
  color: var(--combat-tone);
  font-weight: 600;
  font-size: 12px;
}
.form-pair, .switches { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; }
.switch {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  min-height: 35px;
  padding: 6px 8px;
  border: 1px solid var(--line);
  border-radius: 8px;
  background: #f8f9fd;
  font-size: 13px;
}
.switch input {
  appearance: none;
  flex: none;
  width: 32px;
  height: 18px;
  margin: 0;
  border: 1px solid #77849b;
  border-radius: 10px;
  background: radial-gradient(circle at 8px 50%, #fff 5px, transparent 5.5px) #77849b;
  cursor: pointer;
}
.switch input:checked { border-color: var(--combat-tone); background: radial-gradient(circle at 22px 50%, #fff 5px, transparent 5.5px) var(--combat-tone); }
.unit-input { display: flex; align-items: center; gap: 6px; }
.unit-input > span { flex: none; color: var(--muted); font-size: 12px; }
.blank-editor { display: grid; place-items: center; align-content: center; gap: 8px; min-height: 140px; padding: 18px; color: var(--muted); text-align: center; }
.blank-editor svg { color: var(--combat-tone); }
.blank-editor p { margin: 0; font-size: 13px; }
.rotation { min-width: 0; padding-top: 12px; border-top: 1px solid var(--line); }
.rotation h4 svg { color: var(--combat-tone); }
.segmented { display: flex; gap: 2px; padding: 2px; border-radius: 7px; background: #eef0f7; }
.segmented button { min-height: 28px; padding-inline: 8px; border: 1px solid transparent; border-radius: 6px; color: var(--muted); font-size: 12px; white-space: nowrap; }
.segmented button[aria-pressed=true] { border-color: var(--line); color: var(--combat-tone); background: var(--surface); font-weight: 600; }
.segmented button:hover:not(:disabled) { color: var(--combat-tone); }
.axis-labels, .axis-step { display: grid; grid-template-columns: var(--axis-columns); gap: 5px; align-items: center; padding: 5px; }
.axis-labels { margin-top: 6px; color: var(--muted); font-size: 11px; }
.axis-labels > :first-child { grid-column: span 2; }
.axis-steps { display: grid; gap: 5px; padding: 0; margin: 0; list-style: none; }
.axis-step { border: 1px solid var(--line); border-radius: 8px; background: #f8f9fd; }
.axis-step[data-dragged=true] { opacity: .55; }
.axis-step[data-drop-target=true] { border-color: var(--combat-tone); background: var(--combat-tint); }
.axis-index { display: grid; place-items: center; }
.axis-index span { display: grid; place-items: center; width: 21px; height: 21px; border-radius: 50%; background: var(--combat-tint); color: var(--combat-tone); font-size: 11px; font-weight: 650; }
.axis-grip { grid-area: 1 / 1; display: grid; place-items: center; color: var(--muted); cursor: grab; }
.axis-grip[draggable=false] { cursor: default; }
.axis-step input:not([type=checkbox]), .axis-step select { height: 31px; }
.step-actions .icon-btn { width: 23px; height: 27px; }
.axis-footer { margin-top: 8px; }
.axis-footer .btn { height: 32px; }
.json-panel { gap: 9px; }
.json-panel button:not(.icon-btn) { justify-self: start; }
.json-panel textarea { height: auto; min-height: 88px; resize: vertical; padding: 8px; font: 12px/1.5 Consolas, monospace; }
.json-panel .failed { color: #b3273a; }
.message { margin: 0; color: var(--combat-tone); }
.sr-only { position: absolute; width: 1px; height: 1px; padding: 0; margin: -1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; border: 0; }

@media (forced-colors: active) {
  .switch input { appearance: auto; width: auto; height: auto; }
}
@container (max-width: 660px) {
  .library-grid { grid-template-columns: minmax(0, 1fr); }
  .entries { grid-template-columns: repeat(auto-fit, minmax(min(150px, 100%), 1fr)); }
  .add-entry { justify-self: start; }
}
@container (max-width: 395px) {
  .library-heading { flex-wrap: wrap; }
  .editor, .entry-panel { padding: 9px; }
  .axis-labels, .axis-step { grid-template-columns: 15px 22px minmax(52px, .8fr) minmax(61px, 1fr) minmax(48px, .65fr) auto; gap: 3px; }
  .axis-step .icon-btn { width: 19px; }
  .axis-step select, .axis-step input:not([type=checkbox]) { padding-inline: 4px; font-size: 12px; }
}
</style>
