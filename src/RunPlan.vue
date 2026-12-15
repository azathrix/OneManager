<script setup lang="ts">
import type { Item, Plugin } from './model'
import Plan from './game-plugins/sdk/Plan.vue'
import { installedUI } from './pluginRuntime'

defineProps<{ items: Item[]; plugins: Plugin[] }>()
</script>

<template>
  <Plan :items="items" :plugins="plugins" :ui-for="installedUI"/>
</template>
