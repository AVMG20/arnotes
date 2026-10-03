import { assigneePeople, data, filters, me } from '@/stores/workspace'
import type { TokenKind } from './filterSyntax'

export { TRIGGERS, stripTokens, tokenAt, type TokenKind } from './filterSyntax'

/**
 * `@person` / `#label` shortcuts for filtering: the Filter menu scopes its list by the prefix,
 * the "Filter tasks…" box autocompletes the token under the caret and turns it into a filter.
 */
export type FilterOption = { kind: TokenKind; id: number | null; name: string; color?: string }

/** Matches for `query`, best first: whole-name prefix, then word prefix, then anywhere. */
export function filterOptions(kind: TokenKind, query: string): FilterOption[] {
  const q = query.trim().toLowerCase()
  const all: FilterOption[] = kind === 'assignee'
    ? [
        ...(me.value ? [{ kind, id: me.value.id, name: 'Me' }] : []),
        { kind, id: null, name: 'No assignee' },
        ...assigneePeople.value.filter(m => m.role !== 'Client').map(m => ({ kind, id: m.id as number | null, name: m.name })),
      ]
    : data.value.labels.map(l => ({ kind, id: l.id as number | null, name: l.name, color: l.color }))
  if (!q) return all
  const rank = (name: string) => {
    const n = name.toLowerCase()
    if (n.startsWith(q)) return 0
    if (n.split(/[\s-_]+/).some(w => w.startsWith(q))) return 1
    return n.includes(q) ? 2 : -1
  }
  return all.map(o => ({ o, r: rank(o.name) })).filter(x => x.r >= 0).sort((a, b) => a.r - b.r).map(x => x.o)
}

export function isOptionActive(o: FilterOption) {
  return o.kind === 'assignee' ? filters.assignees.includes(o.id) : o.id != null && filters.labels.includes(o.id)
}
export function toggleOption(o: FilterOption) {
  if (o.kind === 'assignee') filters.assignees = toggle(filters.assignees, o.id)
  else if (o.id != null) filters.labels = toggle(filters.labels, o.id)
}
function toggle<T>(arr: T[], value: T): T[] { return arr.includes(value) ? arr.filter(v => v !== value) : [...arr, value] }
