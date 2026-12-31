import {Toaster} from '@ui'
import {Suspense} from 'react'
import {useAuth} from '../core/auth/useAuth'
import {lazyPart} from '../core/lazyPart'
import {Router} from '../core/router/Router'
import {useRouter} from '../core/router/useRouter'
import {Dashboard} from './shell/Dashboard'
import {FixtureShare} from './fixtures/FixtureShare'
import {Loading} from './common/Loading'
import {ShellProvider} from './shell/ShellProvider'

const AuthScreen = lazyPart(
  () => import('./auth/AuthScreen').then((m) => m.AuthScreen),
  {preload: true},
)
const SeasonSetup = lazyPart(() =>
  import('./seasons/SeasonSetup').then((m) => m.SeasonSetup),
)

export function App() {
  return (
    <>
      <Suspense fallback={<AppLoading />}>
        <AppRoutes />
      </Suspense>
      <Toaster position="top-center" />
    </>
  )
}

function AppRoutes() {
  const router = useRouter()
  if (router.query.fixtureId)
    return <FixtureShare fixtureId={router.query.fixtureId} />
  return <AppGuard />
}

function AppLoading() {
  return (
    <div className="fr-app">
      <Loading />
    </div>
  )
}

function AppGuard() {
  const auth = useAuth()
  const router = useRouter()
  const pathname = router.location?.pathname ?? ''
  if (!auth.loaded) return <AppLoading />
  if (!auth.season && !auth.current) return <AuthScreen />
  return (
    <Router
      fallback="/"
      routes={[
        (!auth.current || pathname.startsWith('/auth')) && {
          path: '/auth',
          render: () => <AuthScreen />,
        },
        {
          path: '/',
          render: () =>
            auth.season ? (
              <ShellProvider>
                <Dashboard />
              </ShellProvider>
            ) : (
              <ShellProvider>
                <SeasonSetup />
              </ShellProvider>
            ),
        },
      ]}
    />
  )
}
