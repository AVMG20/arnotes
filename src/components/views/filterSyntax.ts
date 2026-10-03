/** `@person` / `#label` filter syntax: pure text helpers (no store), see filterTokens.ts. */
export type TokenKind = 'assignee' | 'label'
export const TRIGGERS: Record<string, TokenKind> = { '@': 'assignee', '#': 'label' }

/** The `@…`/`#…` word the caret is in (it must start the text or follow a space). */
export function tokenAt(text: string, caret: number): { kind: TokenKind; query: string; start: number; end: number } | null {
  const start = Math.max(text.lastIndexOf(' ', caret - 1) + 1, 0)
  const kind = TRIGGERS[text[start]]
  if (!kind || caret <= start) return null
  const space = text.indexOf(' ', start)
  const end = space === -1 ? text.length : space
  if (caret > end) return null
  return { kind, query: text.slice(start + 1, end), start, end }
}

/** Text search without any `@…`/`#…` words: those are filter syntax, not title text. */
export function stripTokens(text: string) {
  return text.split(' ').filter(w => !TRIGGERS[w[0]]).join(' ').trim()
}
