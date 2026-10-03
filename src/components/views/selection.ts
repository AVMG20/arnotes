import { onMounted, onUnmounted, ref, watch } from 'vue'
import { activeProjectId, onTaskIdSwap } from '@/stores/workspace'

/**
 * Multi-select state shared by ListView and TableView (hover checkboxes, shift/ctrl-click,
 * the floating bulk action bar). One module-level Set so both views stay in sync and the
 * bar can be mounted from either.
 */
export const selectedIds = ref(new Set<number>())
const anchorId = ref<number | null>(null)

export function isSelected(id: number) {
  return selectedIds.value.has(id)
}
export function clearSelection() {
  if (!selectedIds.value.size) return
  selectedIds.value = new Set()
  anchorId.value = null
}
export function toggleOne(id: number) {
  const next = new Set(selectedIds.value)
  next.has(id) ? next.delete(id) : next.add(id)
  selectedIds.value = next
  anchorId.value = id
}
export function selectAllVisible(visibleIds: number[]) {
  selectedIds.value = new Set(visibleIds)
  anchorId.value = visibleIds[visibleIds.length - 1] ?? null
}

/** Checkbox / row click: shift = range from last anchor, otherwise toggle (ctrl/cmd is equivalent — there is no "replace selection" click). */
export function handleSelectClick(e: MouseEvent, id: number, visibleIds: number[]) {
  if (e.shiftKey && anchorId.value != null) {
    const a = visibleIds.indexOf(anchorId.value)
    const b = visibleIds.indexOf(id)
    if (a !== -1 && b !== -1) {
      const [lo, hi] = a < b ? [a, b] : [b, a]
      const next = new Set(selectedIds.value)
      for (const vid of visibleIds.slice(lo, hi + 1)) next.add(vid)
      selectedIds.value = next
      return
    }
  }
  toggleOne(id)
}

// Selection is per-project: navigating away drops it rather than carrying stale ids.
watch(activeProjectId, clearSelection)
// A selected placeholder (optimistic create) stays selected as the server task.
onTaskIdSwap((tempId, realId) => {
  if (anchorId.value === tempId) anchorId.value = realId
  if (!selectedIds.value.has(tempId)) return
  const next = new Set(selectedIds.value)
  next.delete(tempId); next.add(realId)
  selectedIds.value = next
})

/** Ctrl/Cmd+A selects all visible rows, Esc clears — wired by both List and Table views. */
export function useSelectAllShortcut(visibleIds: () => number[]) {
  function onKeydown(e: KeyboardEvent) {
    const active = document.activeElement as HTMLElement | null
    if (active && (['INPUT', 'TEXTAREA', 'SELECT'].includes(active.tagName) || active.isContentEditable)) return
    if (document.querySelector('[role=dialog]')) return
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'a') {
      e.preventDefault()
      selectAllVisible(visibleIds())
    } else if (e.key === 'Escape' && selectedIds.value.size) {
      clearSelection()
    }
  }
  onMounted(() => window.addEventListener('keydown', onKeydown))
  onUnmounted(() => window.removeEventListener('keydown', onKeydown))
}
