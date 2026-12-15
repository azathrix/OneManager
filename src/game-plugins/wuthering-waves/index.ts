import type { PluginUI } from '../sdk/types'
import Detail from './Detail.vue'
import { presentation } from './presentation'

export default {
  api: 1, gameId: 'wuthering-waves', version: '0.3.19', compatibleVersions: ['0.3.15', '0.3.18'],
  detail: Detail, ...presentation,
} satisfies PluginUI
