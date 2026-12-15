<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { Check, Trash2, X } from '@lucide/vue'
import GameIcon from './GameIcon.vue'
import { games, type Group } from './model'

const props = defineProps<{ group: Group; busy: boolean; active: boolean; error: string }>()
const emit = defineEmits<{ close: []; save: [group: Group]; remove: [id: string] }>()
const dialog = ref<HTMLDialogElement>()
const draft = ref(structuredClone(props.group))
const deleting = ref(false)
const valid = computed(() => draft.value.name.trim() && draft.value.time && draft.value.items.length)
const index = (id: string) => draft.value.items.findIndex(i => i.gameId === id)
function toggle(gameId: string) {
  const pos = index(gameId)
  if (pos < 0) draft.value.items.push({ gameId, outcome: 'success' })
  else draft.value.items.splice(pos, 1)
}
onMounted(() => dialog.value?.showModal())
</script>

<template>
  <dialog ref="dialog" aria-labelledby="edit-heading" @cancel.prevent="emit('close')">
    <form v-if="!deleting" @submit.prevent="valid && emit('save', draft)">
      <header class="flex"><h2 id="edit-heading">{{ group.id ? '编辑分组' : '新建分组' }}</h2>
        <button type="button" class="icon-btn" aria-label="关闭" @click="emit('close')"><X/></button>
      </header>
      <label>分组名称
        <input v-model="draft.name" data-testid="group-name" maxlength="24" placeholder="例如，晚间日常" autofocus required>
      </label>
      <div class="pair">
        <label>每日开始时间
          <input v-model="draft.time" type="time" data-testid="group-time" required>
        </label>
        <label>每款游戏失败后
          <select v-model.number="draft.retries" data-testid="retry-value">
            <option v-for="count in [0,1,2,3,4,5]" :key="count" :value="count">
              {{ count ? '额外重试 ' + count + ' 次' : '直接执行下一款' }}
            </option>
          </select>
        </label>
      </div>
      <label class="check"><input v-model="draft.enabled" type="checkbox">启用每日定时演练</label>
      <div class="subheading">选择游戏 <small>按选择顺序加入，保存后可拖动排序</small></div>
      <div class="choices">
        <button v-for="g in games" :key="g.id" type="button" :data-testid="'pick-'+g.id"
          :aria-pressed="index(g.id) >= 0" @click="toggle(g.id)">
          <GameIcon :id="g.id"/>{{ g.title }}<span v-if="index(g.id) >= 0">{{ index(g.id) + 1 }}</span>
        </button>
      </div>
      <p v-if="active" class="muted">当前演练按原设置继续，修改下次生效。</p>
      <p v-if="error" role="alert" class="failed">{{ error }}</p>
      <footer>
        <button v-if="group.id" :disabled="active || busy" type="button" class="text-danger"
          :title="active ? '结束演练后才能删除' : ''" @click="deleting = true"><Trash2/>删除分组</button>
        <button class="btn secondary push" type="button" @click="emit('close')">取消</button>
        <button class="btn primary" data-testid="save-group" :disabled="!valid || busy"><Check/>保存分组</button>
      </footer>
    </form>
    <div v-else>
      <h2 id="edit-heading">删除「{{ group.name }}」？</h2>
      <p>分组与定时设置将被删除，已保存的演练记录会保留。</p>
      <p v-if="error" role="alert" class="failed">{{ error }}</p>
      <footer>
        <button class="btn secondary push" @click="deleting = false">返回</button>
        <button class="btn danger" :disabled="busy" @click="emit('remove', group.id)">确认删除</button>
      </footer>
    </div>
  </dialog>
</template>

<style scoped>
dialog { width: 510px; padding: 24px; }
.flex { justify-content: space-between; margin-bottom: 21px; }
label, .subheading { display: block; font-weight: 500; }
input:not([type=checkbox]), select {
  display: block; width: 100%; background: #15161f; margin-top: 8px; padding: 0 12px;
  border: 1px solid #363743; border-radius: 8px; color: var(--white); height: 40px;
}
.pair, .choices { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
.pair { margin: 16px 0; }
.check { display: flex; gap: 7px; align-items: center; margin-bottom: 22px; }
input[type=checkbox] { accent-color: #8571fa; width: 16px; height: 16px; margin: 0; }
small { color: var(--muted); font-weight: 400; margin-left: 5px; }
.choices { gap: 8px; margin-top: 10px; }
.choices button { border: 1px solid var(--line); padding: 8px; gap: 8px; border-radius: 9px; font-size: 13px; }
.choices button[aria-pressed=true] { border-color: #7660d6; background: #2e2947; }
.choices button:hover { background: #353449; }
.choices span:last-child:not(.game-icon) { margin-left: auto; color: #c6bbff; padding: 0 4px; font-weight: 600; }
.game-icon { width: 29px; border-radius: 7px; }
footer { display: flex; gap: 10px; margin-top: 24px; }
.text-danger { color: #ff929f; gap: 6px; font-size: 13px; }
</style>
