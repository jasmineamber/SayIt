import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const mocks = vi.hoisted(() => ({
  check: vi.fn(),
  downloadFork: vi.fn(),
  downloadServer: vi.fn(),
  setSetting: vi.fn(),
}))

vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }))
vi.mock('@/services/recorder', () => ({ getState: () => 'idle' }))
vi.mock('@/services/debugLog', () => ({ addRuntimeEvent: vi.fn() }))
vi.mock('@/services/store', () => ({
  getSetting: vi.fn(async (key: string, fallback: unknown) => (key === 'autoCheckUpdate' ? true : fallback)),
  setSetting: mocks.setSetting,
}))
vi.mock('@/services/bridge', () => ({
  verifyUpdatePackage: vi.fn().mockResolvedValue(true),
  installDownloadedUpdate: vi.fn(),
  downloadForkUpdate: mocks.downloadFork,
  downloadUpdate: mocks.downloadServer,
}))
vi.mock('@/services/runtimeConfig', () => ({
  getUpdateBaseUrl: () => 'https://server.test',
  getOfficialUpdateBaseUrl: () => 'https://official.test',
  isOfficialUpdateChannel: () => false,
}))
vi.mock('../updateChecker', () => ({
  checkVersionUpdate: mocks.check,
  compareVersions: (current: string, latest: string) => (current === latest ? 0 : 1),
}))

const forkInfo = {
  hasUpdate: true,
  currentVersion: '0.2.7',
  latestVersion: '0.2.8',
  downloadUrl: 'https://github.com/jasmineamber/SayIt/releases/download/v0.2.8-windows.1/SayIt_0.2.8_x64-setup.exe',
  releaseDate: null,
  sha512: 'checksum',
  error: null,
  sourceUrl: 'https://raw.githubusercontent.com/jasmineamber/SayIt/release-channel/update.json',
  source: 'fork',
  releaseTag: 'v0.2.8-windows.1',
  assetName: 'SayIt_0.2.8_x64-setup.exe',
}

beforeEach(() => {
  vi.resetModules()
  vi.useFakeTimers()
  mocks.check.mockReset().mockResolvedValue(forkInfo)
  mocks.downloadFork.mockReset().mockResolvedValue('C:/Temp/SayIt_0.2.8_x64-setup.exe')
  mocks.downloadServer.mockReset().mockResolvedValue('C:/Temp/server.exe')
  mocks.setSetting.mockReset().mockResolvedValue(undefined)
})

afterEach(() => {
  vi.clearAllTimers()
  vi.useRealTimers()
})

describe('Windows fork downloads', () => {
  it('uses the pinned fork command and records the source in pending state', async () => {
    const update = await import('../autoUpdate')
    await update.startUpdateService()

    expect(mocks.downloadFork).toHaveBeenCalledWith('v0.2.8-windows.1', 'SayIt_0.2.8_x64-setup.exe', 'checksum')
    expect(mocks.downloadServer).not.toHaveBeenCalled()
    expect(mocks.setSetting).toHaveBeenCalledWith(
      'pendingUpdate',
      expect.objectContaining({ source: 'fork', releaseTag: 'v0.2.8-windows.1' }),
    )
  })

  it('refuses a fork manifest without release identity instead of using the generic URL command', async () => {
    mocks.check.mockResolvedValue({ ...forkInfo, releaseTag: null })
    const update = await import('../autoUpdate')
    await update.startUpdateService()

    expect(mocks.downloadFork).not.toHaveBeenCalled()
    expect(mocks.downloadServer).not.toHaveBeenCalled()
    expect(update.getAutoUpdateState().error).toContain('release identity')
  })
})
