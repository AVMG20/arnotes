import { describe, expect, it, vi } from 'vitest'
import type { ProjectState, Task } from '@/lib/types'

vi.mock('@/stores/workspace', () => ({ canEdit: { value: true }, taskById: { value: new Map() }, updateTask: vi.fn() }))
const { dropPatch } = await import('./boardDrag')
const { groupTasks } = await import('./grouping')

const task = (id: number, patch: Partial<Task> = {}): Task => ({
  id, project_id: 1, seq: id, parent_id: null, title: `Task ${id}`, description: '', status: 'todo', priority: 'none',
  assignee_id: null, start_date: null, due_date: null, position: id * 1024, label_ids: [], fields: {},
  created_by: null, created_at: '', updated_at: '', completed_at: null, ...patch,
})
const states: ProjectState[] = [
  { id: 10, project_id: 1, name: 'Todo', color: '#aaaaaa', category: 'unstarted', position: 1 },
  { id: 11, project_id: 1, name: 'Doing', color: '#00ff00', category: 'started', position: 2 },
]
const tasks = [task(1, { state_id: 10 }), task(2, { state_id: 10 }), task(3, { state_id: 10 }), task(4, { state_id: 11 })]
const groups = groupTasks(tasks, 'status', { members: [], labels: [], states })
const [todo, doing] = groups

describe('dropPatch', () => {
  it('reorders within a column between the new neighbours', () => {
    expect(dropPatch(todo, tasks[0], { groupId: todo.id, beforeId: 3, afterId: 2 })).toEqual({ position: 2.5 * 1024 })
    expect(dropPatch(todo, tasks[2], { groupId: todo.id, beforeId: 1, afterId: null })).toEqual({ position: 0 })
  })

  it('skips a drop where the card already is', () => {
    expect(dropPatch(todo, tasks[1], { groupId: todo.id, beforeId: 3, afterId: 1 })).toBeNull()
    expect(dropPatch(todo, tasks[2], { groupId: todo.id, beforeId: null, afterId: 2 })).toBeNull()
  })

  it('takes "in front of itself" (a List row hovering its own slot) as staying put', () => {
    for (const t of tasks.slice(0, 3)) expect(dropPatch(todo, t, { groupId: todo.id, beforeId: t.id, afterId: null })).toBeNull()
  })

  it('moves into another column with its state', () => {
    expect(dropPatch(doing, tasks[0], { groupId: doing.id, beforeId: null, afterId: 4 })).toEqual({ position: 5 * 1024, state_id: 11 })
    // Collapsed column: no neighbours known, goes to the end.
    expect(dropPatch(doing, tasks[0], { groupId: doing.id, beforeId: null, afterId: null })).toEqual({ position: 5 * 1024, state_id: 11 })
  })

  it('drops after the last visible card, in front of the hidden rest', () => {
    expect(dropPatch(todo, tasks[3], { groupId: todo.id, beforeId: null, afterId: 1 })).toEqual({ position: 1.5 * 1024, state_id: 10 })
  })

  it('gives up when a neighbour vanished mid-drag', () => {
    expect(dropPatch(todo, tasks[0], { groupId: todo.id, beforeId: 99, afterId: null })).toBeNull()
    expect(dropPatch(todo, tasks[0], { groupId: todo.id, beforeId: null, afterId: 99 })).toBeNull()
  })
})
