import { vi } from 'vitest'
import type { Task } from '@/lib/types'

/*
 * Store tests without a DOM or a server: a fresh stores/workspace.ts with a fake fetch whose answers
 * the test releases one by one, so echoes, refetches, edits and deletes can land in any order.
 */
export interface Call { method: string; path: string; body: Record<string, unknown> | undefined; answer: (status: number, body?: unknown) => void }
export let calls: Call[] = []
export const toastError = vi.fn()

export const NOW = '2026-10-03 12:00:00'
export const task = (id: number, extra: Partial<Task> = {}): Task => ({
  id, project_id: 1, seq: id, parent_id: null, title: `Task ${id}`, description: '', status: 'todo', priority: 'none',
  assignee_id: null, start_date: null, due_date: null, position: id * 1024, label_ids: [], fields: {},
  created_by: 7, created_at: NOW, updated_at: NOW, completed_at: null, state_id: 10, ...extra,
})
export const tick = () => new Promise(r => setTimeout(r, 0))
const memoryStorage = () => { const m = new Map<string, string>(); return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => { m.set(k, v) }, removeItem: (k: string) => { m.delete(k) } } }

export async function boot(tasks: Task[] = [task(1), task(2)]) {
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
export function call(method: string, path: string) {
  const i = calls.findIndex(c => c.method === method && c.path === path)
  if (i === -1) throw new Error(`no ${method} ${path} in ${calls.map(c => `${c.method} ${c.path}`).join(', ')}`)
  return calls.splice(i, 1)[0]
}
export const ids = (ws: { data: { value: { tasks: Task[] } } }) => ws.data.value.tasks.map(t => t.id)

export const cleanup = () => { vi.unstubAllGlobals(); vi.doUnmock('vue-sonner') }
