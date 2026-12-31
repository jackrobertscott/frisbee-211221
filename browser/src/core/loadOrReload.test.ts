import {afterEach, beforeEach, describe, expect, it, vi} from 'vitest'
import {loadOrReload} from './loadOrReload'

const reload = vi.fn()

beforeEach(() => {
  reload.mockClear()
  sessionStorage.clear()
  vi.stubGlobal('location', {...window.location, reload})
})

afterEach(() => {
  vi.unstubAllGlobals()
})

const missingFile = () => Promise.reject(new TypeError('Failed to fetch'))

describe('loadOrReload', () => {
  it('returns what loaded', async () => {
    await expect(loadOrReload(async () => 'page')).resolves.toBe('page')
    expect(reload).not.toHaveBeenCalled()
  })

  it('reloads once when a file is gone, then gives up', async () => {
    void loadOrReload(missingFile)
    await vi.waitFor(() => expect(reload).toHaveBeenCalledTimes(1))
    await expect(loadOrReload(missingFile)).rejects.toThrow('Failed to fetch')
    expect(reload).toHaveBeenCalledTimes(1)
  })
})
