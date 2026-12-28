import { describe, expect, it } from 'vitest'
import { eventLine, groupByTask, mergeSticky, needsYou, rollbackRows, sortTime } from './inboxGroups'
import type { NotificationKind } from './types'

let nextId = 1
function n(task_id: number, kind: NotificationKind, created_at: string, opts: { read?: boolean; archived?: boolean; id?: number } = {}) {
  return { id: opts.id ?? nextId++, task_id, kind, created_at, read_at: opts.read ? created_at : null, archived_at: opts.archived ? created_at : null }
}

describe('groupByTask', () => {
  it('collapses notifications of one task into a row, newest activity first', () => {
    const list = [
      n(1, 'commented', '2026-09-30 10:00:00', { id: 10 }),
      n(2, 'mentioned', '2026-09-30 11:00:00', { id: 11 }),
      n(1, 'status_changed', '2026-09-30 12:00:00', { id: 12, read: true }),
    ]
    const groups = groupByTask(list)
    expect(groups.map(g => g.taskId)).toEqual([1, 2])
    expect(groups[0].latest.id).toBe(12)
    expect(groups[0].ids).toEqual([12, 10])
    expect(groups[0].unreadIds).toEqual([10])
    expect(groups[0].unread).toBe(true)
    expect(groups[1].items).toHaveLength(1)
  })
  it('a fully read group is not unread', () => {
    const [g] = groupByTask([n(3, 'assigned', '2026-09-30 09:00:00', { read: true })])
    expect(g.unread).toBe(false)
    expect(g.unreadIds).toEqual([])
  })
  it('breaks equal timestamps by id', () => {
    const groups = groupByTask([n(1, 'commented', '2026-09-30 09:00:00', { id: 1 }), n(2, 'commented', '2026-09-30 09:00:00', { id: 2 })])
    expect(groups.map(g => g.taskId)).toEqual([2, 1])
  })
})

describe('needsYou', () => {
  it('keeps mentions / assignments / reminders (read ones too, never archived), one per task, and counts every unread one not shown', () => {
    const list = [
      n(1, 'mentioned', '2026-09-30 12:00:00'),
      n(1, 'assigned', '2026-09-30 11:00:00'),
      n(2, 'commented', '2026-09-30 10:00:00'),
      n(3, 'status_changed', '2026-09-30 09:00:00'),
      n(4, 'due_soon', '2026-09-30 08:00:00'),
      n(5, 'assigned', '2026-09-30 07:00:00', { read: true }),
      n(6, 'mentioned', '2026-09-30 06:00:00', { archived: true }),
    ]
    const r = needsYou(list)
    expect(r.items.map(x => x.task_id)).toEqual([1, 4, 5])
    expect(r.others).toBe(3)   // task 1's assignment + the comment + the status change
  })
  it('respects the limit; overflow counts as others', () => {
    const list = [1, 2, 3].map(t => n(t, 'assigned', `2026-09-30 0${t}:00:00`))
    const r = needsYou(list, 2)
    expect(r.items.map(x => x.task_id)).toEqual([3, 2])
    expect(r.others).toBe(1)
  })
})

describe('mergeSticky', () => {
  it('keeps rows read this session that a reload dropped', () => {
    const a = n(1, 'commented', '2026-09-30 10:00:00', { id: 100 })
    const b = n(2, 'commented', '2026-09-30 11:00:00', { id: 101 })
    const c = n(3, 'commented', '2026-09-30 12:00:00', { id: 102 })
    expect(mergeSticky([a, b, c], [c], new Set([100])).map(x => x.id)).toEqual([102, 100])
    expect(mergeSticky([a, b], [b], new Set()).map(x => x.id)).toEqual([101])
    expect(mergeSticky([a], [a], new Set([100])).map(x => x.id)).toEqual([100])
  })
})

describe('eventLine', () => {
  const today = '2026-09-30'
  it('describes each kind in one line', () => {
    expect(eventLine({ kind: 'status_changed', source: '', snippet: 'Todo → In Review' }, 'Claude', today)).toBe('Claude moved it to In Review')
    expect(eventLine({ kind: 'commented', source: 'comment', snippet: 'Looks good' }, 'Claude', today)).toBe('Claude commented: Looks good')
    expect(eventLine({ kind: 'mentioned', source: 'comment', snippet: 'hey @Me' }, 'Olivia', today)).toBe('Olivia mentioned you: hey @Me')
    expect(eventLine({ kind: 'mentioned', source: 'description', snippet: 'x' }, 'Olivia', today)).toBe('Olivia mentioned you in the description')
    expect(eventLine({ kind: 'assigned', source: '', snippet: '' }, 'Olivia', today)).toBe('Olivia assigned it to you')
    expect(eventLine({ kind: 'due_soon', source: 'tomorrow', snippet: '2026-10-01' }, '', today)).toBe('Due tomorrow')
    expect(eventLine({ kind: 'due_soon', source: 'overdue', snippet: '2026-09-28' }, '', today)).toBe('Overdue')
    expect(eventLine({ kind: 'due_soon', source: '', snippet: '2026-09-30' }, '', today)).toBe('Due today')
  })
})

describe('snooze resurfacing', () => {
  it('an ended snooze sorts the row at its end time', () => {
    const old = { ...n(7, 'assigned', '2026-09-28 10:00:00', { id: 70 }), resurfaced_at: '2026-10-01 07:00:00' }
    const fresh = n(8, 'commented', '2026-09-30 12:00:00', { id: 80 })
    expect(sortTime(old)).toBe('2026-10-01 07:00:00')
    expect(sortTime(fresh)).toBe('2026-09-30 12:00:00')
    expect(groupByTask([fresh, old]).map(g => g.taskId)).toEqual([7, 8])
    // A later event beats an older snooze end.
    expect(sortTime({ created_at: '2026-10-02 09:00:00', resurfaced_at: '2026-10-01 07:00:00' })).toBe('2026-10-02 09:00:00')
  })
})

describe('rollbackRows', () => {
  it('restores only the failed rows', () => {
    const before = [{ id: 1, read: false }, { id: 2, read: false }, { id: 3, read: false }]
    // Archiving 1 failed; meanwhile 2 was read, 3 archived and 4 arrived.
    const now = [{ id: 4, read: false }, { id: 2, read: true }]
    expect(rollbackRows(before, now, n => n.id === 1)).toEqual([{ id: 4, read: false }, { id: 1, read: false }, { id: 2, read: true }])
  })
})
