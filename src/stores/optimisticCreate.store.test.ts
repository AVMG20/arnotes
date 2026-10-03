import { afterEach, describe, expect, it, vi } from 'vitest'
import type { Task } from '@/lib/types'

/*
 * Optimistic creates end to end in stores/workspace.ts (pure rules: lib/optimisticCreate.test.ts):
 * a fake fetch whose answers the test releases one by one, so echoes, refetches, edits and deletes
 * can land before or after the POST answers.
 */
interface Call { method: string; path: string; body: Record<string, unknown> | undefined; answer: (status: number, body?: unknown) => void }
let calls: Call[] = []
const toastError = vi.fn()

const NOW = '2026-10-03 12:00:00'
const task = (id: number, extra: Partial<Task> = {}): Task => ({
  id, project_id: 1, seq: id, parent_id: null, title: `Task ${id}`, description: '', status: 'todo', priority: 'none',
  assignee_id: null, start_date: null, due_date: null, position: id * 1024, label_ids: [], fields: {},
  created_by: 7, created_at: NOW, updated_at: NOW, completed_at: null, state_id: 10, ...extra,
})
const tick = () => new Promise(r => setTimeout(r, 0))
const memoryStorage = () => { const m = new Map<string, string>(); return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => { m.set(k, v) }, removeItem: (k: string) => { m.delete(k) } } }

async function boot(tasks: Task[] = [task(1), task(2)]) {
  calls = []
  toastError.mockReset()
  vi.resetModules()
  vi.doMock('vue-sonner', () => ({ toast: Object.assign(vi.fn(), { error: toastError, success: vi.fn(), warning: vi.fn(), dismiss: vi.fn() }) }))
  vi.stubGlobal('location', { hash: '#/p/1/board', origin: 'http://test', pathname: '/' })
  vi.stubGlobal('history', { state: null, pushState: () => {}, replaceState: () => {}, go: () => {}, back: () => {} })
  vi.stubGlobal('localStorage', memoryStorage())
  vi.stubGlobal('sessionStorage', memoryStorage())
  vi.stubGlobal('document', { createElement: () => ({}), documentElement: { classList: { toggle: () => {} } }, addEventListener: () => {}, querySelector: () => null, hidden: false, title: '' })
  vi.stubGlobal('window', { addEventListener: () => {}, removeEventListener: () => {}, location: globalThis.location })
  vi.stubGlobal('fetch', (url: string, init?: RequestInit) => new Promise(resolve => {
    calls.push({
      method: init?.method ?? 'GET', path: url.replace(/^\/api/, ''), body: typeof init?.body === 'string' ? JSON.parse(init.body) : undefined,
      answer: (status, body) => resolve({ ok: status < 400, status, json: async () => body ?? {} }),
    })
  }))
  const ws = await import('@/stores/workspace')
  ws.me.value = { id: 7, name: 'Me', email: 'me@x', color: '#000', role: 'Admin' } as never
  ws.data.value = {
    group: { id: 1, name: 'G', role: 'Admin' }, projects: [{ id: 1, name: 'P', identifier: 'P' } as never], members: [], labels: [], fields: [], project_members: [],
    states: [{ id: 10, project_id: 1, name: 'Todo', color: '', category: 'unstarted', position: 1 }], tasks,
  }
  return ws
}
/** The first unanswered call matching method + path. */
function call(method: string, path: string) {
  const i = calls.findIndex(c => c.method === method && c.path === path)
  if (i === -1) throw new Error(`no ${method} ${path} in ${calls.map(c => `${c.method} ${c.path}`).join(', ')}`)
  return calls.splice(i, 1)[0]
}
const ids = (ws: { data: { value: { tasks: Task[] } } }) => ws.data.value.tasks.map(t => t.id)

afterEach(() => { vi.unstubAllGlobals(); vi.doUnmock('vue-sonner') })

describe('optimistic createTask', () => {
  it('shows a placeholder at once and swaps in the server task', async () => {
    const ws = await boot()
    const p = ws.createTask({ project_id: 1, title: 'New' })
    expect(ids(ws)).toEqual([1, 2, p.tempId])
    expect(ws.taskById.value.get(p.tempId)?.title).toBe('New')
    call('POST', '/tasks').answer(200, task(50, { title: 'New' }))
    expect((await p)?.id).toBe(50)
    expect(ids(ws)).toEqual([1, 2, 50])
    expect(ws.taskById.value.has(p.tempId)).toBe(false)
  })

  it('my echo before the POST answers is held back: never two copies', async () => {
    const ws = await boot()
    const p = ws.createTask({ project_id: 1, title: 'New' })
    ws.applyRemoteTask(task(50, { title: 'New' }), true)
    expect(ids(ws)).toEqual([1, 2, p.tempId])
    call('POST', '/tasks').answer(200, task(50, { title: 'New' }))
    await p
    expect(ids(ws)).toEqual([1, 2, 50])
    ws.applyRemoteTask(task(50, { title: 'New' }), true) // late duplicate echo
    expect(ids(ws)).toEqual([1, 2, 50])
  })

  it('a refetch while creating keeps the placeholder and holds the server copy', async () => {
    const ws = await boot()
    const p = ws.createTask({ project_id: 1, title: 'New' })
    const r = ws.refresh()
    await tick()
    call('GET', '/workspace').answer(200, { ...ws.data.value, tasks: [task(1), task(2), task(50, { title: 'New' })] })
    await r
    expect(ids(ws)).toEqual([1, 2, p.tempId])
    call('POST', '/tasks').answer(200, task(50, { title: 'New' }))
    await p
    expect(ids(ws)).toEqual([1, 2, 50])
  })

  it('edits to the placeholder show at once and are replayed as one PATCH', async () => {
    const ws = await boot()
    const p = ws.createTask({ project_id: 1, title: 'New' })
    void ws.updateTask(p.tempId, { title: 'Renamed' })
    void ws.updateTask(p.tempId, { priority: 'high' })
    expect(ws.taskById.value.get(p.tempId)).toMatchObject({ title: 'Renamed', priority: 'high' })
    call('POST', '/tasks').answer(200, task(50, { title: 'New' }))
    await p
    const patch = call('PATCH', '/tasks/50')
    expect(patch.body).toEqual({ title: 'Renamed', priority: 'high' })
    expect(ws.taskById.value.get(50)).toMatchObject({ title: 'Renamed', priority: 'high' })
    patch.answer(200, task(50, { title: 'Renamed', priority: 'high', updated_at: '2026-10-03 12:00:01' }))
  })

  it('a failed create removes the placeholder with an error toast', async () => {
    const ws = await boot()
    const p = ws.createTask({ project_id: 1, title: 'New' })
    ws.peekTaskId.value = p.tempId
    call('POST', '/tasks').answer(500, { error: 'Nope' })
    expect(await p).toBeUndefined()
    expect(ids(ws)).toEqual([1, 2])
    expect(ws.peekTaskId.value).toBeNull()
    expect(toastError).toHaveBeenCalledWith('Nope')
  })

  it('a held echo of a task deleted by someone else mid-create does not come back', async () => {
    const ws = await boot()
    const p = ws.createTask({ project_id: 1, title: 'New' })
    ws.applyRemoteTask(task(50, { title: 'New' }), true)
    ws.removeRemoteTask(50)
    call('POST', '/tasks').answer(200, task(50, { title: 'New' }))
    expect(await p).toBeUndefined()
    expect(ids(ws)).toEqual([1, 2])
  })

  it('deleting a parent while a sub-task create is in flight does not bring the orphan back', async () => {
    const ws = await boot()
    const sub = ws.createTask({ project_id: 1, title: 'Child', parent_id: 1 })
    const done = ws.deleteTasks([1])
    expect(ids(ws)).toEqual([2])
    call('DELETE', '/tasks/1').answer(204)
    await done
    call('POST', '/tasks').answer(200, task(60, { title: 'Child', parent_id: 1 }))
    expect(await sub).toBeUndefined()
    expect(ids(ws)).toEqual([2])
    call('DELETE', '/tasks/60').answer(204) // the copy that got created anyway goes to the trash too
  })

  it('a sub-task of a placeholder waits for the parent and is re-pointed', async () => {
    const ws = await boot()
    const parent = ws.createTask({ project_id: 1, title: 'Parent' })
    const child = ws.createTask({ project_id: 1, title: 'Child', parent_id: parent.tempId })
    expect(ws.taskById.value.get(child.tempId)?.parent_id).toBe(parent.tempId)
    call('POST', '/tasks').answer(200, task(50, { title: 'Parent' }))
    await parent
    expect(ws.taskById.value.get(child.tempId)?.parent_id).toBe(50)
    await tick()
    const post = call('POST', '/tasks')
    expect(post.body?.parent_id).toBe(50)
    post.answer(200, task(51, { title: 'Child', parent_id: 50 }))
    await child
    expect(ws.subtasksOf(50).map(t => t.id)).toEqual([51])
  })
})

describe('task index', () => {
  it('follows single upserts, removals and wholesale replacements', async () => {
    const ws = await boot()
    ws.applyRemoteTask(task(2, { title: 'Changed', updated_at: '2026-10-03 13:00:00' }))
    expect(ws.taskById.value.get(2)?.title).toBe('Changed')
    expect(ws.data.value.tasks.map(t => t.title)).toEqual(['Task 1', 'Changed'])
    ws.applyRemoteTask(task(3))
    expect(ws.taskById.value.get(3)?.id).toBe(3)
    ws.removeRemoteTask(1)
    expect([...ws.taskById.value.keys()]).toEqual([2, 3])
    ws.data.value = { ...ws.data.value, tasks: [task(9)] }
    expect([...ws.taskById.value.keys()]).toEqual([9])
    ws.applyRemoteTask(task(9, { title: 'Nine', updated_at: '2026-10-03 13:00:00' }))
    expect(ws.data.value.tasks).toHaveLength(1)
    expect(ws.taskById.value.get(9)?.title).toBe('Nine')
  })
})
