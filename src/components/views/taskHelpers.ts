import { isClosed } from '@/lib/meta'
import { subtasksOf } from '@/stores/workspace'

/** "2/5" style progress label for a task's subtasks, or '' when it has none. */
export function subtaskLabel(taskId: number) {
  const subs = subtasksOf(taskId)
  if (!subs.length) return ''
  return `${subs.filter(s => isClosed(s.status)).length}/${subs.length}`
}

