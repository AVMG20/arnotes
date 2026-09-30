// Export notes as Markdown files. The text comes from the editor's own serializer
// (`docToMarkdown`); this file only decides file names, folders and the small wrapper around a note.
import { parseStored, type JSONNode } from './editor/content'
import { docToMarkdown } from './editor/markdown'
import type { NoteVisibility } from './types'
import type { ZipEntry } from './zip'

export interface ExportableNote {
  id: number
  title: string
  content: string
  visibility: NoteVisibility
  project_id: number | null
  /** Server timestamp (UTC `YYYY-MM-DD HH:MM:SS` or ISO); becomes the file's modified time. */
  updated_at: string
}

/** Lower-case, accents removed, anything but letters/digits collapsed to `-`; never empty. */
export function slugify(text: string, max = 60): string {
  const slug = text.normalize('NFKD').replace(/\p{M}+/gu, '').toLowerCase()
    .replace(/[^\p{L}\p{N}]+/gu, '-').replace(/^-+|-+$/g, '')
    .slice(0, max).replace(/-+$/g, '')
  // Windows device names (CON, NUL, COM1…) cannot be file or folder names there.
  return /^(con|prn|aux|nul|com[1-9]|lpt[1-9])$/.test(slug) ? `${slug}-note` : slug || 'untitled'
}

/** `base.ext`, or `base-2.ext`, `base-3.ext`… when that path (compared case-insensitively) is taken; records the result in `used`. */
export function uniquePath(used: Set<string>, dir: string, base: string, ext = 'md'): string {
  const prefix = dir ? `${dir}/` : ''
  let path = `${prefix}${base}.${ext}`
  for (let n = 2; used.has(path.toLowerCase()); n++) path = `${prefix}${base}-${n}.${ext}`
  used.add(path.toLowerCase())
  return path
}

/** Site-relative URLs (`/api/...`) of images, files and links made absolute, so the Markdown still works outside the app. */
export function absolutizeUrls(node: JSONNode, origin: string): JSONNode {
  const fix = (url: unknown) => (typeof url === 'string' && /^\/(?!\/)/.test(url) ? origin + url : url)
  const walk = (n: JSONNode): JSONNode => {
    const out: JSONNode = { ...n }
    if ((n.type === 'image' || n.type === 'fileAttachment') && n.attrs) out.attrs = { ...n.attrs, src: fix(n.attrs.src) }
    if (n.marks) out.marks = n.marks.map(m => (m.type === 'link' && m.attrs ? { ...m, attrs: { ...m.attrs, href: fix(m.attrs.href) } } : m))
    if (n.content) out.content = n.content.map(walk)
    return out
  }
  return walk(node)
}

/**
 * One note as a Markdown document: `# Title`, a blank line, the body. `#tags` are plain text in the
 * body already, so they are kept as they are. Images and files stay links to where they live.
 */
export function noteMarkdown(note: Pick<ExportableNote, 'title' | 'content'>, options: { origin?: string } = {}): string {
  const title = note.title.replace(/\s+/g, ' ').trim() || 'Untitled'
  const stored = parseStored(note.content)
  let body = ''
  if (stored && 'legacy' in stored) body = stored.legacy.trim()
  else if (stored) body = docToMarkdown(options.origin ? absolutizeUrls(stored.doc, options.origin) : stored.doc)
  return `# ${title}\n\n${body}${body ? '\n' : ''}`
}

/** `<slug>.md` for a single note download. */
export const noteFileName = (title: string) => `${slugify(title)}.md`

/**
 * Files of a bulk export: one `.md` per note, in `private/`, `workspace/` or `projects/<project>/`,
 * names made unique per folder (`plan.md`, `plan-2.md`).
 */
export function buildExportFiles(
  notes: ExportableNote[],
  options: { projectName?: (id: number) => string | undefined; origin?: string } = {},
): ZipEntry[] {
  const used = new Set<string>()
  return notes.map(note => {
    const folder = note.visibility === 'project'
      ? `projects/${slugify(options.projectName?.(note.project_id ?? -1) ?? 'project')}`
      : note.visibility
    return {
      name: uniquePath(used, folder, slugify(note.title)),
      data: noteMarkdown(note, options),
      date: serverDate(note.updated_at),
    }
  })
}

function serverDate(value: string): Date | undefined {
  const date = new Date(value.includes('T') ? value : `${value.replace(' ', 'T')}Z`)
  return Number.isNaN(date.getTime()) ? undefined : date
}

/** Runs `task` over `items` with at most `limit` in flight; results keep the input order. */
export async function mapLimit<T, R>(items: T[], limit: number, task: (item: T, index: number) => Promise<R>): Promise<R[]> {
  const results = new Array<R>(items.length)
  let next = 0
  const worker = async () => {
    while (next < items.length) {
      const i = next++
      results[i] = await task(items[i], i)
    }
  }
  await Promise.all(Array.from({ length: Math.min(limit, items.length) }, worker))
  return results
}

/** Saves `data` as a file through a temporary link (works for any browser, no library). */
export function downloadFile(name: string, data: BlobPart, type: string) {
  const url = URL.createObjectURL(new Blob([data], { type }))
  const a = document.createElement('a')
  a.href = url
  a.download = name
  a.rel = 'noopener'
  document.body.appendChild(a)
  a.click()
  a.remove()
  setTimeout(() => URL.revokeObjectURL(url), 10_000)
}
