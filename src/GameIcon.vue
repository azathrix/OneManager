<script setup lang="ts">
import { game, gameIconFor } from './model'
defineProps<{ id: string }>()
</script>

<template>
  <span class="game-icon" :style="{ '--accent': game(id).color }" aria-hidden="true">
    <img v-if="gameIconFor(id)" :src="gameIconFor(id)" alt="">
    <svg v-else viewBox="0 0 32 32" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round">
      <g v-if="id === 'wuthering-waves'">
        <path d="M2 16h3l3-6 4 14L17 5l4 17 3-10 2 4h4"/>
        <path d="M4 21q12 12 24 0" stroke-width="1.3" opacity=".7"/>
      </g>
      <g v-else-if="id === 'zenless-zone-zero'" fill="currentColor" stroke="none">
        <path d="M9 5h18L14 18h-7l9-8H5zm14 22H5l13-13h7l-9 8h11z"/>
      </g>
      <g v-else-if="id === 'azur-promilia'">
        <path d="M16 2q1.5 12 13 14-11.5 2-13 14Q14.5 18 3 16 14 14 16 2Z" stroke-width="2"/>
        <path d="m16 11 3 5-3 5-3-5zM6 4l1 3 3 1-3 1-1 3-1-3-3-1 3-1z" stroke="none" fill="currentColor"/>
      </g>
      <g v-else-if="id === 'neverness-to-everness'">
        <circle cx="16" cy="16" r="9.5"/>
        <ellipse cx="16" cy="16" rx="15" ry="4.5" transform="rotate(-40 16 16)" stroke-width="1.7"/>
        <circle cx="23" cy="8" r="2" fill="currentColor"/>
      </g>
      <path v-else d="m16 4 13 24H3zm0 12-3.5 7h7z" fill="currentColor" fill-rule="evenodd" stroke-width="1"/>
    </svg>
  </span>
</template>

<style scoped>
.game-icon {
  flex: none; width: 40px; aspect-ratio: 1; display: grid; place-items: center; border-radius: 11px;
  color: color-mix(in srgb, var(--accent) 66%, #001c47);
  background: color-mix(in srgb, var(--accent) 20%, #fff);
  box-shadow: inset 0 0 0 1px color-mix(in srgb, currentColor 10%, transparent);
}
svg { width: 68%; }
img { display: block; width: 100%; height: 100%; object-fit: cover; border-radius: inherit; aspect-ratio: 1; }
</style>
