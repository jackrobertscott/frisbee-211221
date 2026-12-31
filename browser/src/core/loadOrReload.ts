const RELOADED_AT_KEY = 'frisbee.chunkReloadedAt'
/** A failure this soon after a reload means reloading didn't help. */
const RELOAD_WINDOW = 1000 * 60

/**
 * Imports a file, reloading the page when it is gone. A tab opened before a deploy asks for files the
 * deploy removed, and the failed import would blank the app; loading the page
 * again gets the new files.
 */
export const loadOrReload = async <T>(load: () => Promise<T>): Promise<T> => {
  try {
    return await load()
  } catch (error) {
    const reloadedAt = Number(sessionStorage.getItem(RELOADED_AT_KEY))
    if (Date.now() - reloadedAt < RELOAD_WINDOW) throw error
    sessionStorage.setItem(RELOADED_AT_KEY, String(Date.now()))
    window.location.reload()
    // stay on the loading state until the reload takes over
    return new Promise<T>(() => undefined)
  }
}
