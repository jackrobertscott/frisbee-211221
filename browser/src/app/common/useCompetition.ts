import {authPoint} from '@shared/auth/authAccess'
import {useState} from 'react'
import {TEndpointOutput} from '../../core/endpoints/createEndpoint'
import {useAuth} from '../../core/auth/useAuth'
import {$FeatureCompetitionLoad} from '../../core/endpoints/Feature'
import {useEndpoint} from '../../core/endpoints/useEndpoint'
import {useLoad} from '../../core/hooks/useLoad'
import {storage} from '../../core/storage'
import {useShell} from '../shell/ShellProvider'

export type TCompetition = TEndpointOutput<
  (typeof $FeatureCompetitionLoad)['OUT']
>

const COMPETITION_STORAGE_KEY = 'frisbee.competition'

/** Counts requests, so an older response never replaces a newer one. */
let latestRequest = 0

interface TStoredCompetition {
  seasonId: string
  data: TCompetition
}

/**
 * The season's teams and fixtures. Players see what this device last loaded
 * straight away, replaced as soon as the latest arrives. People who can edit
 * fixtures always wait for the latest, so they never save over newer changes.
 */
export const useCompetition = (
  onLoad?: (next: TCompetition, previous?: TCompetition) => void,
) => {
  const auth = useAuth()
  const shell = useShell()
  const seasonId = auth.season?.id
  const canEdit = auth.can(authPoint.fixtureManage)
  const $load = useEndpoint($FeatureCompetitionLoad)
  const readStored = () => {
    if (canEdit) return undefined
    const stored = storage.get<TStoredCompetition>(COMPETITION_STORAGE_KEY)
    return stored?.seasonId === seasonId ? stored?.data : undefined
  }
  const [stored] = useState(readStored)
  const competition = useLoad<TCompetition>(
    async () => {
      if (!seasonId) return {teams: [], fixtures: []}
      const request = ++latestRequest
      const previous = readStored()
      const data = await $load.fetch({seasonId})
      if (request === latestRequest)
        storage.set(COMPETITION_STORAGE_KEY, {seasonId, data})
      onLoad?.(data, previous)
      return data
    },
    [seasonId, shell.version],
    () => stored,
  )
  // someone given edit access since their last visit waits for the latest too
  if (canEdit && stored && competition.data === stored)
    return {...competition, data: undefined}
  return competition
}
