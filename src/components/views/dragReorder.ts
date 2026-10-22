import { ref } from 'vue'
import { between } from '@/lib/meta'
import type { Task, TaskPatch } from '@/lib/types'
import { canEdit, updateTask } from '@/stores/workspace'
import { groupPatch, type TaskGroup } from './grouping'

/**
 * HTML5 drag-reorder logic for ListView rows (BoardView cards use the pointer-driven `boardDrag.ts`).
 * A `TaskGroup`'s own tasks array (already in position order) is the source of truth for
 * neighbour lookup; dropping into a different group also applies that group's defining property.
 */
export function useDragReorder() {
  const dragTask = ref<Task | null>(null)
  const dropHint = ref<{ groupId: string; beforeId: number | null } | null>(null)

  function onDragStart(e: DragEvent, task: Task) {
    if (!canEdit.value) { e.preventDefault(); return }
    dragTask.value = task
    if (e.dataTransfer) {
      e.dataTransfer.effectAllowed = 'move'
      e.dataTransfer.setData('text/plain', String(task.id))
      // Dragged by a handle (ListView grip): the ghost image is the whole row, not the handle.
      const handle = e.currentTarget as HTMLElement
      const row = handle.closest('[data-drag-row]')
      if (row && row !== handle) e.dataTransfer.setDragImage(row, 12, 18)
    }
  }
  function onItemDragOver(e: DragEvent, group: TaskGroup, task: Task) {
    if (!dragTask.value) return
    e.preventDefault()
    e.stopPropagation()
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect()
    const before = e.clientY - rect.top < rect.height / 2
    const idx = group.tasks.indexOf(task)
    dropHint.value = { groupId: group.id, beforeId: before ? task.id : (group.tasks[idx + 1]?.id ?? null) }
  }
  function onGroupDragOver(e: DragEvent, group: TaskGroup) {
    if (!dragTask.value) return
    e.preventDefault()
    dropHint.value = { groupId: group.id, beforeId: null }
  }
  function onDrop(group: TaskGroup) {
    const task = dragTask.value
    const hint = dropHint.value
    dragTask.value = null
    dropHint.value = null
    if (!task || !hint || hint.groupId !== group.id || !canEdit.value) return
    const siblings = group.tasks.filter(t => t.id !== task.id)
    const idx = hint.beforeId == null ? siblings.length : siblings.findIndex(t => t.id === hint.beforeId)
    const before = siblings[idx - 1]
    const after = idx === -1 ? undefined : siblings[idx]
    const patch: TaskPatch = { position: between(before?.position, after?.position), ...groupPatch(group, task) }
    updateTask(task.id, patch)
  }
  function resetDrag() { dragTask.value = null; dropHint.value = null }
  function isDropBefore(group: TaskGroup, task: Task) { return dropHint.value?.groupId === group.id && dropHint.value.beforeId === task.id }
  function isDropEnd(group: TaskGroup) { return dropHint.value?.groupId === group.id && dropHint.value.beforeId === null }

  return { dragTask, dropHint, onDragStart, onItemDragOver, onGroupDragOver, onDrop, resetDrag, isDropBefore, isDropEnd }
}

/**
 * Same HTML5 drag mechanics for a flat list of keyed rows (Project settings → Properties).
 * `keys()` is the current order; `commit` receives the new one and the moved key. The drop target is
 * the key the dragged row lands in front of, or `null` for the end of the list. `axis: 'x'` for side-by-side
 * items (Board columns).
 */
export function useKeyReorder(keys: () => string[], commit: (order: string[], moved: string) => void, enabled: () => boolean, axis: 'x' | 'y' = 'y') {
  const dragKey = ref<string | null>(null)
  const before = ref<string | null | undefined>(undefined) // undefined = no drop target

  function onDragStart(e: DragEvent, key: string) {
    if (!enabled()) { e.preventDefault(); return }
    dragKey.value = key
    if (e.dataTransfer) {
      e.dataTransfer.effectAllowed = 'move'
      e.dataTransfer.setData('text/plain', key)
      const row = (e.currentTarget as HTMLElement).closest('[data-reorder-row]')
      if (row) e.dataTransfer.setDragImage(row, 12, 16)
    }
  }
  function onDragOver(e: DragEvent, key: string) {
    if (dragKey.value == null) return
    e.preventDefault()
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect()
    const list = keys()
    const first = axis === 'x' ? e.clientX - rect.left < rect.width / 2 : e.clientY - rect.top < rect.height / 2
    before.value = first ? key : (list[list.indexOf(key) + 1] ?? null)
  }
  function onDrop() {
    const key = dragKey.value
    const target = before.value
    end()
    if (key == null || target === undefined || target === key) return
    const current = keys()
    const rest = current.filter(k => k !== key)
    const at = target === null ? rest.length : rest.indexOf(target)
    if (at < 0) return
    rest.splice(at, 0, key)
    if (rest.some((k, i) => k !== current[i])) commit(rest, key)
  }
  function end() { dragKey.value = null; before.value = undefined }
  /** Drop indicator: a line above `key`, or below the last row when dropping at the end. */
  const dropAbove = (key: string) => dragKey.value != null && before.value === key && key !== dragKey.value
  const dropBelow = (key: string) => dragKey.value != null && before.value === null && keys().at(-1) === key

  return { dragKey, onDragStart, onDragOver, onDrop, end, dropAbove, dropBelow }
}
