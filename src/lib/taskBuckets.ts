import type { Priority, Task } from '@/lib/types'
import { addDays, todayISO } from '@/lib/meta'

/** Urgency buckets shared by the Inbox task tabs and the Home "Assigned to me" list. */
export type Bucket = 'overdue' | 'today' | 'week' | 'later' | 'nodate'

export const BUCKETS: { id: Bucket; label: string }[] = [
  { id: 'overdue', label: 'Overdue' }, { id: 'today', label: 'Today' }, { id: 'week', label: 'Next 7 days' },
  { id: 'later', label: 'Later' }, { id: 'nodate', label: 'No date' },
]

export const priorityRank: Record<Priority, number> = { urgent: 0, high: 1, medium: 2, low: 3, none: 4 }

/** `soonDays` widens the "today" bucket (Home uses 1: "Today & tomorrow"). */
export function bucketOf(t: Pick<Task, 'due_date'>, today = todayISO(), soonDays = 0): Bucket {
  if (!t.due_date) return 'nodate'
  if (t.due_date < today) return 'overdue'
  if (t.due_date <= (soonDays ? addDays(today, soonDays) : today)) return 'today'
  return t.due_date <= addDays(today, 7) ? 'week' : 'later'
}

/** Due date first, then priority (the Inbox default sort). */
export function compareByDue(a: Task, b: Task) {
  return (a.due_date ?? '9999-12-31').localeCompare(b.due_date ?? '9999-12-31') || priorityRank[a.priority] - priorityRank[b.priority]
}
