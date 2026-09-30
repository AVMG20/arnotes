// Global search (`GET /api/search`, docs/API.md → "Search"): types + pure helpers used by the
// command palette (CommandPalette.vue) and the Notes page. Highlights arrive as segments and are
// rendered as <mark> by Vue — never as HTML.
import { api } from '@/lib/api'

export type SearchType = 'task' | 'note' | 'comment' | 'project'
export type SearchScope = 'all' | SearchType
export interface Segment { text: string; match: boolean }
export interface SearchHit {
  type: SearchType
  id: number
  task_id?: number
  project_id?: number
  note_id?: number
  key?: string
  title: string
  title_segments: Segment[]
  snippet_segments: Segment[]
  tags?: string[]
  author?: string
  updated_at: string
  score: number
  typos: number
}
export interface SearchResponse { hits: SearchHit[]; total: number; counts: Partial<Record<SearchType, number>>; took_ms: number }
export interface SearchRequest { q: string; scope?: SearchScope; projectId?: number | null; tags?: string[]; exact?: boolean; limit?: number }

export const GROUP_LABELS: Record<SearchType, string> = { task: 'Tasks', note: 'Notes', comment: 'Comments', project: 'Projects' }

/** Query string for `/api/search` (empty parts omitted). */
export function searchQueryString(r: SearchRequest): string {
  const p = new URLSearchParams()
  if (r.q.trim()) p.set('q', r.q.trim())
  if (r.scope && r.scope !== 'all') p.set('types', r.scope)
  if (r.projectId != null) p.set('project_id', String(r.projectId))
  if (r.tags?.length) p.set('tags', r.tags.join(','))
  if (r.exact) p.set('fuzzy', 'off')
  if (r.limit) p.set('limit', String(r.limit))
  return p.toString()
}

/** Runs a search; pass an AbortSignal so stale requests are cancelled while typing. */
export function runSearch(r: SearchRequest, signal?: AbortSignal) {
  return api<SearchResponse>(`/search?${searchQueryString(r)}`, { signal })
}

/** True when there is something to search for (text or tag filters). */
export const hasSearchInput = (q: string, tags: string[]) => q.trim().length > 0 || tags.length > 0

export interface HitGroup { type: SearchType; label: string; hits: SearchHit[] }

/** Groups hits by type; groups are ordered by their best hit (the server ranks globally). */
export function groupHits(hits: SearchHit[]): HitGroup[] {
  const groups = new Map<SearchType, HitGroup>()
  for (const h of hits) {
    let g = groups.get(h.type)
    if (!g) { g = { type: h.type, label: GROUP_LABELS[h.type], hits: [] }; groups.set(h.type, g) }
    g.hits.push(h)
  }
  return [...groups.values()]
}

const TAG_TOKEN = /(^|\s)#([\p{L}\p{N}_][\p{L}\p{N}_\-/]*?)[-/]*(?=\s)/gu

/**
 * Moves finished `#tag` tokens (followed by whitespace) out of the typed text into chips.
 * The token still being typed at the end stays in the text (it drives autocomplete).
 */
export function extractTagChips(input: string, chips: string[]): { text: string; chips: string[] } {
  const next = [...chips]
  const text = input.replace(TAG_TOKEN, (_m, lead: string, tag: string) => {
    const t = tag.toLowerCase()
    if (t && !next.includes(t)) next.push(t)
    return lead
  })
  return { text: text.replace(/\s{2,}/g, ' ').replace(/^\s+/, ''), chips: next }
}

/** The `#par` being typed at the end of the input (lowercase, without `#`), or null. */
export function trailingTag(input: string): string | null {
  const m = /(?:^|\s)#([\p{L}\p{N}_\-/]*)$/u.exec(input)
  return m ? m[1].toLowerCase() : null
}

/** Tags completing `partial` (prefix first, then containing), excluding chips already set. */
export function suggestTags(partial: string, known: string[], exclude: string[] = [], max = 8): string[] {
  const p = partial.toLowerCase()
  const pool = known.filter(t => !exclude.includes(t))
  const starts = pool.filter(t => t.startsWith(p))
  const contains = p ? pool.filter(t => !t.startsWith(p) && t.includes(p)) : []
  return [...starts, ...contains].slice(0, max)
}

/** Removes the trailing `#par` from the input (after it became a chip). */
export const dropTrailingTag = (input: string) => input.replace(/(^|\s)#[\p{L}\p{N}_\-/]*$/u, '$1').replace(/\s+$/, input.trim() ? ' ' : '')

/** Plain text of segments; `\u0001…\u0002` marks matches (legacy FTS snippet format). */
export const segmentsToMarked = (segments: Segment[]) => segments.map(s => (s.match ? `\u0001${s.text}\u0002` : s.text)).join('')

/** Whether any segment is a match (a snippet without matches is only context). */
export const hasMatch = (segments: Segment[]) => segments.some(s => s.match)
