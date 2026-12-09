import { existsSync } from 'node:fs'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { defineConfig } from 'vitepress'
import type { DefaultTheme } from 'vitepress'

// Two channels are deployed from this one config: the latest tagged release
// (default, served at the site root) and nightly (built from the working
// tree, served under /nightly/). CI sets these env vars per build; `npm run
// dev`/`npm run build` with none set reproduces today's single-channel site.
const channel = process.env.DOCS_CHANNEL ?? 'nightly'
const srcDir = process.env.DOCS_SRC ?? 'docs'
const outDir = process.env.DOCS_OUT ?? '.vitepress/dist'
const base = process.env.DOCS_BASE ?? '/HUME/'
const releaseTag = process.env.DOCS_RELEASE_TAG ?? 'latest release'

// The channel you're currently on links internally (base-relative, correct
// in dev and in either deployed build); the other channel has no local
// build to point at, so it always links to the deployed site.
const releaseLink = channel === 'release' ? '/' : 'https://cvlmtg.github.io/HUME/'
const nightlyLink = channel === 'nightly' ? '/' : 'https://cvlmtg.github.io/HUME/nightly/'

const root = fileURLToPath(new URL('..', import.meta.url))

// The release build pairs main's sidebar (this file) with an older tag's
// docs/, so a page added since the tag would otherwise dangle. Prune it.
function pageExists(link: string): boolean {
  const file = link === '/' ? 'index.md' : `${link.slice(1)}.md`
  return existsSync(resolve(root, srcDir, file))
}

function pruneSidebar(items: DefaultTheme.SidebarItem[]): DefaultTheme.SidebarItem[] {
  return items.flatMap((item) => {
    const pruned = item.items ? pruneSidebar(item.items) : []
    if (pruned.length > 0) return [{ ...item, items: pruned }]
    // An entry whose children were all pruned stays as a plain link to its own page.
    if (item.link) return pageExists(item.link) ? [{ ...item, items: undefined, collapsed: undefined }] : []
    return item.items ? [] : [item]
  })
}

export default defineConfig({
  title: 'HUME',
  description: 'User manual for HUME — a modal text editor for the terminal',

  base,
  srcDir,
  outDir,
  // light + dark toggle (default). Use 'dark' to default to dark mode.
  appearance: true,

  // Load the theme fonts. (Or self-host them under /public for offline builds.)
  head: [
    // Head hrefs aren't base-rewritten by VitePress like markdown asset
    // paths are, so `base` must be prepended explicitly here.
    ['link', { rel: 'icon', type: 'image/svg+xml', href: `${base}favicon.svg` }],
    ['link', { rel: 'preconnect', href: 'https://fonts.googleapis.com' }],
    ['link', { rel: 'preconnect', href: 'https://fonts.gstatic.com', crossorigin: '' }],
    ['link', {
      rel: 'stylesheet',
      href: 'https://fonts.googleapis.com/css2?family=Newsreader:ital,wght@0,400;0,500;0,600;1,400;1,500&family=IBM+Plex+Mono:wght@400;500;600&family=IBM+Plex+Sans:wght@400;500;600&display=swap',
    }],
  ],

  markdown: {
    // Each space-separated word of inline code is its own <span>, so a table
    // that lets code wrap (theme/sand.css) breaks it only between words, never
    // after a hyphen inside one.
    config(md) {
      md.renderer.rules.code_inline = (tokens, idx, _options, _env, slf) => {
        const token = tokens[idx]
        const words = token.content.split(' ').map((word) => `<span>${md.utils.escapeHtml(word)}</span>`)
        return `<code${slf.renderAttrs(token)}>${words.join(' ')}</code>`
      }
    },
  },

  themeConfig: {
    nav: [
      { text: 'Manual', link: '/' },
      {
        text: channel === 'release' ? releaseTag : 'nightly',
        items: [
          // target: '_self' isn't cosmetic: without it, VitePress's SPA router
          // intercepts the click and resolves the other channel's absolute URL
          // against this build's own base, silently loading the wrong page chunk.
          { text: releaseTag, link: releaseLink, target: '_self', noIcon: true },
          { text: 'nightly', link: nightlyLink, target: '_self', noIcon: true },
        ],
      },
    ],

    sidebar: pruneSidebar([
      { text: 'Home', link: '/' },
      {
        text: 'Getting Started',
        items: [
          { text: 'Installation', link: '/installation' },
          { text: 'Getting Started', link: '/getting-started' },
          { text: 'Modes', link: '/modes' },
        ],
      },
      {
        text: 'Coming From',
        items: [
          { text: 'Vim / Neovim', link: '/from-vim' },
          { text: 'Helix', link: '/from-helix' },
          { text: 'Kakoune', link: '/from-kakoune' },
        ],
      },
      {
        text: 'Editing',
        items: [
          { text: 'Moving Around', link: '/moving-around' },
          { text: 'Editing', link: '/editing' },
          { text: 'Copy & Paste', link: '/copy-and-paste' },
          { text: 'Selections', link: '/selections' },
        ],
      },
      {
        text: 'Files & Languages',
        items: [
          { text: 'Files & Buffers', link: '/files-and-buffers' },
          { text: 'Fuzzy Finder', link: '/pickers' },
          { text: 'Syntax Highlighting', link: '/syntax-highlighting' },
          { text: 'Language Servers', link: '/lsp' },
        ],
      },
      {
        text: 'Customization',
        items: [
          { text: 'Configuration', link: '/configuration' },
          { text: 'Themes', link: '/themes' },
          { text: 'Plugins', link: '/plugins' },
          {
            text: 'Core Plugins',
            link: '/core-plugins',
            collapsed: false,
            items: [
              { text: 'core:plum', link: '/core-plugins/plum' },
              { text: 'core:markdown', link: '/core-plugins/markdown' },
              { text: 'core:lsp', link: '/core-plugins/lsp' },
              { text: 'core:lsp-install', link: '/core-plugins/lsp-install' },
              { text: 'core:pickers', link: '/core-plugins/pickers' },
              { text: 'core:git-diff', link: '/core-plugins/git-diff' },
              { text: 'core:undotree', link: '/core-plugins/undotree' },
              { text: 'core:colorizer', link: '/core-plugins/colorizer' },
              { text: 'core:buffer-words', link: '/core-plugins/buffer-words' },
              { text: 'core:vim-keybind', link: '/core-plugins/vim-keybind' },
              { text: 'core:classic-paste', link: '/core-plugins/classic-paste' },
              { text: 'core:stdlib', link: '/core-plugins/stdlib' },
            ],
          },
        ],
      },
      {
        text: 'Reference',
        items: [
          { text: 'Command-line Flags', link: '/cli' },
          { text: 'Command mode', link: '/command-mode' },
          { text: 'Settings', link: '/settings' },
          { text: 'Default Keys', link: '/default-keys' },
          { text: 'Editor Commands', link: '/editor-commands' },
        ],
      },
      {
        text: 'Extending HUME',
        items: [
          {
            text: 'Scripting Language',
            link: '/scripting',
            collapsed: false,
            items: [
              { text: 'Scheme Crash Course', link: '/scripting/scheme-crash-course' },
            ],
          },
          {
            text: 'Writing Plugins',
            link: '/writing-plugins',
            collapsed: false,
            items: [
              { text: 'Commands', link: '/writing-plugins/commands' },
              { text: 'Selections & Text', link: '/writing-plugins/text' },
              { text: 'Asking the User', link: '/writing-plugins/input' },
              { text: 'Hooks', link: '/writing-plugins/hooks' },
              { text: 'Options', link: '/writing-plugins/options' },
              { text: 'Files & Processes', link: '/writing-plugins/files-and-processes' },
              { text: 'Completion', link: '/writing-plugins/completion' },
              { text: 'Packaging a Plugin', link: '/writing-plugins/packaging' },
            ],
          },
          { text: 'Plugin API', link: '/plugin-api' },
          { text: 'Language Server API', link: '/lsp-api' },
          { text: 'Standard Library', link: '/standard-library' },
        ],
      },
    ]),

    socialLinks: [
      { icon: 'github', link: 'https://github.com/cvlmtg/HUME' },
    ],

    footer: {
      message: 'Released under the MIT License.',
    },

    search: { provider: 'local' },

    // Consumed by theme/Layout.vue to render the nightly banner.
    channel,
    releaseTag,
    releaseLink,
  } satisfies DefaultTheme.Config & {
    channel: string
    releaseTag: string
    releaseLink: string
  },
})
