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
