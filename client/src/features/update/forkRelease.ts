const FORK_OWNER = 'jasmineamber'
const FORK_REPOSITORY = 'SayIt'
const FORK_CHANNEL_BRANCH = 'release-channel'

export const FORK_UPDATE_REPOSITORY = `${FORK_OWNER}/${FORK_REPOSITORY}`
export const FORK_UPDATE_MANIFEST_URL = `https://raw.githubusercontent.com/${FORK_UPDATE_REPOSITORY}/${FORK_CHANNEL_BRANCH}/update.json`

export interface ForkReleaseManifest {
  schemaVersion: 1
  version: string
  tag: string
  asset: string
  sha512: string
}

const NUMERIC_VERSION = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/
const WINDOWS_SEQUENCE = /^[1-9]\d*$/
const SHA512_BASE64 = /^[A-Za-z0-9+/]{86}==$/

export function forkReleaseTag(version: string, sequence: number): string {
  return `v${version}-windows.${sequence}`
}

export function forkReleaseAsset(version: string): string {
  return `SayIt_${version}_x64-setup.exe`
}

export function forkReleaseAssetUrl(tag: string, asset: string): string {
  return `https://github.com/${FORK_UPDATE_REPOSITORY}/releases/download/${encodeURIComponent(tag)}/${encodeURIComponent(asset)}`
}

export function parseForkReleaseManifest(value: unknown): ForkReleaseManifest | null {
  if (!value || typeof value !== 'object') return null
  const candidate = value as Record<string, unknown>
  if (candidate.schemaVersion !== 1) return null
  if (typeof candidate.version !== 'string' || !NUMERIC_VERSION.test(candidate.version)) return null
  if (typeof candidate.tag !== 'string' || !candidate.tag.startsWith(`v${candidate.version}-windows.`)) return null
  const sequence = candidate.tag.slice(`v${candidate.version}-windows.`.length)
  if (!WINDOWS_SEQUENCE.test(sequence)) return null
  if (candidate.asset !== forkReleaseAsset(candidate.version)) return null
  if (typeof candidate.sha512 !== 'string' || !SHA512_BASE64.test(candidate.sha512)) return null
  return {
    schemaVersion: 1,
    version: candidate.version,
    tag: candidate.tag,
    asset: candidate.asset,
    sha512: candidate.sha512,
  }
}

export async function fetchForkReleaseManifest(): Promise<ForkReleaseManifest> {
  const response = await fetch(FORK_UPDATE_MANIFEST_URL, {
    cache: 'no-store',
    signal: AbortSignal.timeout(10000),
  })
  if (!response.ok) throw new Error(`HTTP ${response.status}`)
  const manifest = parseForkReleaseManifest(await response.json())
  if (!manifest) throw new Error('invalid update manifest')
  return manifest
}
