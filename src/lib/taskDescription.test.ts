import { describe, expect, it } from 'vitest'
import { descriptionLoaded, keepLoadedDescriptions, taskChecklist, withDescription } from './taskDescription'
import type { Task } from './types'

const NOW = '2026-10-03 12:00:00'
const task = (id: number, extra: Partial<Task> = {}): Task => ({
  id, project_id: 1, seq: id, parent_id: null, title: `T${id}`, description: '', status: 'todo', priority: 'none',
  assignee_id: null, start_date: null, due_date: null, position: 0, label_ids: [], fields: {},
  created_by: 1, created_at: NOW, updated_at: NOW, completed_at: null, ...extra,
})
const checklistDoc = JSON.stringify({ type: 'doc', content: [{ type: 'taskList', content: [
  { type: 'taskItem', attrs: { checked: true }, content: [] }, { type: 'taskItem', attrs: { checked: false }, content: [] }, { type: 'taskItem', attrs: { checked: false }, content: [] }] }] })

describe('task descriptions left out of the snapshot', () => {
  it('knows when the description still has to be loaded', () => {
    expect(descriptionLoaded(task(1))).toBe(true)                            // full task
    expect(descriptionLoaded(task(1, { has_description: false }))).toBe(true) // snapshot, none
    expect(descriptionLoaded(task(1, { has_description: true }))).toBe(false) // snapshot, left out
  })
  it('checklist from the summary, else from the description', () => {
    expect(taskChecklist(task(1, { has_description: true, checklist: [2, 5] }))).toEqual({ done: 2, total: 5 })
    expect(taskChecklist(task(1, { has_description: true }))).toBeNull()
    expect(taskChecklist(task(1, { description: checklistDoc }))).toEqual({ done: 1, total: 3 })
  })
  it('withDescription drops the summary fields', () => {
    const t = withDescription(task(1, { has_description: true, checklist: [1, 2] }), 'x')
    expect(t.description).toBe('x')
    expect('has_description' in t || 'checklist' in t).toBe(false)
  })
  it('a refetch keeps loaded descriptions of unchanged tasks only', () => {
    const previous = [task(1, { description: 'loaded' }), task(2, { description: 'old' }), task(3)]
    const snapshot = [task(1, { has_description: true }), task(2, { has_description: true, updated_at: '2026-10-03 12:05:00' }), task(3, { has_description: false })]
    const out = keepLoadedDescriptions(snapshot, previous)
    expect(out[0]).toEqual(task(1, { description: 'loaded' }))
    expect(out[1].has_description).toBe(true) // changed since: reload when opened
    expect(out[2]).toBe(snapshot[2])
  })
})
