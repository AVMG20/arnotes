import { describe, expect, it } from 'vitest'
import { todayLists } from './today'

const tasks = new Map([1, 2, 3, 4, 5].map(id => [id, { id, status: id === 2 || id === 4 ? 'done' : 'todo' }]))
const closed = (t: { status: string }) => t.status === 'done'
const pin = (task_id: number, day: string, position: number) => ({ task_id, day, position })

describe('todayLists', () => {
  it("splits today's pins from open pins of earlier days", () => {
    const pins = [pin(3, '2026-10-03', 3), pin(1, '2026-10-03', 1), pin(2, '2026-10-03', 2), pin(5, '2026-10-02', 5), pin(4, '2026-10-01', 4)]
    const { list, carry } = todayLists(pins, tasks, '2026-10-03', closed)
    expect(list.map(t => t.id)).toEqual([1, 3, 2]) // done ones sink to the bottom
    expect(carry.map(t => t.id)).toEqual([5])    // the done pin of an earlier day drops off
  })
  it('treats a later day (time-zone hop) as today and skips unknown tasks', () => {
    const { list, carry } = todayLists([pin(1, '2026-10-04', 1), pin(99, '2026-10-03', 2)], tasks, '2026-10-03', closed)
    expect(list.map(t => t.id)).toEqual([1])
    expect(carry).toEqual([])
  })
})
