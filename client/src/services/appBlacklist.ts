import { invoke } from './bridge'

export type AppIdentityKind = 'executable' | 'packaged'

export interface BlacklistEntry {
  identityKind: AppIdentityKind
  identity: string
  displayName: string
  executableName?: string
}

export interface BlacklistApp extends BlacklistEntry {
  iconDataUrl?: string
}

export function getVoiceInputBlacklist() {
  return invoke<BlacklistApp[]>('get_voice_input_blacklist')
}

export function listBlacklistApps() {
  return invoke<BlacklistApp[]>('list_blacklist_apps')
}

export function saveVoiceInputBlacklist(entries: BlacklistEntry[]) {
  return invoke<BlacklistApp[]>('save_voice_input_blacklist', { entries })
}

export function isVoiceInputActivationBlocked() {
  return invoke<boolean>('is_voice_input_activation_blocked')
}
