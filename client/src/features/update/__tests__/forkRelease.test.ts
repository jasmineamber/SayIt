import { afterEach, describe, expect, it, vi } from 'vitest'
import {
  FORK_UPDATE_MANIFEST_URL,
  fetchForkReleaseManifest,
  forkReleaseAsset,
  forkReleaseAssetUrl,
  forkReleaseTag,
  parseForkReleaseManifest,
} from '../forkRelease'

const goodSha512 = `${'A'.repeat(86)}==`
const goodManifest = {
  schemaVersion: 1,
  version: '0.2.8',
  tag: 'v0.2.8-windows.1',
  asset: 'SayIt_0.2.8_x64-setup.exe',
  sha512: goodSha512,
}

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('own Windows release manifest', () => {
  it('accepts only the fixed manifest shape and naming scheme', () => {
    expect(parseForkReleaseManifest(goodManifest)).toEqual(goodManifest)
    expect(parseForkReleaseManifest({ ...goodManifest, schemaVersion: 2 })).toBeNull()
    expect(parseForkReleaseManifest({ ...goodManifest, version: '0.2.8-beta' })).toBeNull()
    expect(parseForkReleaseManifest({ ...goodManifest, tag: 'v0.2.9-windows.1' })).toBeNull()
    expect(parseForkReleaseManifest({ ...goodManifest, tag: 'v0.2.8-windows.0' })).toBeNull()
    expect(parseForkReleaseManifest({ ...goodManifest, asset: '../../evil.exe' })).toBeNull()
    expect(parseForkReleaseManifest({ ...goodManifest, asset: 'SayIt_0.2.9_x64-setup.exe' })).toBeNull()
    expect(parseForkReleaseManifest({ ...goodManifest, sha512: '' })).toBeNull()
    expect(parseForkReleaseManifest({ ...goodManifest, sha512: 'abc123' })).toBeNull()
  })

  it('constructs release names and download URLs from fixed repository data', () => {
    expect(forkReleaseTag('0.2.8', 2)).toBe('v0.2.8-windows.2')
    expect(forkReleaseAsset('0.2.8')).toBe('SayIt_0.2.8_x64-setup.exe')
    expect(forkReleaseAssetUrl('v0.2.8-windows.2', 'SayIt_0.2.8_x64-setup.exe')).toBe(
      'https://github.com/jasmineamber/SayIt/releases/download/v0.2.8-windows.2/SayIt_0.2.8_x64-setup.exe',
    )
  })

  it('reports missing or malformed manifests as failures instead of no update', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response('missing', { status: 404 })))
    await expect(fetchForkReleaseManifest()).rejects.toThrow('HTTP 404')
    expect(fetch).toHaveBeenCalledWith(FORK_UPDATE_MANIFEST_URL, expect.objectContaining({ cache: 'no-store' }))

    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(JSON.stringify({ version: '9.9.9' }))))
    await expect(fetchForkReleaseManifest()).rejects.toThrow('invalid update manifest')
  })
})
