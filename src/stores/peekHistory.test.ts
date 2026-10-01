import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

/*
 * Task panel ↔ browser history (stores/workspace.ts) against a small in-memory history: pushState
 * drops forward entries, go() / back() land asynchronously with a popstate, like browsers do.
 */
type Entry = { state: unknown; hash: string }
class FakeBrowser {
  entries: Entry[]
  index = 0
  listeners: (() => void)[] = []
  constructor(hash: string) { this.entries = [{ state: null, hash }] }
  get current() { return this.entries[this.index] }
  history = {
    get state() { return browser.current.state },
    get length() { return browser.entries.length },
    pushState: (state: unknown, _: string, url: string) => {
      this.entries = [...this.entries.slice(0, this.index + 1), { state: structuredClone(state), hash: url }]
      this.index++
    },
    replaceState: (state: unknown, _: string, url: string) => { this.entries[this.index] = { state: structuredClone(state), hash: url } },
    go: (delta: number) => { setTimeout(() => this.traverse(delta)) },
    back: () => this.history.go(-1),
  }
  traverse(delta: number) {
    const next = Math.max(0, Math.min(this.entries.length - 1, this.index + delta))
    if (next === this.index) return
    this.index = next
    this.listeners.forEach(l => l())
  }
  /** Typing / pasting a hash into the address bar: a new entry without state, then popstate. */
  typeHash(hash: string) {
    this.entries = [...this.entries.slice(0, this.index + 1), { state: null, hash }]
    this.index++
    this.listeners.forEach(l => l())
  }
}
let browser: FakeBrowser

const settle = () => new Promise(r => setTimeout(r, 5))
const memoryStorage = () => { const m = new Map<string, string>(); return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => { m.set(k, v) }, removeItem: (k: string) => { m.delete(k) } } }

async function boot(hash: string) {
  browser = new FakeBrowser(hash)
  vi.resetModules()
  vi.stubGlobal('location', { get hash() { return browser.current.hash }, origin: 'http://test', pathname: '/' })
  vi.stubGlobal('history', browser.history)
  vi.stubGlobal('localStorage', memoryStorage())
  vi.stubGlobal('sessionStorage', memoryStorage())
  vi.stubGlobal('document', { createElement: () => ({}), documentElement: { classList: { toggle: () => {} } }, addEventListener: () => {}, querySelector: () => null, hidden: false, title: '' })
  vi.stubGlobal('window', { addEventListener: (type: string, fn: () => void) => { if (type === 'popstate') browser.listeners.push(fn) }, removeEventListener: () => {}, location: globalThis.location })
  const ws = await import('@/stores/workspace')
  await settle()
  return ws
}
const hashes = () => browser.entries.map(e => e.hash)

beforeEach(() => { vi.useRealTimers() })
afterEach(() => { vi.unstubAllGlobals() })

describe('task panel history', () => {
  it('open pushes, sub-task pushes, Back returns to the parent, close unwinds everything', async () => {
    const { peekTaskId } = await boot('#/p/1/list')
    peekTaskId.value = 4; await settle()
    peekTaskId.value = 5; await settle()
    expect(browser.current).toEqual({ state: { peek: 2 }, hash: '#/p/1/list?task=5' })
    browser.history.back(); await settle()
    expect(peekTaskId.value).toBe(4)
    peekTaskId.value = null; await settle()
    expect(browser.current.hash).toBe('#/p/1/list')
    expect(peekTaskId.value).toBeNull()
  })

  it('prev / next replaces the entry instead of stacking one per step', async () => {
    const { peekTaskId, stepTask } = await boot('#/p/1/list')
    peekTaskId.value = 4; await settle()
    stepTask(5); await settle()
    stepTask(6); await settle()
    expect(hashes()).toEqual(['#/p/1/list', '#/p/1/list?task=6'])
    peekTaskId.value = null; await settle()
    expect(browser.current.hash).toBe('#/p/1/list')
  })

  it('stepping onto the task that is already open does not turn the next open into a step', async () => {
    const { peekTaskId, stepTask } = await boot('#/inbox')
    peekTaskId.value = 5; await settle()
    stepTask(5); await settle() // j at the end of the list: same task, nothing changes
    peekTaskId.value = 4; await settle() // open the parent from the panel
    expect(hashes()).toEqual(['#/inbox', '#/inbox?task=5', '#/inbox?task=4'])
    browser.history.back(); await settle()
    expect(peekTaskId.value).toBe(5)
  })

  it('a pasted task link without a view can be closed (it does not bounce back open)', async () => {
    const { peekTaskId } = await boot('#/')
    browser.typeHash('#/p/1?task=4'); await settle()
    expect(peekTaskId.value).toBe(4)
    expect(browser.current.hash).toBe('#/p/1/list?task=4')
    peekTaskId.value = null; await settle(); await settle()
    expect(peekTaskId.value).toBeNull()
    expect(browser.current.hash).toBe('#/p/1/list')
  })

  it('a fresh landing on a task link gets a task-less entry underneath', async () => {
    const { peekTaskId } = await boot('#/p/2?task=9')
    expect(hashes()).toEqual(['#/p/2/list', '#/p/2/list?task=9'])
    browser.history.back(); await settle()
    expect(peekTaskId.value).toBeNull()
    expect(browser.current.hash).toBe('#/p/2/list')
  })

  it('leaves non-task hashes such as #/login alone on popstate', async () => {
    await boot('#/')
    browser.typeHash('#/login'); await settle()
    expect(browser.current.hash).toBe('#/login')
  })

  it('closing a panel opened by navigation (no entries of its own) replaces instead of going back', async () => {
    const { peekTaskId, openTaskInProject } = await boot('#/inbox')
    openTaskInProject({ id: 7, project_id: 3 }); await settle()
    expect(browser.current.hash).toBe('#/p/3/list?task=7')
    peekTaskId.value = null; await settle()
    expect(hashes()).toEqual(['#/inbox', '#/p/3/list'])
  })
})
