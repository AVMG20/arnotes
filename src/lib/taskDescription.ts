import { checklistProgress } from './meta'
import type { Task } from './types'

/*
 * The workspace snapshot leaves task descriptions out (server tasks.rs `summarize_descriptions`):
 * such tasks carry `description: ""`, `has_description` and the checklist counts. Full tasks (GET
 * /tasks/{id}, PATCH answers, realtime `task_changed`) have no `has_description`.
 */
type Described = Pick<Task, 'description' | 'has_description' | 'checklist'>

/** False while the real description still has to be fetched (stores/workspace.ts loadTaskDescription). */
export const descriptionLoaded = (task: Described) => !task.has_description

/** Checklist progress for cards and rows: from the description when loaded, else the snapshot's counts. */
export function taskChecklist(task: Described): { done: number; total: number } | null {
  if (!descriptionLoaded(task)) return task.checklist ? { done: task.checklist[0], total: task.checklist[1] } : null
  return checklistProgress(task.description)
}

/** A task with its description known: the snapshot-only summary fields go. */
export function withDescription<T extends Described>(task: T, description: string): T {
  const out = { ...task, description }
  delete out.has_description
  delete out.checklist
  return out
}

/**
 * A fresh snapshot keeps descriptions this client already loaded, as long as the task didn't
 * change since (same `updated_at`), so an open task panel doesn't flash empty on every refetch.
 */
export function keepLoadedDescriptions(snapshot: Task[], previous: readonly Task[]): Task[] {
  const loaded = new Map<number, Task>()
  for (const t of previous) if (descriptionLoaded(t) && t.description) loaded.set(t.id, t)
  if (!loaded.size) return snapshot
  return snapshot.map(t => {
    const prev = t.has_description ? loaded.get(t.id) : undefined
    return prev && prev.updated_at === t.updated_at ? withDescription(t, prev.description) : t
  })
}
