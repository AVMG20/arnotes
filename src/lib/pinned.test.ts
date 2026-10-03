import { describe, expect, it } from 'vitest'
import { pinnedList } from './pinned'

const tasks = new Map([1, 2, 3, 4, 5].map(id => [id, { id, status: id === 2 || id === 4 ? 'done' : 'todo' }]))
const closed = (t: { status: string }) => t.status === 'done'
const pin = (task_id: number, day: string, position: number) => ({ task_id, day, position })

describe('pinnedList', () => {
  it('keeps every pin regardless of its day, open first, done at the bottom', () => {
    const pins = [pin(3, '2026-10-03', 3), pin(1, '2026-10-03', 1), pin(2, '2026-10-03', 2), pin(5, '2026-10-02', 5), pin(4, '2026-09-01', 4)]
    expect(pinnedList(pins, tasks, closed).map(t => t.id)).toEqual([1, 3, 5, 2, 4])
  })
  it('skips unknown tasks', () => {
    expect(pinnedList([pin(1, '2026-10-04', 1), pin(99, '2026-10-03', 2)], tasks, closed).map(t => t.id)).toEqual([1])
  })
})
