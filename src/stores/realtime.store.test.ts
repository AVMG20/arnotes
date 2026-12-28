import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { nextTick } from 'vue'
import { boot, call, calls, cleanup, ids, NOW, task } from './storeHarness'

/* The socket's life in stores/realtime.ts: gaps, dead connections, workspace switches. */
class FakeSocket {
  static OPEN = 1
  static all: FakeSocket[] = []
  readyState = 0; sent: string[] = []; closed = false
  onopen?: () => void; onmessage?: (e: { data: string }) => void; onclose?: (e: { code: number }) => void; onerror?: () => void
  constructor(public url: string) { FakeSocket.all.push(this) }
  send(data: string) { this.sent.push(data) }
  close() { this.closed = true; this.readyState = 3 }
  open(groupId = 1) { this.readyState = 1; this.onopen?.(); this.receive({ type: 'hello', group_id: groupId }) }
  receive(message: object) { this.onmessage?.({ data: JSON.stringify(message) }) }
  drop(code = 1006) { this.readyState = 3; this.onclose?.({ code }) }
}
const latest = () => FakeSocket.all.at(-1)!
const refetches = () => calls.filter(c => c.path === '/workspace').length

async function connect() {
  const ws = await boot()
  const realtime = await import('@/stores/realtime')
  realtime.connectRealtime()
  return ws
}
beforeEach(() => { FakeSocket.all = []; vi.useFakeTimers(); vi.stubGlobal('WebSocket', FakeSocket) })
afterEach(() => { vi.useRealTimers(); cleanup() })

describe('realtime socket', () => {
  it('refetches after connecting (changes since the snapshot sent no event) and again after an outage', async () => {
    const ws = await connect()
    latest().open()
    vi.advanceTimersByTime(1100)
    expect(refetches()).toBe(1)
    latest().drop()
    expect(ws.connected.value).toBe(false)
    vi.advanceTimersByTime(1000)
    latest().open()
    vi.advanceTimersByTime(200)
    expect(refetches()).toBe(2)
  })

  it('replaces a connection that stopped answering', async () => {
    await connect()
    const first = latest()
    first.open()
    vi.advanceTimersByTime(25_000)
    first.receive({ type: 'pong' })
    vi.advanceTimersByTime(25_000) // ping, no answer
    expect(FakeSocket.all).toHaveLength(1)
    vi.advanceTimersByTime(25_000)
    expect(first.closed).toBe(true)
    expect(FakeSocket.all).toHaveLength(2)
  })

  it('ignores events of another workspace, and follows a switch made in another tab', async () => {
    const ws = await connect()
    const first = latest()
    first.open()
    first.receive({ type: 'task_changed', group_id: 2, actor_id: 9, task: task(77) })
    expect(ids(ws)).toEqual([1, 2])
    first.receive({ type: 'task_changed', group_id: 1, actor_id: 9, task: task(3) })
    expect(ids(ws)).toEqual([1, 2, 3])
    ws.data.value = { ...ws.data.value, group: { id: 2, name: 'Other', role: 'Admin' }, tasks: [] }
    await nextTick()
    expect(first.closed).toBe(true)
    expect(FakeSocket.all).toHaveLength(2)
    // The new socket belongs to what the server says is active; if that differs, the snapshot is refetched.
    latest().open(3)
    vi.advanceTimersByTime(1)
    expect(refetches()).toBe(1)
  })

  it('closes the panel of a task I deleted in another tab', async () => {
    const ws = await connect()
    latest().open()
    ws.peekTaskId.value = 1
    latest().receive({ type: 'task_deleted', group_id: 1, actor_id: 7, task_id: 1 })
    expect(ws.peekTaskId.value).toBeNull()
  })

  it('a steady stream of events still refetches every second', async () => {
    const ws = await connect()
    for (let i = 0; i < 25; i++) { ws.queueRefresh(); vi.advanceTimersByTime(100) }
    expect(refetches()).toBe(2)
  })
})

describe('after someone else edited a task mid-PATCH', () => {
  it('reloads that task only', async () => {
    vi.useRealTimers()
    const ws = await boot()
    const p = ws.updateTask(1, { title: 'Mine' })
    ws.applyRemoteTask(task(1, { priority: 'high' }))
    call('PATCH', '/tasks/1').answer(200, task(1, { title: 'Mine' }))
    await p
    expect(calls.map(c => c.path)).toEqual(['/tasks/1'])
    call('GET', '/tasks/1').answer(200, task(1, { title: 'Mine', priority: 'high', updated_at: NOW }))
    await vi.waitFor(() => expect(ws.taskById.value.get(1)?.priority).toBe('high'))
  })
})
