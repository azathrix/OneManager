<script setup lang="ts">
import { computed } from 'vue'
import { game, gameIconFor, gameMonogram } from './model'

const props = defineProps<{ id: string; title?: string }>()
const entry = computed(() => game(props.id, props.title))
const art = computed(() => gameIconFor(props.id))
</script>

<template>
  <span class="game-icon" :class="{ monogram: !art }" :style="{ '--icon-accent': entry.color }" aria-hidden="true">
    <img v-if="art" :src="art" alt="" draggable="false">
    <span v-else>{{ gameMonogram(entry.title) }}</span>
  </span>
</template>

<style scoped>
.game-icon {
  flex: none; width: 40px; aspect-ratio: 1; display: grid; place-items: center; border-radius: 11px;
}
.monogram {
  color: #fff; font-size: var(--game-monogram-size, 15px); font-weight: 700; letter-spacing: .03em;
  background:
    radial-gradient(circle at 24% 6%, color-mix(in srgb, var(--icon-accent) 45%, transparent), transparent 72%),
    linear-gradient(145deg, color-mix(in srgb, var(--icon-accent) 48%, #253053), #1c2441);
  box-shadow: inset 0 0 0 1px #ffffff30, 0 2px 6px #18213c26;
  text-shadow: 0 1px 3px #18213c99;
}
img { display: block; width: 100%; height: 100%; object-fit: cover; border-radius: inherit; aspect-ratio: 1; }
</style>
