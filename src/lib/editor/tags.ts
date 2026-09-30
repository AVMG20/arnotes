// `#tags` are plain text in the document; this module is the one place that knows what a tag is.
// The regex is shared with the server (docs/NOTES_SPEC.md §1): a tag starts after start-of-text or a
// character that is not a letter/digit/_/`/`/`#`/`&` (so URLs' `/#anchor`, `&#39;` and `a#b` are not tags).
export const TAG_SOURCE = String.raw`(^|[^\p{L}\p{N}_/#&])#([\p{L}\p{N}_][\p{L}\p{N}_\-/]{0,62})`

export interface TagMatch {
  /** Lowercased tag without `#`. */
  tag: string
  /** Index of the `#`. */
  from: number
  /** Index just after the tag. */
  to: number
}

/** Every tag occurrence in a string (U+FFFC can stand in for non-text inline nodes). */
export function findTags(text: string): TagMatch[] {
  const out: TagMatch[] = []
  const re = new RegExp(TAG_SOURCE, 'giu')
  for (const match of text.matchAll(re)) {
    // Trailing `/` and `-` are punctuation, not part of the tag (same as the server).
    const body = match[2].replace(/[/-]+$/, '')
    if (!body) continue
    const from = (match.index ?? 0) + match[1].length
    out.push({ tag: body.toLowerCase(), from, to: from + 1 + body.length })
  }
  return out
}

/** Unique lowercase tags in order of first appearance. */
export function extractTags(text: string): string[] {
  return [...new Set(findTags(text).map(m => m.tag))]
}

/**
 * The tag being typed at the end of `before` (the text of the current block up to the caret):
 * `{query, offset}` where offset is the index of the `#`. Needs at least one tag character, so a bare
 * `#` (Markdown heading shortcut) never opens the autocomplete.
 */
export function tagQueryAt(before: string): { query: string; offset: number } | null {
  const match = new RegExp(`(?:${TAG_SOURCE})$`, 'iu').exec(before)
  if (!match) return null
  const offset = match.index + match[1].length
  return { query: match[2], offset }
}

/** Autocomplete candidates: prefix matches first, then substring matches. */
export function rankTags(tags: string[], query: string, limit = 8): string[] {
  const q = query.toLowerCase()
  const unique = [...new Set(tags.map(t => t.toLowerCase().replace(/^#/, '')))]
  const prefix = unique.filter(t => t.startsWith(q))
  const inner = unique.filter(t => !t.startsWith(q) && t.includes(q))
  return [...prefix, ...inner].slice(0, limit)
}
