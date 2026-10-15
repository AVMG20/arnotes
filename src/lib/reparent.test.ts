import { describe, expect, it } from 'vitest'
import { endOfSubtasks, isAncestor, nestBlocker, nestTargets, positionAfterParent } from './reparent'
import type { Task } from './types'

const task = (id: number, parent_id: number | null = null, position = id * 1024, project_id = 1): Task => ({
  id, project_id, seq: id, parent_id, title: `T${id}`, description: '', status: 'todo', priority: 'none',
  assignee_id: null, start_date: null, due_date: null, position, label_ids: [], fields: {},
  created_by: null, created_at: '', updated_at: '', completed_at: null,
})
const map = (...tasks: Task[]) => new Map(tasks.map(t => [t.id, t]))

// 1 ─ 2 ─ 3 (1 > 2 > 3), 4 top-level, 5 in another project
const tasks = map(task(1), task(2, 1), task(3, 2), task(4), task(5, null, 0, 2))

describe('isAncestor', () => {
  it('walks up the parent chain', () => {
    expect(isAncestor(tasks, 1, 3)).toBe(true)
    expect(isAncestor(tasks, 2, 3)).toBe(true)
    expect(isAncestor(tasks, 3, 1)).toBe(false)
    expect(isAncestor(tasks, 4, 3)).toBe(false)
  })
})

describe('nestBlocker', () => {
  it('allows a task of the same project', () => expect(nestBlocker(tasks, 4, 1)).toBeNull())
  it('allows moving a sub-task to another parent', () => expect(nestBlocker(tasks, 3, 4)).toBeNull())
  it('rejects itself, other projects, the current parent and own descendants', () => {
    expect(nestBlocker(tasks, 4, 4)).toBe('Not available')
    expect(nestBlocker(tasks, 4, 5)).toBe('Different project')
    expect(nestBlocker(tasks, 2, 1)).toBe('Already a sub-task')
    expect(nestBlocker(tasks, 1, 3)).toBe('It is nested under this task')
  })
})

describe('nestTargets', () => {
  it('lists valid parents, top-level tasks first and newest first', () => {
    expect(nestTargets(tasks, 4).map(t => t.id)).toEqual([1, 3, 2])
    expect(nestTargets(tasks, 1).map(t => t.id)).toEqual([4])
  })
  it('skips placeholders of optimistic creates', () => {
    expect(nestTargets(map(task(1), task(-7)), 1)).toEqual([])
  })
})

describe('endOfSubtasks', () => {
  it('goes after the last sub-task, ignoring the moving task', () => {
    const t = map(task(1), task(2, 1, 100), task(3, 1, 300), task(4, null, 5000))
    expect(endOfSubtasks(t, 1)).toBe(1324)
    expect(endOfSubtasks(t, 1, 3)).toBe(1124)
    expect(endOfSubtasks(t, 4)).toBe(1024)
  })
})

describe('positionAfterParent', () => {
  it('lands between the parent and the next task at its level', () => {
    const t = map(task(1, null, 1000), task(2, null, 3000), task(3, 1, 1), task(4, null, 2000, 2))
    expect(positionAfterParent(t, t.get(1)!)).toBe(2000)
  })
  it('goes after the parent when it is the last one', () => {
    const t = map(task(1, null, 1000), task(2, null, 500))
    expect(positionAfterParent(t, t.get(1)!)).toBe(2024)
  })
})
