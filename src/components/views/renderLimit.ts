import { reactive, watch } from 'vue'

/** Tasks rendered per group before a "Show more" button (big projects render hundreds of cards otherwise). */
export const RENDER_PAGE = 20

/**
 * Per-group render caps for the task views. Filtering/search run on the full task list first, so a
 * match is always found — only the rendering is capped. Limits reset whenever `resetOn` changes
 * (filters, project), so a new search starts at the first page again.
 */
export function useRenderLimit(resetOn: () => unknown) {
  const limits = reactive(new Map<string, number>())
  const limitOf = (key: string) => limits.get(key) ?? RENDER_PAGE
  function visible<T>(key: string, items: T[]): T[] {
    const limit = limitOf(key)
    return items.length > limit ? items.slice(0, limit) : items
  }
  const hidden = (key: string, total: number) => Math.max(0, total - limitOf(key))
  const more = (key: string) => { limits.set(key, limitOf(key) + RENDER_PAGE) }
  watch(resetOn, () => limits.clear())
  return { visible, hidden, more }
}
