import {TAuthPoint} from '@shared/auth/authAccess'
import {TSeason} from '@shared/schemas/ioSeason'
import {TSession} from '@shared/schemas/ioSession'
import {TTeam} from '@shared/schemas/ioTeam'
import {TUserSafe} from '@shared/schemas/ioUser'
import {createContext} from 'react'

export interface TAuth {
  token: string
  created: string
  userId: string
  session: TSession
  user: TUserSafe
  team?: TTeam
}

export interface TAuthPayload {
  session: TSession
  user: TUserSafe
  team?: TTeam
}

export interface TAuthContext {
  /** Whether the app can be shown, possibly from what this device last saw. */
  loaded: boolean
  /** Whether the latest season and session have arrived (or failed to). */
  refreshed: boolean
  season?: TSeason
  current?: TAuth
  login: (data: TAuthPayload) => void
  logout: () => void
  invalidate: () => void
  userSet: (user: TUserSafe) => void
  teamSet: (team?: TTeam) => void
  seasonSet: (season: TSeason, noReload?: boolean) => void
  isAdmin: () => boolean
  can: (point: TAuthPoint) => boolean
}

/** Default context methods warn when used outside <AuthProvider>. */
const contextNoop = (key: string) => (): any =>
  console.warn(`Context function "${key}()" is not correctly setup.`)

export const AuthContext = createContext<TAuthContext>({
  loaded: false,
  refreshed: false,
  login: contextNoop('login'),
  logout: contextNoop('logout'),
  invalidate: contextNoop('invalidate'),
  userSet: contextNoop('userSet'),
  teamSet: contextNoop('teamSet'),
  seasonSet: contextNoop('seasonSet'),
  isAdmin: contextNoop('isAdmin'),
  can: contextNoop('can'),
})
