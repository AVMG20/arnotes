import { describe, expect, it } from 'vitest'
import { DESKTOP_NOTIFY_KEY, buildNotificationText, readDesktopPref, shouldNotify, writeDesktopPref } from './desktopNotify'

const ctx = { enabled: true, permission: 'granted', hidden: true, meId: 1 }
const item = { actor_id: 2, read_at: null, archived_at: null }

describe('shouldNotify', () => {
  it('notifies for a new item from someone else in a hidden tab', () => expect(shouldNotify(ctx, item)).toBe(true))
  it('needs opt-in, permission and a hidden tab', () => {
    expect(shouldNotify({ ...ctx, enabled: false }, item)).toBe(false)
    expect(shouldNotify({ ...ctx, permission: 'denied' }, item)).toBe(false)
    expect(shouldNotify({ ...ctx, permission: undefined }, item)).toBe(false)
    expect(shouldNotify({ ...ctx, hidden: false }, item)).toBe(false)
  })
  it('never notifies for my own actions, read or archived items', () => {
    expect(shouldNotify(ctx, { ...item, actor_id: 1 })).toBe(false)
    expect(shouldNotify(ctx, { ...item, read_at: '2026-01-01 10:00:00' })).toBe(false)
    expect(shouldNotify(ctx, { ...item, archived_at: '2026-01-01 10:00:00' })).toBe(false)
  })
  it('notifies for system items without an actor', () => expect(shouldNotify(ctx, { ...item, actor_id: null })).toBe(true))
})

describe('buildNotificationText', () => {
  const n = { task_id: 42, kind: 'mentioned' as const, snippet: '  please  look\nat this ', task: { identifier: 'ENG-12', title: 'Fix login' } }
  it('builds title, body and a per-task tag', () => {
    expect(buildNotificationText(n, 'Olivia mentioned you')).toEqual({ title: 'ENG-12 Fix login', body: 'Olivia mentioned you: please look at this', tag: 'arnotes-task-42' })
  })
  it('omits empty snippets, due dates and truncates long text', () => {
    expect(buildNotificationText({ ...n, snippet: '' }, 'Olivia assigned you').body).toBe('Olivia assigned you')
    expect(buildNotificationText({ ...n, kind: 'due_soon', snippet: '2026-10-01' }, 'Due tomorrow').body).toBe('Due tomorrow')
    expect(buildNotificationText({ ...n, snippet: 'x'.repeat(300) }, 'S').body.length).toBeLessThan(150)
  })
})

describe('preference', () => {
  it('round-trips through storage', () => {
    const map = new Map<string, string>()
    const s = { getItem: (k: string) => map.get(k) ?? null, setItem: (k: string, v: string) => void map.set(k, v), removeItem: (k: string) => void map.delete(k) }
    expect(readDesktopPref(s)).toBe(false)
    writeDesktopPref(true, s)
    expect(map.get(DESKTOP_NOTIFY_KEY)).toBe('1')
    expect(readDesktopPref(s)).toBe(true)
    writeDesktopPref(false, s)
    expect(readDesktopPref(s)).toBe(false)
  })
})
