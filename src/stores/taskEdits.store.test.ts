import { afterEach, describe, expect, it, vi } from 'vitest'
import { effect, isReactive } from 'vue'
import { boot, call, calls, cleanup, ids, task, tick, toastError } from './storeHarness'

/* Edits, deletes, undo and snapshots crossing each other in stores/workspace.ts. */
afterEach(cleanup)

const LATER = '2026-10-03 12:00:05'
type Store = Awaited<ReturnType<typeof boot>>
/** What GET /workspace would answer with these tasks. */
const snapshot = (ws: Store, tasks: ReturnType<typeof task>[], extra: object = {}) => ({ ...structuredClone(ws.data.value), tasks, ...extra })
const shown = (ws: Store, id: number) => ws.taskById.value.get(id)

describe('updateTask', () => {
  it('sends edits of one task one after the other and keeps both on screen', async () => {
    const ws = await boot()
    const a = ws.updateTask(1, { title: 'A' })
    const b = ws.updateTask(1, { priority: 'high' })
    expect(calls.filter(c => c.method === 'PATCH')).toHaveLength(1)
    call('PATCH', '/tasks/1').answer(200, task(1, { title: 'A' })) // knows nothing of the priority yet
    await a
    expect(shown(ws, 1)).toMatchObject({ title: 'A', priority: 'high' })
    const second = call('PATCH', '/tasks/1')
    expect(second.body).toEqual({ priority: 'high' })
    second.answer(200, task(1, { title: 'A', priority: 'high' }))
    await b
    expect(shown(ws, 1)).toMatchObject({ title: 'A', priority: 'high' })
  })

  it('a failed edit is rolled back without undoing a later one', async () => {
    const ws = await boot()
    const a = ws.updateTask(1, { title: 'A' })
    const b = ws.updateTask(1, { priority: 'high' })
    call('PATCH', '/tasks/1').answer(400, { error: 'No' })
    expect(await a).toBeUndefined()
    expect(shown(ws, 1)).toMatchObject({ title: 'Task 1', priority: 'high' })
    call('PATCH', '/tasks/1').answer(200, task(1, { priority: 'high' }))
    await b
    expect(shown(ws, 1)).toMatchObject({ title: 'Task 1', priority: 'high' })
    expect(toastError).toHaveBeenCalledTimes(1)
  })

  it('an answer does not bring back a task deleted meanwhile', async () => {
    const ws = await boot()
    const edit = ws.updateTask(1, { title: 'A' })
    const del = ws.deleteTasks([1])
    call('PATCH', '/tasks/1').answer(200, task(1, { title: 'A' }))
    await edit
    ws.applyRemoteTask(task(1, { title: 'A', updated_at: LATER }), true) // its echo
    expect(ids(ws)).toEqual([2])
    call('DELETE', '/tasks/1').answer(204)
    await del
    expect(ids(ws)).toEqual([2])
  })

  it('applies my other tab\'s edit made in the same second, but not the echo of my own', async () => {
    const ws = await boot()
    ws.applyRemoteTask(task(1, { title: 'Other tab' }), true)
    expect(shown(ws, 1)?.title).toBe('Other tab')
    const p = ws.updateTask(1, { title: 'One' })
    call('PATCH', '/tasks/1').answer(200, task(1, { title: 'One' }))
    await p
    ws.applyRemoteTask(task(1, { title: 'Older echo' }), true)
    expect(shown(ws, 1)?.title).toBe('One')
  })
})

describe('snapshots', () => {
  it('an older answer never replaces a newer one', async () => {
    const ws = await boot()
    const first = ws.refresh(), second = ws.refresh()
    const a = call('GET', '/workspace'), b = call('GET', '/workspace')
    b.answer(200, snapshot(ws, [task(1, { title: 'New', updated_at: LATER })]))
    await second
    a.answer(200, snapshot(ws, [task(1, { title: 'Old' }), task(2)]))
    await first
    expect(ids(ws)).toEqual([1])
    expect(shown(ws, 1)?.title).toBe('New')
  })

  it('keeps what happened while it was on the wire: edits, answered edits, deletes, new tasks', async () => {
    const ws = await boot([task(1), task(2), task(3), task(4, { parent_id: 3 })])
    const pending = ws.updateTask(1, { title: 'Editing' })
    const answered = ws.updateTask(2, { title: 'Saved' })
    const refresh = ws.refresh()
    call('PATCH', '/tasks/2').answer(200, task(2, { title: 'Saved' }))
    await answered
    ws.removeRemoteTask(3) // takes its sub-task along
    ws.applyRemoteTask(task(9, { title: 'Created meanwhile' }))
    call('GET', '/workspace').answer(200, snapshot(ws, [task(1), task(2), task(3), task(4, { parent_id: 3 })]))
    await refresh
    expect(ids(ws)).toEqual([1, 2, 9])
    expect(shown(ws, 1)?.title).toBe('Editing')
    expect(shown(ws, 2)?.title).toBe('Saved')
    // …and a failing edit falls back to the snapshot's version.
    call('PATCH', '/tasks/1').answer(500)
    await pending
    expect(shown(ws, 1)?.title).toBe('Task 1')
  })

  it('a failing background refetch keeps the page; a failing first load reports', async () => {
    const ws = await boot()
    const p = ws.refresh()
    call('GET', '/workspace').answer(502)
    await p
    expect(ws.loadError.value).toBe('')
    expect(ids(ws)).toEqual([1, 2])
    ws.data.value = { ...ws.data.value, group: { id: 0, name: '', role: 'Member' }, tasks: [] }
    const q = ws.refresh()
    call('GET', '/workspace').answer(502)
    await q
    expect(ws.loadError.value).toBe('Request failed (502)')
  })

  it('an ended session leaves nothing behind and ignores answers still on the wire', async () => {
    const ws = await boot()
    const late = ws.refresh()
    const lateCall = call('GET', '/workspace')
    const p = ws.refresh()
    call('GET', '/workspace').answer(401)
    await p
    expect(ws.me.value).toBeNull()
    lateCall.answer(200, snapshot(ws, [task(1)], { group: { id: 1, name: 'G', role: 'Admin' } }))
    await late
    expect(ws.data.value.tasks).toEqual([])
    expect(ws.data.value.group.id).toBe(0)
  })

  it('another workspace resets the filters and gets no tasks of the old one', async () => {
    const ws = await boot()
    ws.filters.assignees = [7]; ws.filters.search = 'x'
    const created = ws.createTask({ project_id: 1, title: 'New' })
    const p = ws.refresh()
    ws.applyRemoteTask(task(5)) // an event of the old workspace
    call('GET', '/workspace').answer(200, snapshot(ws, [task(20, { project_id: 2 })], { group: { id: 2, name: 'H', role: 'Member' }, projects: [{ id: 2, name: 'Q', identifier: 'Q' }] }))
    await p
    expect(ids(ws)).toEqual([20])
    expect(ws.filters).toMatchObject({ assignees: [], search: '' })
    call('POST', '/tasks').answer(200, task(50, { title: 'New' }))
    expect(await created).toBeUndefined()
    expect(ids(ws)).toEqual([20])
  })

  it('closes the panel of a task that is gone', async () => {
    const ws = await boot()
    ws.peekTaskId.value = 2
    const p = ws.refresh()
    call('GET', '/workspace').answer(200, snapshot(ws, [task(1)]))
    await p
    expect(ws.peekTaskId.value).toBeNull()
  })

  it('unchanged parts keep their objects, so nothing that reads them re-runs', async () => {
    const ws = await boot()
    let runs = 0
    effect(() => { void ws.viewTasks.value; void ws.memberById.value; void ws.projectById.value; void ws.subtasksOf(1); runs++ })
    const before = ws.data.value.tasks
    const p = ws.refresh()
    call('GET', '/workspace').answer(200, snapshot(ws, [task(1), task(2)]))
    await p
    expect(ws.data.value.tasks).toBe(before)
    ws.applyRemoteTask(task(8, { project_id: 3 })) // another project's task
    await tick()
    expect(runs).toBe(1)
    expect(isReactive(ws.subtasksOf(1))).toBe(false)
  })
})

describe('deleteTasks', () => {
  it('deletes a parent and its selected sub-task as one, and undo restores the parent only', async () => {
    const ws = await boot([task(1), task(2, { parent_id: 1 }), task(3, { parent_id: 2 })])
    const { toast } = await import('vue-sonner')
    const p = ws.deleteTasks([2, 1])
    expect(ids(ws)).toEqual([]) // all levels
    expect(calls.map(c => c.path)).toEqual(['/tasks/1'])
    call('DELETE', '/tasks/1').answer(204)
    expect(await p).toEqual([1])
    const [message, options] = vi.mocked(toast).mock.calls.at(-1)! as unknown as [string, { action: { onClick: () => void } }]
    expect(message).toBe('Deleted 2 tasks')
    options.action.onClick()
    expect(calls.filter(c => c.path.endsWith('/restore')).map(c => c.path)).toEqual(['/tasks/1/restore'])
  })

  it('each undo toast undoes its own change', async () => {
    const ws = await boot()
    const { toast } = await import('vue-sonner')
    const first = vi.fn(), second = vi.fn()
    ws.offerUndo('One', first)
    ws.offerUndo('Two', second)
    const click = (n: number) => (vi.mocked(toast).mock.calls[n] as unknown as [string, { action: { onClick: () => void } }])[1].action.onClick()
    click(0); click(0)
    expect(first).toHaveBeenCalledTimes(1)
    expect(second).not.toHaveBeenCalled()
    click(1)
    expect(second).toHaveBeenCalledTimes(1)
  })
})
