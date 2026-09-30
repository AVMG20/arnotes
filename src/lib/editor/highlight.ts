// Syntax highlighting for code blocks (full preset + read-only views). The lowlight instance starts
// empty and the ~35 common grammars load on first use, so task panels never pay for them.
import { createLowlight } from 'lowlight'

export const lowlight = createLowlight()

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
