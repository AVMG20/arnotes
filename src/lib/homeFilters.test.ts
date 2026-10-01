import { describe, expect, it } from 'vitest'
import { activeFilterCount, columnVisible, emptyHomeFilters, matchesHomeFilters, parseHomeFilters, readHomeFilters, writeHomeFilters } from './homeFilters'
import type { Priority } from './types'

const today = '2026-09-30'
const task = (o: Partial<{ due_date: string | null; label_ids: number[]; project_id: number; priority: Priority }> = {}) =>
  ({ due_date: null, label_ids: [], project_id: 1, priority: 'none' as Priority, ...o })

describe('matchesHomeFilters', () => {
  it('passes everything without filters', () => {
    expect(matchesHomeFilters(task(), emptyHomeFilters(), today)).toBe(true)
  })
  it('hides overdue and undated tasks on request', () => {
    const f = { ...emptyHomeFilters(), hideOverdue: true }
    expect(matchesHomeFilters(task({ due_date: '2026-09-29' }), f, today)).toBe(false)
    expect(matchesHomeFilters(task({ due_date: '2026-09-30' }), f, today)).toBe(true)
    expect(matchesHomeFilters(task(), { ...emptyHomeFilters(), hideNoDate: true }, today)).toBe(false)
  })
  it('include labels = any of them; exclude labels = none of them', () => {
    const inc = { ...emptyHomeFilters(), includeLabels: [1, 2] }
    expect(matchesHomeFilters(task({ label_ids: [2, 9] }), inc, today)).toBe(true)
    expect(matchesHomeFilters(task({ label_ids: [9] }), inc, today)).toBe(false)
    const exc = { ...emptyHomeFilters(), excludeLabels: [9] }
    expect(matchesHomeFilters(task({ label_ids: [2, 9] }), exc, today)).toBe(false)
    expect(matchesHomeFilters(task({ label_ids: [] }), exc, today)).toBe(true)
  })
  it('filters on project and priority', () => {
    const f = { ...emptyHomeFilters(), projects: [2], priorities: ['high' as Priority] }
    expect(matchesHomeFilters(task({ project_id: 2, priority: 'high' }), f, today)).toBe(true)
    expect(matchesHomeFilters(task({ project_id: 1, priority: 'high' }), f, today)).toBe(false)
    expect(matchesHomeFilters(task({ project_id: 2, priority: 'low' }), f, today)).toBe(false)
  })
})

describe('start dates and columns', () => {
  it('hides tasks without a start date, or starting later', () => {
    expect(matchesHomeFilters({ ...task(), start_date: null }, { ...emptyHomeFilters(), hideNoStart: true }, today)).toBe(false)
    expect(matchesHomeFilters({ ...task(), start_date: '2026-09-01' }, { ...emptyHomeFilters(), hideNoStart: true }, today)).toBe(true)
    const later = { ...emptyHomeFilters(), hideNotStarted: true }
    expect(matchesHomeFilters({ ...task(), start_date: '2026-10-05' }, later, today)).toBe(false)
    expect(matchesHomeFilters({ ...task(), start_date: '2026-09-30' }, later, today)).toBe(true)
    expect(matchesHomeFilters({ ...task(), start_date: null }, later, today)).toBe(true)
  })
  it('open columns show by default, done / cancelled do not; overrides go by column name', () => {
    const f = emptyHomeFilters()
    expect(columnVisible(f, { name: 'Todo', category: 'unstarted' }, 'todo')).toBe(true)
    expect(columnVisible(f, { name: 'Done', category: 'completed' }, 'done')).toBe(false)
    expect(columnVisible(f, undefined, 'cancelled')).toBe(false)
    const custom = { ...f, columns: { done: true, backlog: false } }
    expect(columnVisible(custom, { name: 'Done', category: 'completed' }, 'done')).toBe(true)
    expect(columnVisible(custom, { name: ' Backlog ', category: 'backlog' }, 'backlog')).toBe(false)
    expect(matchesHomeFilters({ ...task(), status: 'done' }, custom, today, { name: 'Done', category: 'completed' })).toBe(true)
    expect(activeFilterCount(custom)).toBe(2)
    expect(parseHomeFilters({ columns: { 'In Review': false, x: 'yes', '': true } }).columns).toEqual({ 'in review': false })
    // Column names are free text: one named like an Object.prototype member still follows its default.
    expect(columnVisible(f, { name: 'Constructor', category: 'completed' }, 'done')).toBe(false)
    expect(columnVisible(f, { name: 'toString', category: 'completed' }, 'done')).toBe(false)
  })
})

describe('home filter storage', () => {
  it('counts active conditions', () => {
    expect(activeFilterCount(emptyHomeFilters())).toBe(0)
    expect(activeFilterCount({ ...emptyHomeFilters(), hideOverdue: true, excludeLabels: [1, 2] })).toBe(3)
  })
  it('sanitises stored values', () => {
    expect(parseHomeFilters(null)).toEqual(emptyHomeFilters())
    expect(parseHomeFilters({ hideOverdue: 'yes', projects: [1, 'x', 1], priorities: ['high', 'bogus'] }))
      .toEqual({ ...emptyHomeFilters(), projects: [1], priorities: ['high'] })
  })
  it('keeps filters per workspace', () => {
    const f = { ...emptyHomeFilters(), hideNoDate: true }
    let raw = writeHomeFilters(null, 7, f)
    raw = writeHomeFilters(raw, 8, { ...emptyHomeFilters(), projects: [3] })
    expect(readHomeFilters(raw, 7)).toEqual(f)
    expect(readHomeFilters(raw, 8).projects).toEqual([3])
    expect(readHomeFilters(raw, 9)).toEqual(emptyHomeFilters())
    raw = writeHomeFilters(raw, 7, emptyHomeFilters())
    expect(JSON.parse(raw)).not.toHaveProperty('7')
    expect(readHomeFilters('garbage', 7)).toEqual(emptyHomeFilters())
  })
})
