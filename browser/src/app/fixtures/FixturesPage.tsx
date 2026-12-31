import {authPoint} from '@shared/auth/authAccess'
import {TFixture} from '@shared/schemas/ioFixture'
import {
  Badge,
  Button,
  EmptyState,
  IconButton,
  Menu,
  MenuItem,
  Stack,
  toast,
} from '@ui'
import {
  CalendarClock,
  CalendarPlus,
  ExternalLink,
  Link2,
  Pencil,
  Plus,
  Share2,
  WandSparkles,
} from 'lucide-react'
import {useState} from 'react'
import {useAuth} from '../../core/auth/useAuth'
import {lazyPart, WhenOpened} from '../../core/lazyPart'
import {navigate} from '../../core/router/navigate'
import {FixtureGames, fixtureLayout} from './FixtureGames'
import './fixtures.css'
import {FixtureRow, FixtureRowSkeletons} from '../common/FixtureRow'
import {Loading} from '../common/Loading'
import {fmtDate} from '../common/format'
import {type TCompetition, useCompetition} from '../common/useCompetition'

const FixtureAdjustDialog = lazyPart(() =>
  import('./FixtureAdjustDialog').then((m) => m.FixtureAdjustDialog),
)
const FixtureEditDialog = lazyPart(() =>
  import('./FixtureEditDialog').then((m) => m.FixtureEditDialog),
)
const FixtureGenerateDialog = lazyPart(() =>
  import('./FixtureGenerateDialog').then((m) => m.FixtureGenerateDialog),
)

const DAY = 24 * 60 * 60 * 1000
const isUpcoming = (f: TFixture) =>
  new Date(f.date).getTime() + DAY > Date.now()

const upcomingIds = (data: TCompetition) =>
  data.fixtures.filter(isUpcoming).map((f) => f.id)

const shareUrl = (fixtureId: string) =>
  `${window.location.origin}/?fixtureId=${encodeURIComponent(fixtureId)}`

export function FixturesPage() {
  const auth = useAuth()
  const isAdmin = auth.can(authPoint.fixtureManage)
  const seasonId = auth.season?.id
  const [editing, editingSet] = useState<TFixture | 'new' | null>(null)
  const [generating, generatingSet] = useState(false)
  const [adjusting, adjustingSet] = useState(false)
  const competition = useCompetition((next, previous) => {
    const seen = previous?.fixtures.map((f) => f.id) ?? []
    const added = upcomingIds(next).filter((id) => !seen.includes(id))
    // rounds already on screen stay as the person left them
    openSet((o) => (previous ? [...o, ...added] : added))
  })
  const [open, openSet] = useState(() =>
    competition.data ? upcomingIds(competition.data) : [],
  )
  const teams = competition.data?.teams ?? []
  const fixtures = competition.data?.fixtures ?? []
  const next = fixtures.find(isUpcoming)
  const layout = fixtureLayout(fixtures)
  const myTeamId = auth.current?.team?.id
  const toggle = (id: string) =>
    openSet((o) => (o.includes(id) ? o.filter((x) => x !== id) : [...o, id]))
  const copyLink = (f: TFixture) => {
    navigator.clipboard
      .writeText(shareUrl(f.id))
      .then(() => toast.success('Link copied', {description: f.title}))
      .catch(() => toast.error('Could not copy the link'))
  }
  const done = () => {
    competition.reload()
  }

  return (
    <div className="fr-page">
      {isAdmin && (
        <div className="fr-actions">
          <Button
            leading={<WandSparkles />}
            onClick={() => generatingSet(true)}
            disabled={!competition.data}
            aria-label="Magic generate"
          >
            <span className="fr-hide-sm">Magic generate</span>
            <span className="fr-show-sm">Generate</span>
          </Button>
          <Button
            leading={<CalendarClock />}
            onClick={() => adjustingSet(true)}
            disabled={!fixtures.length}
            aria-label="Adjust fixtures"
          >
            Adjust<span className="fr-hide-sm"> fixtures</span>
          </Button>
          <Button
            leading={<Plus />}
            onClick={() => editingSet('new')}
            disabled={!competition.data}
            aria-label="Add fixture"
          >
            Add<span className="fr-hide-sm"> fixture</span>
          </Button>
        </div>
      )}

      {!competition.data ? (
        competition.failed ? (
          <Loading failed onRetry={competition.reload} />
        ) : (
          <FixtureRowSkeletons label="Loading fixtures" count={5} />
        )
      ) : fixtures.length === 0 ? (
        <EmptyState
          bordered
          icon={<CalendarPlus />}
          title="No fixtures yet"
          description={
            isAdmin
              ? 'Generate a full round robin in one go, or add fixtures one at a time.'
              : 'The draw hasn’t been published yet. Check back soon.'
          }
          actions={
            isAdmin && (
              <Button
                variant="primary"
                leading={<WandSparkles />}
                onClick={() => generatingSet(true)}
              >
                Magic generate
              </Button>
            )
          }
        />
      ) : (
        <Stack gap={2} className="fr-fx-list">
          {fixtures.map((f) => (
            <FixtureRow
              key={f.id}
              open={open.includes(f.id)}
              onToggle={() => toggle(f.id)}
              title={
                <span className="fr-fx-title">
                  <span className="fr-fx-title__text">{f.title}</span>
                  {f.grading && (
                    <Badge size="sm" variant="outline">
                      Grading
                    </Badge>
                  )}
                  {f.id === next?.id && (
                    <Badge size="sm" tone="info" data-next>
                      Next up
                    </Badge>
                  )}
                </span>
              }
              meta={fmtDate(f.date)}
              action={
                <>
                  <Menu
                    placement="bottom-end"
                    trigger={
                      <IconButton
                        size="sm"
                        variant="ghost"
                        aria-label={`Share ${f.title}`}
                      >
                        <Share2 />
                      </IconButton>
                    }
                  >
                    <MenuItem
                      icon={<ExternalLink />}
                      onSelect={() =>
                        navigate(`/?fixtureId=${encodeURIComponent(f.id)}`)
                      }
                    >
                      Open shareable view
                    </MenuItem>
                    <MenuItem icon={<Link2 />} onSelect={() => copyLink(f)}>
                      Copy link
                    </MenuItem>
                  </Menu>
                  {isAdmin && (
                    <Button
                      size="sm"
                      variant="ghost"
                      leading={<Pencil />}
                      aria-label={`Edit ${f.title}`}
                      onClick={() => editingSet(f)}
                    >
                      <span className="fr-fx-edit-label">Edit</span>
                    </Button>
                  )}
                </>
              }
            >
              <FixtureGames
                fixture={f}
                teams={teams}
                myTeamId={myTeamId}
                layout={layout}
              />
            </FixtureRow>
          ))}
        </Stack>
      )}

      {isAdmin && seasonId && (
        <>
          <WhenOpened open={editing !== null}>
            <FixtureEditDialog
              fixture={editing}
              teams={teams}
              onClose={() => editingSet(null)}
              onDone={() => {
                editingSet(null)
                done()
              }}
            />
          </WhenOpened>
          <WhenOpened open={generating}>
            <FixtureGenerateDialog
              open={generating}
              onOpenChange={generatingSet}
              seasonId={seasonId}
              teams={teams}
              fixtures={fixtures}
              onDone={() => {
                generatingSet(false)
                done()
              }}
            />
          </WhenOpened>
          <WhenOpened open={adjusting}>
            <FixtureAdjustDialog
              open={adjusting}
              onOpenChange={adjustingSet}
              fixtures={fixtures}
              seasonId={seasonId}
              onDone={() => {
                adjustingSet(false)
                done()
              }}
            />
          </WhenOpened>
        </>
      )}
    </div>
  )
}
