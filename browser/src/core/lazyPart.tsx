import {
  type ComponentType,
  lazy,
  type ReactNode,
  Suspense,
  useEffect,
  useState,
} from 'react'
import {loadOrReload} from './loadOrReload'

/** Leaves the first screen's own requests alone. */
const PRELOAD_DELAY = 2000
const preloads = new Set<() => Promise<unknown>>()

/**
 * A component whose code downloads separately from the app. With `preload` it
 * is fetched soon after the app starts (see `usePreload`), so it is normally
 * ready before someone opens it.
 */
export const lazyPart = <P,>(
  load: () => Promise<ComponentType<P>>,
  options?: {preload?: boolean},
) => {
  if (options?.preload) preloads.add(load)
  return lazy(() => loadOrReload(load).then((part) => ({default: part})))
}

/** Downloads the `preload` parts in the background once the app has started. */
export const usePreload = () => {
  useEffect(() => {
    const timer = setTimeout(() => {
      // a part that fails here is fetched again when it is needed
      preloads.forEach((load) => load().catch(() => undefined))
    }, PRELOAD_DELAY)
    return () => clearTimeout(timer)
  }, [])
}

/** Mounts a lazy dialog the first time it opens, then keeps it for closing. */
export function WhenOpened({
  open,
  children,
}: {
  open: boolean
  children: ReactNode
}) {
  const [opened, openedSet] = useState(open)
  if (open && !opened) openedSet(true)
  return opened ? <Suspense fallback={null}>{children}</Suspense> : null
}
