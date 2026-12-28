import { describe, expect, it } from 'vitest'
import type { Task, Workspace } from './types'
import { keepList, mergeTouched, reuseUnchanged, rootsOf, sameJson, withDescendants, type Touch } from './taskSync'

const task = (id: number, extra: Partial<Task> = {}) => ({ id, project_id: 1, parent_id: null, title: `T${id}`, description: '', updated_at: '2026-01-01 00:00:00', position: id, label_ids: [], fields: {}, ...extra }) as Task
const byId = (tasks: Task[]) => new Map(tasks.map(t => [t.id, t]))

describe('identity helpers', () => {
  it('keepList returns the old array only when nothing changed', () => {
    const a = [1, 2]
    expect(keepList(a, [1, 2])).toBe(a)
    expect(keepList(a, [2, 1])).toEqual([2, 1])
    expect(keepList(undefined, a)).toBe(a)
  })
  it('sameJson compares structure', () => {
    expect(sameJson({ a: [1, { b: null }] }, { a: [1, { b: null }] })).toBe(true)
    expect(sameJson({ a: 1 }, { a: 1, b: undefined })).toBe(false)
    expect(sameJson([], {})).toBe(false)
    expect(sameJson(null, {})).toBe(false)
  })
  it('reuseUnchanged keeps equal rows, tasks with a loaded description and untouched arrays', () => {
    const full = task(1, { description: 'text' })
    const have = { labels: [{ id: 1 }], members: [], tasks: [full, task(2)] } as unknown as Workspace
    const next = { labels: [{ id: 1 }], members: [{ id: 5 }], tasks: [task(1, { has_description: true, checklist: [0, 0] }), task(2, { title: 'New' })] } as unknown as Workspace
    const out = reuseUnchanged(have, next, byId(have.tasks))
    expect(out.labels).toBe(have.labels)
    expect(out.members).toBe(next.members)
    expect(out.tasks[0]).toBe(full)
    expect(out.tasks[1]).toBe(next.tasks[1])
  })
  it('a description that appeared or went is a change', () => {
    const have = { tasks: [task(1), task(2, { has_description: true })] } as unknown as Workspace
    const next = { tasks: [task(1, { has_description: true }), task(2)] } as unknown as Workspace
    expect(reuseUnchanged(have, next, byId(have.tasks)).tasks).toEqual(next.tasks)
  })
})

describe('task trees', () => {
  const tasks = [task(3, { parent_id: 2 }), task(1), task(2, { parent_id: 1 }), task(4)]
  it('withDescendants goes all levels down, whatever the order', () => { expect([...withDescendants(tasks, [1])].sort()).toEqual([1, 2, 3]) })
  it('rootsOf drops tasks whose ancestor is in the list', () => { expect(rootsOf([3, 1, 4], byId(tasks))).toEqual([1, 4]) })
})

describe('mergeTouched', () => {
  const run = (snapshot: Task[], local: Task[], touched: [number, Touch][]) => mergeTouched(snapshot, byId(local), new Map(touched), id => id === 1)
  it('drops tasks deleted meanwhile and keeps the newer copy', () => {
    const newer = task(2, { title: 'Here', updated_at: '2026-01-01 00:00:05' })
    expect(run([task(1), task(2), task(3)], [newer, task(3)], [[1, 'gone'], [2, 'set']])).toEqual([newer, task(3)])
  })
  it('takes the snapshot when it is newer', () => {
    const fresh = task(1, { updated_at: '2026-01-01 00:00:09' })
    expect(run([fresh], [task(1)], [[1, 'set']])).toEqual([fresh])
  })
  it('keeps tasks created meanwhile, only of projects in the snapshot', () => {
    expect(run([], [task(5), task(6, { project_id: 2 })], [[5, 'set'], [6, 'set']]).map(t => t.id)).toEqual([5])
  })
})
