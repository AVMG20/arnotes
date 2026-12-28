import { afterEach, describe, expect, it, vi } from 'vitest'
import { addDays, between, categoryOfStatus, checklistProgress, daysBetween, initials, isOverdue, plainText, statusOfCategory, taskKey, todayISO } from './meta'
import type { Project, Task } from './types'

describe('meta helpers', () => {
  it('builds task keys from the project identifier', () => {
    expect(taskKey({ id: 9, seq: 12 } as Task, { identifier: 'WEB' } as Project)).toBe('WEB-12')
    expect(taskKey({ id: 9, seq: 3 } as Task)).toBe('T-3')
  })

  it('does date arithmetic on ISO dates', () => {
    expect(addDays('2026-02-27', 2)).toBe('2026-03-01')
    expect(addDays('2026-01-01', -1)).toBe('2025-12-31')
    expect(daysBetween('2026-09-01', '2026-09-29')).toBe(28)
    expect(todayISO()).toMatch(/^\d{4}-\d{2}-\d{2}$/)
  })

  it('flags overdue open tasks only', () => {
    expect(isOverdue({ due_date: '2000-01-01', status: 'todo' })).toBe(true)
    expect(isOverdue({ due_date: '2000-01-01', status: 'done' })).toBe(false)
    expect(isOverdue({ due_date: addDays(todayISO(), 1), status: 'todo' })).toBe(false)
    expect(isOverdue({ due_date: null, status: 'todo' })).toBe(false)
  })

  it('orders drops between neighbours', () => {
    expect(between()).toBe(1024)
    expect(between(undefined, 100)).toBe(-924)
    expect(between(100)).toBe(1124)
    expect(between(100, 200)).toBe(150)
  })

  it('extracts plain text and checklist progress from TipTap JSON', () => {
    const doc = JSON.stringify({ type: 'doc', content: [
      { type: 'paragraph', content: [{ type: 'text', text: 'Hello' }, { type: 'text', text: 'world' }] },
      { type: 'taskList', content: [
        { type: 'taskItem', attrs: { checked: true }, content: [] },
        { type: 'taskItem', attrs: { checked: false }, content: [] },
      ] },
    ] })
    expect(plainText(doc)).toBe('Hello world')
    expect(plainText('<p>legacy <b>html</b></p>')).toBe('legacy html')
    expect(plainText(null)).toBe('')
    expect(checklistProgress(doc)).toEqual({ done: 1, total: 2 })
    expect(checklistProgress('no checklist')).toBeNull()
  })

  it('maps statuses to workflow categories and back', () => {
    expect(initials('Ada  Lovelace King')).toBe('AL')
    for (const s of ['backlog', 'todo', 'in_progress', 'in_review', 'done', 'cancelled'] as const) {
      expect(statusOfCategory(categoryOfStatus(s))).toBe(s)
    }
  })
})

describe('todayISO', () => {
  afterEach(() => { vi.useRealTimers() })
  it('is the local day and moves on at local midnight', () => {
    vi.useFakeTimers()
    vi.setSystemTime(new Date(2026, 9, 24, 23, 59, 59))
    expect(todayISO()).toBe('2026-10-24')
    vi.setSystemTime(new Date(2026, 9, 25, 0, 0, 0)) // (a 25-hour day in much of Europe)
    expect(todayISO()).toBe('2026-10-25')
    vi.setSystemTime(new Date(2026, 9, 25, 23, 59, 59))
    expect(todayISO()).toBe('2026-10-25')
    vi.setSystemTime(new Date(2026, 9, 26, 0, 0, 1))
    expect(todayISO()).toBe('2026-10-26')
  })
})
