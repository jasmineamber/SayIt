import { beforeEach, describe, expect, it, vi } from 'vitest'

const mocks = vi.hoisted(() => ({
  fetchFork: vi.fn(),
  getUpdateBaseUrl: vi.fn(),
  getOfficialUpdateBaseUrl: vi.fn(),
}))

vi.mock('@/lib/platform', () => ({ IS_WINDOWS: true, IS_MAC: false }))
vi.mock('@/services/runtimeConfig', () => ({
  getUpdateBaseUrl: mocks.getUpdateBaseUrl,
  getOfficialUpdateBaseUrl: mocks.getOfficialUpdateBaseUrl,
  isOfficialUpdateChannel: () => false,
}))
vi.mock('../forkRelease', () => ({
  FORK_UPDATE_MANIFEST_URL: 'https://updates.test/update.json',
  fetchForkReleaseManifest: mocks.fetchFork,
  forkReleaseAssetUrl: (tag: string, asset: string) => `https://github.com/test/${tag}/${asset}`,
}))

import { checkVersionUpdate } from '../updateChecker'

beforeEach(() => {
  mocks.fetchFork.mockReset()
  mocks.getUpdateBaseUrl.mockReset()
  mocks.getOfficialUpdateBaseUrl.mockReset()
})

describe('Windows own update channel', () => {
  it('uses the own manifest and exposes only its release identity', async () => {
    mocks.fetchFork.mockResolvedValue({
      schemaVersion: 1,
      version: '0.2.8',
      tag: 'v0.2.8-windows.1',
      asset: 'SayIt_0.2.8_x64-setup.exe',
      sha512: 'checksum',
    })

    await expect(checkVersionUpdate('0.2.7')).resolves.toMatchObject({
      hasUpdate: true,
      latestVersion: '0.2.8',
      source: 'fork',
      releaseTag: 'v0.2.8-windows.1',
      assetName: 'SayIt_0.2.8_x64-setup.exe',
      error: null,
    })
    expect(mocks.getUpdateBaseUrl).not.toHaveBeenCalled()
    expect(mocks.getOfficialUpdateBaseUrl).not.toHaveBeenCalled()
  })

  it('fails closed without falling back to the configured or official server', async () => {
    mocks.fetchFork.mockRejectedValue(new Error('HTTP 404'))

    const result = await checkVersionUpdate('0.2.7')
    expect(result).toMatchObject({
      hasUpdate: false,
      latestVersion: null,
      source: 'fork',
      error: expect.stringContaining('HTTP 404'),
    })
    expect(mocks.getUpdateBaseUrl).not.toHaveBeenCalled()
    expect(mocks.getOfficialUpdateBaseUrl).not.toHaveBeenCalled()
  })
})
