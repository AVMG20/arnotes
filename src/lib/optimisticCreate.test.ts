import { describe, expect, it } from 'vitest'
import { clampTitle, createsUnder, isTempId, matchesPending, mergePatch, mergeSnapshot, swapTemp, tempTask } from './optimisticCreate'
import { taskKey } from './meta'
import type { Project, ProjectState, Task, TaskCreate } from './types'

const NOW = '2026-10-03 12:00:00'
const task = (id: number, extra: Partial<Task> = {}): Task => ({
  id, project_id: 1, seq: id, parent_id: null, title: `Task ${id}`, description: '', status: 'todo', priority: 'none',
  assignee_id: null, start_date: null, due_date: null, position: id * 1024, label_ids: [], fields: {},
  created_by: 7, created_at: NOW, updated_at: NOW, completed_at: null, state_id: 10, ...extra,
})
const states: ProjectState[] = [
  { id: 11, project_id: 1, name: 'Todo 2', color: '', category: 'unstarted', position: 2 },
  { id: 10, project_id: 1, name: 'Todo', color: '', category: 'unstarted', position: 1 },
  { id: 12, project_id: 1, name: 'Doing', color: '', category: 'started', position: 3 },
  { id: 13, project_id: 1, name: 'Done', color: '', category: 'completed', position: 4 },
  { id: 20, project_id: 2, name: 'Todo', color: '', category: 'unstarted', position: 1 },
]
const ctx = (tasks: Task[] = []) => ({ tasks, states, me: 7, now: NOW })

describe('tempTask', () => {
  it('uses the default state, next position in that state, and a placeholder key', () => {
    const t = tempTask(-1, { project_id: 1, title: '  Write docs ' }, ctx([task(1), task(2, { state_id: 12, position: 99999 }), task(3, { project_id: 2, state_id: 20, position: 50000 })]))
    expect(t).toMatchObject({ id: -1, seq: 0, title: 'Write docs', state_id: 10, status: 'todo', position: 1024 + 1024, priority: 'none', created_by: 7, parent_id: null })
    expect(isTempId(t.id)).toBe(true)
    expect(taskKey(t, { identifier: 'WEB' } as Project)).toBe('WEB-…')
  })
  it('follows an explicit state (status from its category) and explicit position', () => {
    const t = tempTask(-2, { project_id: 1, title: 'x', state_id: 13, position: 5 }, ctx())
    expect(t).toMatchObject({ state_id: 13, status: 'done', position: 5, completed_at: NOW })
  })
  it('maps a status to the first state of its category', () => {
    expect(tempTask(-3, { project_id: 1, title: 'x', status: 'in_progress' }, ctx()).state_id).toBe(12)
    expect(tempTask(-3, { project_id: 2, title: 'x' }, ctx()).state_id).toBe(20)
  })
  it('keeps given properties', () => {
    const t = tempTask(-4, { project_id: 1, title: 'x', parent_id: 9, assignee_id: 3, label_ids: [1], fields: { 5: 'a' }, due_date: '2026-10-10', priority: 'high' }, ctx())
    expect(t).toMatchObject({ parent_id: 9, assignee_id: 3, label_ids: [1], fields: { 5: 'a' }, due_date: '2026-10-10', priority: 'high' })
  })
})

describe('mergePatch', () => {
  it('folds queued edits: later wins, custom fields merge', () => {
    let p = mergePatch(null, { title: 'a', fields: { 1: 'x' } })
    p = mergePatch(p, { priority: 'high', fields: { 2: 'y' } })
    p = mergePatch(p, { title: 'b', fields: { 1: 'z' } })
    expect(p).toEqual({ title: 'b', priority: 'high', fields: { 1: 'z', 2: 'y' } })
    expect(mergePatch({ title: 'a' }, { state_id: 3 })).toEqual({ title: 'a', state_id: 3 })
  })
})

describe('matchesPending', () => {
  const input: TaskCreate = { project_id: 1, title: ' Hello ' }
  it('needs mine + same project, parent and title', () => {
    expect(matchesPending(task(50, { title: 'Hello' }), input, 7)).toBe(true)
    expect(matchesPending(task(50, { title: 'Hello', created_by: 8 }), input, 7)).toBe(false)
    expect(matchesPending(task(50, { title: 'Hello', project_id: 2 }), input, 7)).toBe(false)
    expect(matchesPending(task(50, { title: 'Hello', parent_id: 3 }), input, 7)).toBe(false)
    expect(matchesPending(task(50, { title: 'Hello' }), input, null)).toBe(false)
  })
})

describe('swapTemp (reconcile with the POST answer)', () => {
  const temp = tempTask(-1, { project_id: 1, title: 'New' }, ctx())
  const real = task(50, { title: 'New', seq: 12 })

  it('replaces the placeholder in place (POST first, no echo yet)', () => {
    const out = swapTemp([task(1), temp, task(2)], -1, real)
    expect(out.map(t => t.id)).toEqual([1, 50, 2])
  })
  it('echo arrived first: no duplicate, the newer copy stays', () => {
    const echoNewer = { ...real, title: 'Renamed elsewhere', updated_at: '2026-10-03 12:00:05' }
    const out = swapTemp([temp, task(1), echoNewer], -1, real)
    expect(out.map(t => t.id)).toEqual([50, 1])
    expect(out[0].title).toBe('Renamed elsewhere')
    const same = swapTemp([task(1), real, temp], -1, { ...real, title: 'From POST' })
    expect(same.map(t => t.id)).toEqual([1, 50])
    expect(same[1].title).toBe('From POST') // same updated_at: the POST answer wins
  })
  it('re-points sub-task placeholders to the real parent', () => {
    const child = tempTask(-2, { project_id: 1, title: 'Child', parent_id: -1 }, ctx())
    const out = swapTemp([temp, child], -1, real)
    expect(out.find(t => t.id === -2)?.parent_id).toBe(50)
  })
  it('appends when the placeholder is already gone (e.g. replaced by a snapshot)', () => {
    expect(swapTemp([task(1)], -1, real).map(t => t.id)).toEqual([1, 50])
  })
})

describe('mergeSnapshot (refetch while a create is in flight)', () => {
  const input: TaskCreate = { project_id: 1, title: 'New' }
  const temp = tempTask(-1, input, ctx())
  it('keeps placeholders and holds back the unknown server copy', () => {
    const { tasks, held } = mergeSnapshot([task(1), task(50, { title: 'New' })], [task(1), temp], [input], 7)
    expect(tasks.map(t => t.id)).toEqual([1, -1])
    expect(held.map(t => t.id)).toEqual([50])
  })
  it('does not hold back tasks already known, or other people’s tasks', () => {
    const { tasks, held } = mergeSnapshot([task(1, { title: 'New' }), task(51, { title: 'New', created_by: 8 })], [task(1), temp], [input], 7)
    expect(tasks.map(t => t.id)).toEqual([1, 51, -1])
    expect(held).toEqual([])
  })
  it('is a plain copy without pending creates', () => {
    const snap = [task(1)]
    expect(mergeSnapshot(snap, [temp], [], 7)).toEqual({ tasks: snap, held: [] })
  })
})

describe('createsUnder (removing a parent with sub-task creates in flight)', () => {
  it('finds creates under removed tasks, including creates under those creates', () => {
    const pending = new Map<number, { parent_id?: number | null }>([[-1, { parent_id: 10 }], [-2, { parent_id: -1 }], [-3, { parent_id: 11 }], [-4, {}]])
    expect(createsUnder(pending, new Set([10])).sort((a, b) => a - b)).toEqual([-2, -1])
    expect(createsUnder(pending, new Set([-1]))).toEqual([-2])
    expect(createsUnder(pending, new Set([99]))).toEqual([])
  })
})

describe('clampTitle', () => {
  it('counts characters like the server, not UTF-16 units', () => {
    const emoji = '😀'.repeat(250)
    expect([...clampTitle(emoji)]).toHaveLength(200)
    expect(clampTitle('short')).toBe('short')
  })
})
