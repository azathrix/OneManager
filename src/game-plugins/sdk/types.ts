import type { Component } from 'vue'
import type { GameSettings, Group, Item, Plugin, Profile, Run } from '../../model'

export interface TablePreset {
  id: string
  name: string
  tasks: string[]
  options?: Record<string, Record<string, unknown>>
  page: string
  effects: string
  limits: string
  review?: string
}

type Check = {Ok:string} | {Err:string}
export interface GameBackends { captureBackend: string | null; inputBackend: string | null }
export interface GameApi {
  saveWorkspace: (params: { expected: unknown; workspace: unknown; changes: [Profile, Profile['config']][]; confirmedGroups: string[] }) => Promise<boolean>
  // backends 仅在插件声明 capabilities 时传入，空值表示使用插件推荐方式。
  savePath: (path: string, confirmedGroups: string[], launchOnDemand: boolean, backends?: GameBackends) => Promise<boolean>
  orderProfiles: (ids: string[]) => Promise<boolean>
  saveProfile: (profile: Profile, confirmedGroups: string[]) => Promise<Profile | undefined>
  deleteProfile: (id: string) => Promise<boolean>
  disableGame: () => Promise<boolean>
  refresh: () => void
  diagnose: () => Promise<{capture: Check; inputAccess: Check}>
  runProfile: (profile: Profile) => void
  startResident: (item: Item) => Promise<boolean>
  stopResident: () => void
  dirty: (dirty: boolean) => void
}
export interface DetailProps {
  plugin: Plugin
  settings: GameSettings
  profiles: Profile[]
  groups: Group[]
  loading: boolean
  error: string
  disabled: boolean
  activeRun: boolean
  active?: Run
  api: GameApi
}

export interface DetailHandle {
  locate?: (profileId?: string) => void
  createTable?: () => void
  leave?: (action: () => void) => void
}

export interface PluginUI {
  api: 1
  gameId: string
  version: string
  compatibleVersions?: string[]
  detail: Component
  parameters?: (config: Record<string, unknown>, plugin: Plugin) => {key:string; label:string; value:string}[]
  canLaunch?: (item: Item) => boolean
}
