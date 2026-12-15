import Detail from './Detail.vue'
import type { PluginUI } from '../sdk/types'
import { parameters } from './parameters'

export default {
  api: 1,
  gameId: 'zenless-zone-zero',
  version: '0.1.3',
  detail: Detail,
  parameters,
} satisfies PluginUI
