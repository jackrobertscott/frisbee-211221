import {hasStatusCode, internalError} from '@shared/errors'
import {TSeason} from '@shared/schemas/ioSeason'
import {
  createElement as $,
  FC,
  ReactNode,
  useEffect,
  useRef,
  useState,
} from 'react'
import {$SecurityCurrent, $SecurityLogout} from '../endpoints/Security'
import {useLocalState} from '../hooks/useLocalState'
import {canAccess} from './authAccess'
import {AuthContext, TAuth, TAuthPayload} from './AuthContext'
import {AUTH_STORAGE_KEY, SEASON_STORAGE_KEY} from './authStorage'

export const AuthProvider: FC<{children: ReactNode}> = ({children}) => {
  const [season, seasonSet] = useLocalState<TSeason | undefined>(
    SEASON_STORAGE_KEY,
  )
  const [current, currentSet] = useLocalState<TAuth | undefined>(
    AUTH_STORAGE_KEY,
  )
  const currentSessionExpired =
    current?.session?.expiresOn !== undefined &&
    new Date(current.session.expiresOn).valueOf() <= Date.now()
  // Repeat visits open straight away on what this device last saw, while the
  // latest loads. Admins wait for it, so they never edit an old season. So does
  // anyone who just switched season, as the stored team is from the last one.
  const [opensEarly] = useState(
    () =>
      !!season &&
      !currentSessionExpired &&
      !current?.user.admin &&
      (!current || current.user.lastSeasonId === season.id),
  )
  const [refreshed, refreshedSet] = useState(false)
  const currentRef = useRef(current)
  currentRef.current = current
  const seasonRef = useRef(season)
  seasonRef.current = season
  const digestAuthPayload = (payload: TAuthPayload): TAuth => ({
    ...payload,
    token: payload.session.token,
    created: payload.session.createdOn,
    userId: payload.user.id,
  })
  const invalidate = () => currentSet(undefined)
  useEffect(() => {
    if (currentSessionExpired) {
      invalidate()
    }
    const token = currentSessionExpired ? undefined : current?.token
    $SecurityCurrent
      .fetch({seasonId: season?.id}, token)
      .then((data) => {
        // keep whatever the person changed while this was loading
        if (seasonRef.current === season) seasonSet(data.season)
        // someone else signed in, or this person signed out
        if (token && currentRef.current?.token !== token) return
        if (!data.auth) {
          if (token) invalidate()
        } else if (currentRef.current === current)
          currentSet(digestAuthPayload(data.auth))
      })
      .catch((error) => {
        if (
          token &&
          currentRef.current?.token === token &&
          hasStatusCode(error, 401)
        )
          invalidate()
      })
      .finally(() => refreshedSet(true))
  }, [])
  return $(AuthContext.Provider, {
    children,
    value: {
      loaded: opensEarly || refreshed,
      refreshed,
      season,
      current,
      login: (data) => currentSet(digestAuthPayload(data)),
      logout: () => {
        currentSet(undefined)
        $SecurityLogout.fetch(undefined, current?.token).catch(() => undefined)
        window.location.href = '/'
      },
      invalidate,
      userSet: (user) => {
        if (!current)
          throw internalError('Can not set user because user not logged in.', {
            errorCode: 'auth.user_set_without_current',
          })
        if (current.user?.id !== user.id)
          throw internalError('User does not match current user.', {
            errorCode: 'auth.user_mismatch',
          })
        currentSet({...current, user})
      },
      teamSet: (team) => {
        if (!current)
          throw internalError('Can not set team because user not logged in.', {
            errorCode: 'auth.team_set_without_current',
          })
        if (team === undefined) return currentSet({...current, team})
        if (season?.id !== team.seasonId)
          throw internalError('Team does not match current season.', {
            errorCode: 'auth.team_season_mismatch',
          })
        currentSet({...current, team})
      },
      seasonSet: (data, noReload) => {
        seasonSet(data)
        if (!noReload) setTimeout(() => window.location.reload())
      },
      isAdmin: () => !!current?.user.admin,
      can: (point) => canAccess(current, point),
    },
  })
}
