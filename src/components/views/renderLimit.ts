import { reactive, watch } from 'vue'
import { createdHere } from '@/stores/workspace'

/** Tasks rendered per group before a "Show more" button (big projects render hundreds of cards otherwise). */
export const RENDER_PAGE = 20

/**
 * Per-group render caps for the task views. Filtering/search run on the full task list first, so a
 * match is always found — only the rendering is capped. Limits reset whenever `resetOn` changes
 * (filters, project), so a new search starts at the first page again.
 * Tasks I created in this session stay visible past the cap (appended after the first page), so a
 * task added at the end of a long column doesn't vanish behind "Show more".
 */
export function useRenderLimit(resetOn: () => unknown) {
  const limits = reactive(new Map<string, number>())
  /** Extra (pinned) items shown per group in the last render, so `hidden` doesn't count them. */
  const pinned = new Map<string, number>()
  const limitOf = (key: string) => limits.get(key) ?? RENDER_PAGE
  function visible<T>(key: string, items: T[]): T[] {
    const limit = limitOf(key)
    if (items.length <= limit) { pinned.delete(key); return items }
    const created = createdHere.value
    const extra = created.size ? items.slice(limit).filter(t => created.has((t as { id?: number }).id ?? NaN)) : []
    pinned.set(key, extra.length)
    return extra.length ? [...items.slice(0, limit), ...extra] : items.slice(0, limit)
  }
  const hidden = (key: string, total: number) => Math.max(0, total - limitOf(key) - (pinned.get(key) ?? 0))
  const more = (key: string) => { limits.set(key, limitOf(key) + RENDER_PAGE) }
  watch(resetOn, () => limits.clear())
  return { visible, hidden, more }
}
