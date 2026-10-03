import type { TodayPin } from './types'

/*
 * Home "Pinned" (pure): my pins in pin order, open ones first and done / cancelled ones at the bottom
 * (struck through until unpinned). Pins stay until I unpin them; the stored `day` (server `today.rs`)
 * is only the date I pinned on. Pins of tasks not in the snapshot are ignored.
 */
type T = { id: number; status: string }

export function pinnedList<Task extends T>(pins: TodayPin[], taskById: ReadonlyMap<number, Task>, closed: (t: Task) => boolean) {
  const tasks = [...pins].sort((a, b) => a.position - b.position || a.task_id - b.task_id)
    .map(p => taskById.get(p.task_id)).filter((t): t is Task => !!t)
  return [...tasks.filter(t => !closed(t)), ...tasks.filter(t => closed(t))]
}

/** The task row under the pointer (`data-pin-task` on rows wrapped in TaskContextMenu), for the `T` key. */
export function hoveredPinTask(doc: Document = document): number | null {
  const hovered = doc.querySelectorAll(':hover')
  const el = hovered[hovered.length - 1]?.closest<HTMLElement>('[data-pin-task]')
  const id = Number(el?.dataset.pinTask)
  return Number.isInteger(id) && id > 0 ? id : null
}
