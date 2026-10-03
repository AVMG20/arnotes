import type { Field, Project } from '@/lib/types'

/** Built-in task properties in their default order. Keys match the Table view's built-in columns. */
export const BUILTIN_PROPERTIES = [
  { key: 'status', label: 'Status' },
  { key: 'priority', label: 'Priority' },
  { key: 'assignee', label: 'Assignee' },
  { key: 'labels', label: 'Labels' },
  { key: 'start_date', label: 'Start date' },
  { key: 'due_date', label: 'Due date' },
  { key: 'estimate', label: 'Estimate' },
  { key: 'cycle', label: 'Cycle' },
] as const

export type BuiltinPropertyKey = (typeof BUILTIN_PROPERTIES)[number]['key']

export type PropertyEntry =
  | { key: BuiltinPropertyKey; kind: 'builtin'; label: string }
  | { key: string; kind: 'field'; label: string; field: Field }

export const fieldPropertyKey = (f: Pick<Field, 'id'>) => `field:${f.id}`

/**
 * All properties of a project in display order: the saved `property_order` first (unknown keys and
 * duplicates dropped), then anything missing (new custom fields, built-ins) in default order —
 * built-ins, then custom fields in their own position order (`fields` is expected sorted).
 */
export function orderedProperties(project: Pick<Project, 'property_order'> | null | undefined, fields: Field[]): PropertyEntry[] {
  const all = new Map<string, PropertyEntry>()
  for (const b of BUILTIN_PROPERTIES) all.set(b.key, { key: b.key, kind: 'builtin', label: b.label })
  for (const f of fields) all.set(fieldPropertyKey(f), { key: fieldPropertyKey(f), kind: 'field', label: f.name, field: f })
  const result: PropertyEntry[] = []
  const placed = new Set<string>()
  for (const key of project?.property_order ?? []) {
    const entry = all.get(key)
    if (!entry || placed.has(key)) continue
    placed.add(key)
    result.push(entry)
  }
  for (const [key, entry] of all) if (!placed.has(key)) result.push(entry)
  return result
}

/**
 * Puts a reordered subset (`visible`) back into the `full` order: each slot held by a visible key
 * takes the next one from `visible`, the rest (e.g. Cycle/Estimate while switched off) stay put.
 */
export function mergeVisibleOrder(full: string[], visible: string[]): string[] {
  const shown = new Set(visible)
  let i = 0
  return full.map(k => (shown.has(k) ? visible[i++] : k))
}

/** Moves `key` by `dir` places, returning the new key order (unchanged at the ends). */
export function moveKey(keys: string[], key: string, dir: -1 | 1): string[] {
  const from = keys.indexOf(key)
  const to = from + dir
  if (from < 0 || to < 0 || to >= keys.length) return keys
  return moveKeyTo(keys, key, keys[to], dir === 1)
}

/** Moves `key` next to `target` (after it when `after`), returning the new key order. */
export function moveKeyTo(keys: string[], key: string, target: string, after: boolean): string[] {
  if (key === target) return keys
  const rest = keys.filter(k => k !== key)
  const at = rest.indexOf(target)
  if (at < 0 || !keys.includes(key)) return keys
  rest.splice(after ? at + 1 : at, 0, key)
  return rest
}
