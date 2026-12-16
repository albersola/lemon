import type { HighlighterCore, LanguageRegistration } from 'shiki/core'
import { getCurrentTheme, type ThemeMode } from './settings'

const SHIKI_THEME: Record<ThemeMode, string> = {
  dark: 'github-dark-default',
  light: 'github-light-default',
}
const MAX_HIGHLIGHT_CHARS = 300_000

type Loader = () => Promise<{ default: LanguageRegistration[] }>

const LANGS: Record<string, Loader> = {
  javascript: () => import('shiki/langs/javascript.mjs'),
  typescript: () => import('shiki/langs/typescript.mjs'),
  jsx: () => import('shiki/langs/jsx.mjs'),
  tsx: () => import('shiki/langs/tsx.mjs'),
  json: () => import('shiki/langs/json.mjs'),
  jsonc: () => import('shiki/langs/jsonc.mjs'),
  html: () => import('shiki/langs/html.mjs'),
  css: () => import('shiki/langs/css.mjs'),
  scss: () => import('shiki/langs/scss.mjs'),
  markdown: () => import('shiki/langs/markdown.mjs'),
  yaml: () => import('shiki/langs/yaml.mjs'),
  toml: () => import('shiki/langs/toml.mjs'),
  ini: () => import('shiki/langs/ini.mjs'),
  dotenv: () => import('shiki/langs/dotenv.mjs'),
  xml: () => import('shiki/langs/xml.mjs'),
  rust: () => import('shiki/langs/rust.mjs'),
  python: () => import('shiki/langs/python.mjs'),
  go: () => import('shiki/langs/go.mjs'),
  java: () => import('shiki/langs/java.mjs'),
  kotlin: () => import('shiki/langs/kotlin.mjs'),
  c: () => import('shiki/langs/c.mjs'),
  cpp: () => import('shiki/langs/cpp.mjs'),
  csharp: () => import('shiki/langs/csharp.mjs'),
  swift: () => import('shiki/langs/swift.mjs'),
  ruby: () => import('shiki/langs/ruby.mjs'),
  php: () => import('shiki/langs/php.mjs'),
  lua: () => import('shiki/langs/lua.mjs'),
  elixir: () => import('shiki/langs/elixir.mjs'),
  haskell: () => import('shiki/langs/haskell.mjs'),
  zig: () => import('shiki/langs/zig.mjs'),
  nix: () => import('shiki/langs/nix.mjs'),
  shellscript: () => import('shiki/langs/shellscript.mjs'),
  sql: () => import('shiki/langs/sql.mjs'),
  graphql: () => import('shiki/langs/graphql.mjs'),
  proto: () => import('shiki/langs/proto.mjs'),
  docker: () => import('shiki/langs/docker.mjs'),
  make: () => import('shiki/langs/make.mjs'),
  hcl: () => import('shiki/langs/hcl.mjs'),
  diff: () => import('shiki/langs/diff.mjs'),
  vue: () => import('shiki/langs/vue.mjs'),
  svelte: () => import('shiki/langs/svelte.mjs'),
}

const BY_EXT: Record<string, string> = {
  js: 'javascript',
  mjs: 'javascript',
  cjs: 'javascript',
  ts: 'typescript',
  mts: 'typescript',
  cts: 'typescript',
  htm: 'html',
  md: 'markdown',
  mdx: 'markdown',
  yml: 'yaml',
  lock: 'toml',
  cfg: 'ini',
  conf: 'ini',
  env: 'dotenv',
  svg: 'xml',
  plist: 'xml',
  rs: 'rust',
  py: 'python',
  pyi: 'python',
  kt: 'kotlin',
  kts: 'kotlin',
  h: 'c',
  hpp: 'cpp',
  hh: 'cpp',
  cc: 'cpp',
  cxx: 'cpp',
  cs: 'csharp',
  rb: 'ruby',
  ex: 'elixir',
  exs: 'elixir',
  hs: 'haskell',
  sh: 'shellscript',
  bash: 'shellscript',
  zsh: 'shellscript',
  gql: 'graphql',
  tf: 'hcl',
  patch: 'diff',
  jsonl: 'json',
}

const BY_NAME: Record<string, string> = {
  dockerfile: 'docker',
  containerfile: 'docker',
  makefile: 'make',
  gnumakefile: 'make',
  'package-lock.json': 'json',
  'tsconfig.json': 'jsonc',
  '.bashrc': 'shellscript',
  '.zshrc': 'shellscript',
  '.profile': 'shellscript',
  '.gitignore': 'ini',
  '.gitattributes': 'ini',
  '.editorconfig': 'ini',
}

function guessLang(path: string): string | null {
  const base = path.split('/').pop()!.toLowerCase()
  if (BY_NAME[base]) return BY_NAME[base]
  if (base.startsWith('.env')) return 'dotenv'
  if (base.startsWith('dockerfile')) return 'docker'
  const ext = base.includes('.') ? base.split('.').pop()! : ''
  const lang = BY_EXT[ext] ?? ext
  return lang in LANGS ? lang : null
}

let highlighter: Promise<HighlighterCore> | null = null

function getHighlighter() {
  highlighter ??= (async () => {
    const [{ createHighlighterCore }, { createJavaScriptRegexEngine }] = await Promise.all([
      import('shiki/core'),
      import('shiki/engine/javascript'),
    ])
    return createHighlighterCore({
      themes: [
        import('shiki/themes/github-dark-default.mjs'),
        import('shiki/themes/github-light-default.mjs'),
      ],
      langs: [],
      engine: createJavaScriptRegexEngine(),
    })
  })()
  return highlighter
}

export type Token = { content: string; color?: string; fontStyle?: number }

export async function tokenize(
  path: string,
  lines: string[],
  theme: ThemeMode = getCurrentTheme(),
): Promise<Token[][] | null> {
  const lang = guessLang(path)
  const text = lines.join('\n')
  if (!lang || text.length > MAX_HIGHLIGHT_CHARS) return null
  try {
    const h = await getHighlighter()
    if (!h.getLoadedLanguages().includes(lang)) await h.loadLanguage(LANGS[lang]())
    return h.codeToTokensBase(text, { lang, theme: SHIKI_THEME[theme] })
  } catch (e) {
    console.warn('tokenize failed', path, e)
    return null
  }
}

export async function highlight(
  path: string,
  text: string,
  theme: ThemeMode = getCurrentTheme(),
): Promise<string | null> {
  const lang = guessLang(path)
  if (!lang || text.length > MAX_HIGHLIGHT_CHARS) return null
  return highlightByLang(lang, text, theme)
}

export async function highlightLang(
  rawLang: string,
  text: string,
  theme: ThemeMode = getCurrentTheme(),
): Promise<string | null> {
  const key = rawLang.trim().toLowerCase()
  if (!key || text.length > MAX_HIGHLIGHT_CHARS) return null
  const lang = key in LANGS ? key : BY_EXT[key] ?? null
  if (!lang || !(lang in LANGS)) return null
  return highlightByLang(lang, text, theme)
}

async function highlightByLang(lang: string, text: string, theme: ThemeMode): Promise<string | null> {
  try {
    const h = await getHighlighter()
    if (!h.getLoadedLanguages().includes(lang)) await h.loadLanguage(LANGS[lang]())
    return h.codeToHtml(text, { lang, theme: SHIKI_THEME[theme] })
  } catch (e) {
    console.warn('highlight failed', lang, e)
    return null
  }
}
