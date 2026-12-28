/** Home "Jump back in": the last opened tasks (ids, newest first), kept in localStorage. */
export const RECENT_KEY = 'arnotes-recent-tasks'
export const RECENT_MAX = 6

/** Moves `id` to the front, dropping duplicates and anything past `max`. */
export function pushRecent(list: readonly number[], id: number, max = RECENT_MAX): number[] {
  return [id, ...list.filter(x => x !== id)].slice(0, max)
}

/** Parses the stored value; anything malformed becomes an empty list. */
export function parseRecent(raw: string | null, max = RECENT_MAX): number[] {
  if (!raw) return []
  try {
    const value: unknown = JSON.parse(raw)
    if (!Array.isArray(value)) return []
    return [...new Set(value.filter((x): x is number => Number.isInteger(x) && x > 0))].slice(0, max)
  } catch { return [] }
}

/** The `n` most recently updated tasks, newest first (one pass: sorting thousands on every live update adds up). */
export function latestTasks<T extends { updated_at: string }>(tasks: readonly T[], n: number): T[] {
  const top: T[] = []
  for (const t of tasks) {
    if (top.length === n && t.updated_at <= top[n - 1].updated_at) continue
    let i = top.length
    while (i > 0 && t.updated_at > top[i - 1].updated_at) i--
    top.splice(i, 0, t)
    if (top.length > n) top.pop()
  }
  return top
}
