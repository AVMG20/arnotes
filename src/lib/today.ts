import type { TodayPin } from './types'

/*
 * Home "Today" (pure): my pins split into today's list (pinned for today — or a later day after a
 * time-zone hop — done ones stay, struck through) and the carry-over (pinned on an earlier day,
 * still open). Done pins of earlier days just drop off. Pins of tasks not in the snapshot are ignored.
 */
type T = { id: number; status: string }

export function todayLists<Task extends T>(pins: TodayPin[], taskById: ReadonlyMap<number, Task>, today: string, closed: (t: Task) => boolean) {
  const sorted = [...pins].sort((a, b) => a.position - b.position || a.task_id - b.task_id)
  const list: Task[] = [], carry: Task[] = []
  for (const p of sorted) {
    const t = taskById.get(p.task_id)
    if (!t) continue
    if (p.day >= today) list.push(t)
    else if (!closed(t)) carry.push(t)
  }
  // Open first, done at the bottom (still in pin order within each).
  return { list: [...list.filter(t => !closed(t)), ...list.filter(t => closed(t))], carry }
}
