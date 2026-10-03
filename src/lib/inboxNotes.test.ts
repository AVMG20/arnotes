import { describe, expect, it } from 'vitest'
import { eventLine, groupByTask, groupKey, needsYou } from './inboxGroups'
import { buildNotificationText } from './desktopNotify'
import type { NotificationKind } from './types'

// Note comment notifications: no task, `note_id` set; rows group by note next to task rows.
let id = 1
const task = (task_id: number, kind: NotificationKind, created_at: string) =>
  ({ id: id++, task_id, note_id: null, kind, created_at, read_at: null as string | null, archived_at: null })
const note = (note_id: number, kind: NotificationKind, created_at: string, read = false) =>
  ({ id: id++, task_id: null, note_id, kind, created_at, read_at: read ? created_at : null, archived_at: null })

describe('note rows', () => {
  it('group by note, never colliding with a task of the same id', () => {
    const groups = groupByTask([task(5, 'commented', '2026-10-03 09:00:00'), note(5, 'mentioned', '2026-10-03 10:00:00'), note(5, 'commented', '2026-10-03 11:00:00', true)])
    expect(groups.map(g => [g.key, g.taskId, g.noteId, g.items.length])).toEqual([['n5', null, 5, 2], ['t5', 5, null, 1]])
    expect(groups[0].unreadIds).toHaveLength(1)
    expect(groupKey({ task_id: 3, note_id: null })).toBe('t3')
  })
  it('Needs you keeps one note mention per note', () => {
    const r = needsYou([note(1, 'mentioned', '2026-10-03 10:00:00'), note(1, 'mentioned', '2026-10-03 09:00:00'), task(1, 'mentioned', '2026-10-03 08:00:00')])
    expect(r.items.map(n => groupKey(n))).toEqual(['n1', 't1'])
    expect(r.others).toBe(1)
  })
  it('describes mentions and replies', () => {
    expect(eventLine({ kind: 'mentioned', source: 'note_comment', snippet: 'hi @Me' }, 'Olivia', '2026-10-03')).toBe('Olivia mentioned you in a comment: hi @Me')
    expect(eventLine({ kind: 'commented', source: 'note_reply', snippet: 'ok' }, 'Lana', '2026-10-03')).toBe('Lana replied to a thread: ok')
  })
  it('desktop text uses the note title and a per-note tag', () => {
    const t = buildNotificationText({ task_id: null, kind: 'mentioned', snippet: 'x', task: null, note_id: 7, note: { title: 'Plan' } }, 'Olivia mentioned you')
    expect(t).toEqual({ title: 'Plan', body: 'Olivia mentioned you: x', tag: 'arnotes-note-7' })
  })
})
