// Syntax highlighting for code blocks (full preset + read-only views). The lowlight instance starts
// empty and the ~35 common grammars load on first use, so task panels never pay for them.
import { createLowlight } from 'lowlight'

type Highlighter = ReturnType<typeof createLowlight>
type Tree = ReturnType<Highlighter['highlight']>

/** Below this length detection is cheap (and one more word can still change the language). */
const DETECT_ALWAYS = 400
const CACHED = 100
/** Length of the text two strings share at their start and end together. */
function sharedEnds(a: string, b: string) {
  const max = Math.min(a.length, b.length)
  let start = 0
  while (start < max && a[start] === b[start]) start++
  let end = 0
  while (end < max - start && a[a.length - 1 - end] === b[b.length - 1 - end]) end++
  return start + end
}

/**
 * The code block extension re-highlights every code block of the document on each keystroke inside
 * one, and detecting the language of a block without one tries every grammar. So: results are
 * cached per text, and a longer block that was only edited a little keeps its detected language until
 * its length changed by a fifth.
 */
export function cachedHighlighter(base: Highlighter): Highlighter {
  const cache = new Map<string, Tree>()
  const detected: { text: string; length: number; language: string | undefined }[] = []
  let languages = 0
  function cached(key: string, make: () => Tree): Tree {
    // Grammars arrived meanwhile: what was rendered plain has to be done again.
    if (base.listLanguages().length !== languages) { languages = base.listLanguages().length; cache.clear(); detected.length = 0 }
    if (!languages) return make()
    const tree = cache.get(key) ?? make()
    cache.delete(key)
    cache.set(key, tree) // most recently used last
    if (cache.size > CACHED) cache.delete(cache.keys().next().value!)
    return tree
  }
  function detect(text: string): Tree {
    if (text.length < DETECT_ALWAYS) return base.highlightAuto(text)
    const known = detected.find(d => Math.abs(text.length - d.length) < d.length / 5 && sharedEnds(text, d.text) > Math.min(text.length, d.text.length) * 0.9)
    if (known?.language) { known.text = text; return base.highlight(known.language, text) }
    const tree = base.highlightAuto(text)
    if (known) detected.splice(detected.indexOf(known), 1)
    detected.unshift({ text, length: text.length, language: tree.data?.language })
    detected.length = Math.min(detected.length, 10)
    return tree
  }
  return {
    ...base,
    highlight: (language, text) => cached(`${language}\n${text}`, () => base.highlight(language, text)),
    highlightAuto: text => cached(`\n${text}`, () => detect(text)),
  }
}

export const lowlight = cachedHighlighter(createLowlight())

let loading: Promise<void> | null = null
export const languagesLoaded = () => lowlight.listLanguages().length > 0

/** Registers the common grammars once; resolves when they are available. */
export function loadLanguages(): Promise<void> {
  loading ??= import('./languages').then(m => { lowlight.register(m.common) }).catch(() => { loading = null })
  return loading
}

/** Languages offered in the code block picker (value = lowlight name). */
export const CODE_LANGUAGES: { label: string; value: string }[] = [
  { label: 'Plain text', value: '' },
  { label: 'Bash', value: 'bash' },
  { label: 'C', value: 'c' },
  { label: 'C++', value: 'cpp' },
  { label: 'C#', value: 'csharp' },
  { label: 'CSS', value: 'css' },
  { label: 'Diff', value: 'diff' },
  { label: 'Go', value: 'go' },
  { label: 'GraphQL', value: 'graphql' },
  { label: 'HTML / XML', value: 'xml' },
  { label: 'INI / TOML', value: 'ini' },
  { label: 'Java', value: 'java' },
  { label: 'JavaScript', value: 'javascript' },
  { label: 'JSON', value: 'json' },
  { label: 'Kotlin', value: 'kotlin' },
  { label: 'Lua', value: 'lua' },
  { label: 'Makefile', value: 'makefile' },
  { label: 'Markdown', value: 'markdown' },
  { label: 'PHP', value: 'php' },
  { label: 'Python', value: 'python' },
  { label: 'R', value: 'r' },
  { label: 'Ruby', value: 'ruby' },
  { label: 'Rust', value: 'rust' },
  { label: 'SCSS', value: 'scss' },
  { label: 'Shell session', value: 'shell' },
  { label: 'SQL', value: 'sql' },
  { label: 'Swift', value: 'swift' },
  { label: 'TypeScript', value: 'typescript' },
  { label: 'YAML', value: 'yaml' },
]
