<script setup lang="ts">
import { nextTick, ref, shallowRef } from 'vue'
import { Archive } from '@lucide/vue'

// 安装或升级插件会归档不兼容的旧任务表时，由用户确认后再继续。
const dialog = ref<HTMLDialogElement>()
const request = shallowRef<{ title: string; version: string; profiles: string[]; groups: string[] }>()
let decide: ((approved: boolean) => void) | undefined

async function confirm(title: string, version: string, profiles: string[], groups: string[]) {
  decide?.(false)
  request.value = { title, version, profiles, groups }
  await nextTick()
  dialog.value?.showModal()
  return new Promise<boolean>(resolve => { decide = resolve })
}
function finish(approved: boolean) {
  dialog.value?.close()
  decide?.(approved)
  decide = undefined
  request.value = undefined
}
defineExpose({ confirm })
</script>

<template>
  <dialog ref="dialog" class="archive-confirm" aria-labelledby="archive-confirm-title" data-testid="archive-confirm"
    @cancel.prevent="finish(false)">
    <template v-if="request">
      <header class="flex"><Archive :size="18"/><h2 id="archive-confirm-title">升级会归档旧任务表</h2></header>
      <p>{{ request.title }} v{{ request.version }} 使用新的任务格式，以下任务表无法继续使用。确认后会归档并清空它们，归档保留在本机，不会上传。</p>
      <section v-if="request.profiles.length">
        <h3>将归档的任务表</h3>
        <ul data-testid="archive-profiles"><li v-for="name in request.profiles" :key="name">{{ name }}</li></ul>
      </section>
      <section v-if="request.groups.length">
        <h3>受影响的调度表</h3>
        <ul data-testid="archive-groups"><li v-for="name in request.groups" :key="name">{{ name }}</li></ul>
        <p class="muted">这些调度表中引用旧任务表的项目会被移除；没有剩余项目的调度表会关闭定时。</p>
      </section>
      <p class="muted">客户端路径、启动方式和运行记录会保留。升级后请重新创建任务表。</p>
      <footer class="flex actions">
        <button type="button" class="btn secondary push" autofocus @click="finish(false)">取消</button>
        <button type="button" class="btn primary" data-testid="archive-confirm-accept" @click="finish(true)">归档并升级</button>
      </footer>
    </template>
  </dialog>
</template>

<style scoped>
.archive-confirm { width: min(560px, 94vw); max-height: calc(100vh - 36px); overflow-y: auto; }
header { gap: 9px; color: #a5610a; }
header h2 { color: var(--white); }
p { line-height: 1.6; color: #435673; overflow-wrap: anywhere; }
h3 { margin: 12px 0 6px; font-size: 13px; }
ul { margin: 0; padding: 8px 12px 8px 30px; border-radius: 8px; background: #f6f8fc; line-height: 1.7; overflow-wrap: anywhere; }
.actions { gap: 10px; padding-top: 14px; }
</style>
