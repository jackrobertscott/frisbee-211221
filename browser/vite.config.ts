/// <reference types="vitest/config" />
import babel from '@rolldown/plugin-babel'
import react, {reactCompilerPreset} from '@vitejs/plugin-react'
import {resolve} from 'path'
import {defineConfig, type Plugin} from 'vite'

/**
 * Links the league's home screen icon and manifest from `public/icons`. They
 * go in the HTML itself so phones see them without waiting for the app to run.
 */
const homeScreenIcon = (): Plugin => {
  let folder: string
  return {
    name: 'home-screen-icon',
    configResolved: ({env}) => {
      const leagueKey: string = env.VITE_LEAGUE_KEY || 'marlow'
      folder = `/icons/${leagueKey === 'marlow' ? 'marlow' : 'pul'}`
    },
    transformIndexHtml: () => [
      {
        tag: 'link',
        attrs: {rel: 'apple-touch-icon', href: `${folder}/apple-touch-icon.png`},
      },
      {
        tag: 'link',
        attrs: {rel: 'manifest', href: `${folder}/manifest.webmanifest`},
      },
    ],
  }
}

/** Starts connecting to the API server while the app's code is downloading. */
const serverPreconnect = (): Plugin => {
  let server: string | undefined
  return {
    name: 'server-preconnect',
    configResolved: ({env}) => {
      server = env.VITE_URL_SERVER
    },
    transformIndexHtml: () =>
      server
        ? [
            {
              tag: 'link',
              attrs: {
                rel: 'preconnect',
                href: new URL(server).origin,
                crossorigin: true,
              },
              injectTo: 'head-prepend',
            },
          ]
        : [],
  }
}

export default defineConfig({
  plugins: [
    react(),
    homeScreenIcon(),
    serverPreconnect(),
    babel({
      presets: [reactCompilerPreset()],
    }),
  ],
  server: {
    port: 3000,
  },
  test: {
    include: ['src/**/*.test.{ts,tsx}'],
    environment: 'jsdom',
    setupFiles: ['src/test/setup.ts'],
    env: {
      VITE_URL_SERVER: 'http://server.test',
      VITE_URL_CLIENT: 'http://client.test',
    },
    coverage: {
      include: ['src/**'],
      exclude: ['src/ui/**', 'src/test/**', 'src/**/*.test.{ts,tsx}', 'src/main.tsx'],
    },
  },
  build: {
    rolldownOptions: {
      output: {
        comments: false, // hide comments in bundled output
      },
    },
  },
  resolve: {
    alias: [
      {find: /^@ui$/, replacement: resolve(__dirname, 'src/ui/index.ts')},
      {find: /^@ui\//, replacement: resolve(__dirname, 'src/ui') + '/'},
      {find: '@browser', replacement: resolve(__dirname, 'src')},
      {find: '@shared', replacement: resolve(__dirname, '../shared/src')},
    ],
  },
})
