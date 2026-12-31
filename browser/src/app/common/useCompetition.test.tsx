import {render, screen, waitFor} from '@testing-library/react'
import {describe, expect, it} from 'vitest'
import {makeAuth, makeSeason, makeTeam} from '../../test/fixtures'
import {makeAuthContext, renderApp} from '../../test/render'
import {mockServer} from '../../test/server'
import {AuthContext, type TAuthContext} from '../../core/auth/AuthContext'
import {ShellProvider} from '../shell/ShellProvider'
import {useCompetition} from './useCompetition'

const Names = () => {
  const {data} = useCompetition()
  return <p>{data ? data.teams.map((t) => t.name).join() : 'waiting'}</p>
}

describe('useCompetition', () => {
  it('shows players what they last saw until the latest arrives', async () => {
    const season = makeSeason()
    const team = makeTeam({seasonId: season.id, name: 'Old name'})
    const server = mockServer({
      '/FeatureCompetitionLoad': () => ({teams: [team], fixtures: []}),
    })
    const first = renderApp(<Names />, {context: {season}})
    expect(screen.getByText('waiting')).toBeInTheDocument()
    await screen.findByText('Old name')
    first.unmount()

    server.on('/FeatureCompetitionLoad', () => ({
      teams: [{...team, name: 'New name'}],
      fixtures: [],
    }))
    const second = renderApp(<Names />, {context: {season}})
    expect(screen.getByText('Old name')).toBeInTheDocument()
    await screen.findByText('New name')
    second.unmount()

    // another season, or someone who edits fixtures, starts empty
    const other = renderApp(<Names />, {context: {season: makeSeason()}})
    expect(screen.getByText('waiting')).toBeInTheDocument()
    await waitFor(() => expect(screen.queryByText('waiting')).toBeNull())
    other.unmount()
    renderApp(<Names />, {
      auth: makeAuth({user: {admin: true}}),
      context: {season},
    })
    expect(screen.getByText('waiting')).toBeInTheDocument()
    await screen.findByText('New name')
  })

  it('hides what was stored from someone just given edit access', async () => {
    const season = makeSeason()
    const team = makeTeam({seasonId: season.id, name: 'Old name'})
    mockServer({
      '/FeatureCompetitionLoad': () => ({teams: [team], fixtures: []}),
    })
    const player = makeAuthContext(makeAuth(), {season})
    const admin = makeAuthContext(makeAuth({user: {admin: true}}), {season})
    const first = renderApp(<Names />, {context: {season}})
    await screen.findByText('Old name')
    first.unmount()

    const ui = (context: TAuthContext) => (
      <AuthContext.Provider value={context}>
        <ShellProvider>
          <Names />
        </ShellProvider>
      </AuthContext.Provider>
    )
    const {rerender} = render(ui(player))
    expect(screen.getByText('Old name')).toBeInTheDocument()
    rerender(ui(admin))
    expect(screen.getByText('waiting')).toBeInTheDocument()
    await screen.findByText('Old name')
  })
})
