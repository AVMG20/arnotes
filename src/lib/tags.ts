// `#tag` helpers for Notes (search, tag panel, chips). Contract: docs/NOTES_SPEC.md §1.
//
// A `#tag` typed into search is rarely finished: `#sani` is meant to find everything under
// `#sanitairkamer` without pressing Tab first, so a token stands for every tag it could still
// become — a requirement met by any one of them. Several tokens still narrow: each must be met.
// Nested tags (`#work/client`) are plain tags with a slash; an exact `#work` also covers its
// children, so clicking a parent in the tag tree filters the whole branch.

// The tag grammar itself (regex, extraction) lives in `lib/editor/tags.ts`, shared with the editor.
import { extractTags, TAG_CHAR, TAG_WORD } from './editor/tags'

/** Unique lowercase tags in plain text, in order of appearance (trailing slashes/dashes trimmed). */
export { extractTags }

/** One `#token` from the query: a tag, or the set of tags it could complete to. */
export type TagRequirement = string | string[]

/**
 * The tags a token stands for. An exact tag is itself plus its nested children; a partial is its
 * completions. No completion → the token as typed, so the filter finds nothing rather than
 * quietly matching everything.
 */
export function expandTagToken(token: string, knownTags: string[]): TagRequirement {
  const needle = token.toLowerCase().replace(/^#/, '')
  if (knownTags.includes(needle)) {
    const children = knownTags.filter(tag => tag.startsWith(`${needle}/`))
    return children.length ? [needle, ...children] : needle
  }
  const matches = knownTags.filter(tag => tag.startsWith(needle))
  return matches.length ? matches : needle
}

/** True when every requirement is met by at least one of `tags`. */
export function matchesTagRequirements(tags: string[], requirements: TagRequirement[]): boolean {
  if (!requirements.length) return true
  const owned = new Set(tags.map(tag => tag.toLowerCase()))
  return requirements.every(r => (typeof r === 'string' ? owned.has(r) : r.some(tag => owned.has(tag))))
}

export interface ParsedQuery {
  /** `#tokens` without the hash, lowercase, in order. */
  tags: string[]
  /** `@project` tokens without the `@`, lowercase, in order. */
  projects: string[]
  /** Everything that isn't a tag or project token, whitespace-normalised. */
  text: string
  /** The `#par` being typed at the very end (drives autocomplete), or null. */
  trailing: string | null
  /** The `@par` being typed at the very end (drives project autocomplete), or null. */
  trailingProject: string | null
}

/** A `#par` (possibly just `#`) at the very end of the query. */
const TRAILING_TOKEN = new RegExp(`(^|\\s)#(${TAG_CHAR}*)$`, 'u')
/** An `@par` (possibly just `@`) at the very end of the query; project tokens are tag-like slugs. */
const TRAILING_PROJECT = /(^|\s)@([\p{L}\p{N}_-]*)$/u

/** Splits `"#tag1 @project free text"` into tag tokens, project tokens and free text. */
export function parseQuery(query: string): ParsedQuery {
  const tokens = query.split(/\s+/).filter(Boolean)
  const tokensOf = (sigil: string) => tokens.filter(t => t.startsWith(sigil) && t.length > 1).map(t => t.slice(1).toLowerCase())
  const text = tokens.filter(t => !t.startsWith('#') && !t.startsWith('@')).join(' ')
  const trailing = TRAILING_TOKEN.exec(query)
  const trailingProject = TRAILING_PROJECT.exec(query)
  return {
    tags: tokensOf('#'), projects: tokensOf('@'), text,
    trailing: trailing ? trailing[2].toLowerCase() : null,
    trailingProject: trailingProject ? trailingProject[2].toLowerCase() : null,
  }
}

/** Adds `#tag` to the query, or removes it when present (tag panel clicks). */
export function toggleTagInQuery(query: string, tag: string): string {
  const tokens = query.split(/\s+/).filter(Boolean)
  const lower = tag.toLowerCase()
  const has = tokens.some(t => t.toLowerCase() === `#${lower}`)
  const next = has ? tokens.filter(t => t.toLowerCase() !== `#${lower}`) : [...tokens.filter(t => t !== '#'), `#${lower}`]
  // Keep tag tokens first, free text after — reads like the tag panel selection.
  const tagTokens = next.filter(t => t.startsWith('#'))
  const words = next.filter(t => !t.startsWith('#'))
  const result = [...tagTokens, ...words].join(' ')
  // Trailing space after a tags-only query so typing continues as free text.
  return result && !words.length ? `${result} ` : result
}

/** Replaces the trailing `#par` with a completed `#tag ` (autocomplete / Tab). */
export function completeTrailingTag(query: string, tag: string): string {
  return query.replace(TRAILING_TOKEN, `$1#${tag} `)
}

/** Replaces the trailing `@par` with a completed `@project ` (autocomplete / Tab). */
export function completeTrailingProject(query: string, token: string): string {
  return query.replace(TRAILING_PROJECT, `$1@${token} `)
}

/** Every free-text word must appear in the haystack (case-insensitive). */
export function matchesText(haystack: string, text: string): boolean {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean)
  if (!words.length) return true
  const h = haystack.toLowerCase()
  return words.every(w => h.includes(w))
}

// ---------- colours ----------
/** Deterministic per-tag colour (same tag looks the same everywhere); readable on light and dark. */
const TAG_COLORS = ['#f97316', '#eab308', '#22c55e', '#14b8a6', '#06b6d4', '#3b82f6', '#8b5cf6', '#d946ef', '#ec4899', '#ef4444', '#84cc16', '#6366f1']
export function tagColor(tag: string): string {
  // Nested tags share their root's colour so a branch reads as one family.
  const root = tag.toLowerCase().split('/')[0]
  let hash = 0
  for (let i = 0; i < root.length; i++) hash = (hash * 31 + root.charCodeAt(i)) | 0
  return TAG_COLORS[Math.abs(hash) % TAG_COLORS.length]
}
/** Inline style for a tag chip (Tailwind can't compile runtime colours). */
export function tagChipStyle(tag: string, active = false) {
  const c = tagColor(tag)
  return {
    color: c,
    backgroundColor: `color-mix(in oklab, ${c} ${active ? 26 : 13}%, transparent)`,
    boxShadow: active ? `inset 0 0 0 1px color-mix(in oklab, ${c} 55%, transparent)` : undefined,
  }
}

// ---------- tree ----------
export interface TagNode {
  /** Full tag (`work/client`). */
  tag: string
  /** Last segment (`client`). */
  name: string
  /** Notes carrying exactly this tag. */
  own: number
  /** Notes carrying this tag or any descendant (a note counts once). */
  total: number
  depth: number
  children: TagNode[]
}

/**
 * Builds the nested tag tree from per-note tag lists. Parents that only exist implicitly
 * (`#a/b` without `#a`) still appear. Siblings sort by total desc, then name.
 */
export function buildTagTree(noteTags: string[][]): TagNode[] {
  const nodes = new Map<string, TagNode>()
  const ensure = (tag: string): TagNode => {
    let node = nodes.get(tag)
    if (!node) {
      const parts = tag.split('/')
      node = { tag, name: parts[parts.length - 1], own: 0, total: 0, depth: parts.length - 1, children: [] }
      nodes.set(tag, node)
    }
    return node
  }
  for (const tags of noteTags) {
    const counted = new Set<string>()
    for (const raw of tags) {
      const tag = raw.toLowerCase()
      const parts = tag.split('/').filter(Boolean)
      if (!parts.length) continue
      ensure(parts.join('/')).own++
      for (let i = 1; i <= parts.length; i++) {
        const path = parts.slice(0, i).join('/')
        const node = ensure(path)
        if (!counted.has(path)) { counted.add(path); node.total++ }
      }
    }
  }
  const roots: TagNode[] = []
  for (const node of nodes.values()) {
    const i = node.tag.lastIndexOf('/')
    if (i === -1) roots.push(node)
    else ensure(node.tag.slice(0, i)).children.push(node)
  }
  const sort = (list: TagNode[]) => {
    list.sort((a, b) => b.total - a.total || a.name.localeCompare(b.name))
    for (const n of list) sort(n.children)
    return list
  }
  return sort(roots)
}

/** Depth-first flattening; collapsed nodes hide their children. */
export function flattenTagTree(nodes: TagNode[], collapsed: Set<string> = new Set()): TagNode[] {
  const out: TagNode[] = []
  const walk = (list: TagNode[]) => { for (const n of list) { out.push(n); if (!collapsed.has(n.tag)) walk(n.children) } }
  walk(nodes)
  return out
}

/** Splits server FTS snippets (`\u0001match\u0002`) into highlighted parts. */
export function snippetParts(snippet: string): { text: string; hit: boolean }[] {
  const parts: { text: string; hit: boolean }[] = []
  const re = /\u0001([\s\S]*?)\u0002/g
  let last = 0
  for (let m = re.exec(snippet); m; m = re.exec(snippet)) {
    if (m.index > last) parts.push({ text: snippet.slice(last, m.index), hit: false })
    parts.push({ text: m[1], hit: true })
    last = m.index + m[0].length
  }
  if (last < snippet.length) parts.push({ text: snippet.slice(last).replace(/[\u0001\u0002]/g, ''), hit: false })
  return parts
}

// ---------- content ----------
type DocNode = { type: string; text?: string; content?: DocNode[]; marks?: unknown[]; attrs?: Record<string, unknown> }
const textOf = (n: DocNode): string => n.text ?? (n.content ?? []).map(textOf).join('')

/**
 * Appends `#tag` to a note's TipTap JSON string: onto a trailing tags-only paragraph when there
 * is one (so suggested tags gather on one line), else as a new paragraph. Legacy plain text is
 * converted to paragraphs first. Already-present tags are left alone.
 */
export function appendTagToContent(content: string, tag: string): string {
  const clean = tag.toLowerCase().replace(/^#/, '')
  let doc: DocNode
  try {
    const parsed = content ? JSON.parse(content) : null
    doc = parsed?.type === 'doc' ? parsed : { type: 'doc', content: [] }
  } catch {
    doc = { type: 'doc', content: content.split('\n').map(line => ({ type: 'paragraph', content: line ? [{ type: 'text', text: line }] : [] })) }
  }
  const blocks = doc.content ?? []
  if (extractTags(blocks.map(textOf).join('\n')).includes(clean)) return JSON.stringify(doc)
  const last = blocks[blocks.length - 1]
  const lastText = last?.type === 'paragraph' ? textOf(last).trim() : ''
  const tagsOnly = !!lastText && lastText.split(/\s+/).every(w => TAG_WORD.test(w))
  if (last && tagsOnly) last.content = [...(last.content ?? []), { type: 'text', text: ` #${clean}` }]
  else blocks.push({ type: 'paragraph', content: [{ type: 'text', text: `#${clean}` }] })
  return JSON.stringify({ ...doc, content: blocks })
}

/** A project name as a tag: `Website refresh` → `website-refresh` (null when nothing tag-like is left). */
export function projectTag(name: string): string | null {
  const slug = name.toLowerCase().normalize('NFC').replace(/[^\p{L}\p{N}_]+/gu, '-').replace(/^-+|-+$/g, '').slice(0, 63).replace(/-+$/, '')
  return slug && TAG_WORD.test(`#${slug}`) ? slug : null
}

type ProjectLike = { name: string; identifier: string }
/** A project's `@token` in search: its name as a tag (`@website-refresh`), else its identifier. */
export const projectToken = (p: ProjectLike) => projectTag(p.name) ?? p.identifier.toLowerCase()

/**
 * The projects an `@token` stands for — like a `#tag` token, a prefix: `@sani` is every project
 * whose token or identifier starts with `sani`.
 */
export function matchProjects<P extends ProjectLike>(token: string, projects: P[]): P[] {
  const needle = token.toLowerCase().replace(/^@/, '')
  return projects.filter(p => projectToken(p).startsWith(needle) || p.identifier.toLowerCase().startsWith(needle))
}
