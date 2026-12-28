import { describe, expect, it, vi } from 'vitest'
import type { Field, Member, Task } from '@/lib/types'

vi.mock('@/stores/states', () => ({ stateById: { value: new Map([[1, { position: 2 }], [2, { position: 1 }]]) } }))
vi.mock('@/stores/cycles', () => ({ cycleById: { value: new Map() } }))
const { sortTasks } = await import('./tableColumns')

const task = (id: number, extra: Partial<Task> = {}) => ({ id, title: `T${id}`, status: 'todo', priority: 'none', assignee_id: null, label_ids: [], fields: {}, ...extra }) as Task
const members = [{ id: 1, name: 'Zoe' }, { id: 2, name: 'Ann' }] as Member[]
const fields = [
  { id: 5, kind: 'number', options: [] }, { id: 6, kind: 'select', options: [{ id: 'a', label: 'Zebra' }, { id: 'b', label: 'Ape' }] }, { id: 7, kind: 'person', options: [] },
] as unknown as Field[]
const order = (tasks: Task[], key: string, dir: 'asc' | 'desc' = 'asc') => sortTasks(tasks, { key, dir }, members, fields).map(t => t.id)

describe('sortTasks', () => {
  it('sorts by what the column shows', () => {
    expect(order([task(1, { assignee_id: 1 }), task(2, { assignee_id: 2 })], 'assignee')).toEqual([2, 1])
    expect(order([task(1, { state_id: 1 }), task(2, { state_id: 2 })], 'status')).toEqual([2, 1])
    expect(order([task(1, { fields: { 6: 'a' } }), task(2, { fields: { 6: 'b' } })], 'field:6')).toEqual([2, 1])
    expect(order([task(1, { fields: { 7: 1 } }), task(2, { fields: { 7: 2 } })], 'field:7')).toEqual([2, 1])
  })
  it('keeps empty (and unreadable) values last in both directions', () => {
    const tasks = [task(1), task(2, { fields: { 5: 10 } }), task(3, { fields: { 5: 9 } }), task(4, { fields: { 5: 'x' } })]
    expect(order(tasks, 'field:5')).toEqual([3, 2, 1, 4])
    expect(order(tasks, 'field:5', 'desc')).toEqual([2, 3, 1, 4])
  })
  it('returns the list as is without a sort', () => {
    const tasks = [task(2), task(1)]
    expect(sortTasks(tasks, { key: null, dir: 'asc' }, members, fields)).toBe(tasks)
  })
})
