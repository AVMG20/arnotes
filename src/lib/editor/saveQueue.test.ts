import { afterEach, describe, expect, it, vi } from 'vitest'
import { createSaveQueue, keepaliveBatch } from './saveQueue'

interface Doc { title?: string; content?: string }
/** A server whose answers the test releases by hand. */
function setup(options: { retryable?: (e: unknown) => boolean; retryDelays?: number[] } = {}) {
  const calls: { id: number; patch: Doc; ok: () => Promise<void>; fail: (e?: unknown) => Promise<void> }[] = []
  const tick = async () => { for (let i = 0; i < 5; i++) await Promise.resolve() }
  const queue = createSaveQueue<Doc, string>({
    ...options,
    send: (id, patch) => new Promise((resolve, reject) => {
      calls.push({ id, patch, ok: () => { resolve('ok'); return tick() }, fail: (e = new Error('offline')) => { reject(e); return tick() } })
    }),
  })
  return { queue, calls }
}
afterEach(() => { vi.useRealTimers() })

describe('save queue', () => {
  it('sends one request per document at a time, then the merged newer edits', async () => {
    const { queue, calls } = setup()
    queue.save(1, { content: 'a' })
    queue.save(1, { content: 'ab' })
    queue.save(1, { title: 'T' })
    queue.save(2, { content: 'other' })
    expect(calls.map(c => [c.id, c.patch])).toEqual([[1, { content: 'a' }], [2, { content: 'other' }]])
    expect(queue.unsaved(1)).toEqual({ content: 'ab', title: 'T' })
    await calls[0].ok()
    expect(calls[2].patch).toEqual({ content: 'ab', title: 'T' })
    await calls[2].ok()
    expect(queue.unsaved(1)).toBeNull()
  })

  it('keeps a failed patch and sends it together with the next edit', async () => {
    const { queue, calls } = setup()
    queue.save(1, { title: 'New title' })
    queue.save(1, { content: 'body' })
    await calls[0].fail()
    expect(calls).toHaveLength(1)
    expect(queue.failed(1)).toBe(true)
    expect(queue.unsaved(1)).toEqual({ title: 'New title', content: 'body' })
    queue.save(1, { content: 'body 2' })
    expect(queue.failed(1)).toBe(false)
    expect(calls[1].patch).toEqual({ title: 'New title', content: 'body 2' })
    await calls[1].ok()
    expect(queue.unsaved(1)).toBeNull()
  })

  it('never lets a failed older value replace a newer edit', async () => {
    const { queue, calls } = setup()
    queue.save(1, { content: 'old' })
    queue.save(1, { content: 'new' })
    await calls[0].fail()
    queue.retry()
    expect(calls[1].patch).toEqual({ content: 'new' })
  })

  it('reports the first failure of a streak only once', async () => {
    const { queue, calls } = setup()
    const seen: unknown[] = []
    queue.onSettled(o => seen.push(o.ok || o.first))
    queue.save(1, { content: 'a' })
    await calls[0].fail()
    queue.retry(1)
    await calls[1].fail()
    queue.retry(1)
    await calls[2].ok()
    queue.save(1, { content: 'b' })
    await calls[3].fail()
    expect(seen).toEqual([true, false, true, true])
  })

  it('retries on its own while the error may pass, not after a refusal', async () => {
    vi.useFakeTimers()
    const { queue, calls } = setup({ retryDelays: [100, 500], retryable: e => (e as Error).message !== 'refused' })
    queue.save(1, { content: 'a' })
    await calls[0].fail()
    vi.advanceTimersByTime(100)
    expect(calls).toHaveLength(2)
    expect(queue.failing()).toBe(true)
    await calls[1].fail(new Error('refused'))
    vi.advanceTimersByTime(10_000)
    queue.retry()
    expect(calls).toHaveLength(2)
    expect(queue.failing()).toBe(false)
    queue.retry(1) // asked for explicitly
    expect(calls).toHaveLength(3)
  })

  it('idle waits for the request in flight, also when it fails', async () => {
    const { queue, calls } = setup()
    let idle = 0
    await queue.idle(1)
    queue.save(1, { content: 'a' })
    void queue.idle(1).then(() => { idle++ })
    await Promise.resolve()
    expect(idle).toBe(0)
    await calls[0].fail()
    expect(idle).toBe(1)
  })

  it('forgets everything on clear, including the answer still under way', async () => {
    const { queue, calls } = setup()
    const seen = vi.fn()
    queue.onSettled(seen)
    queue.save(1, { content: 'secret' })
    queue.clear()
    await calls[0].fail()
    expect(queue.allUnsaved()).toEqual([])
    expect(seen).not.toHaveBeenCalled()
  })
})

describe('keepaliveBatch', () => {
  it('keeps the bodies within the browser limit (UTF-8 bytes) and names the rest', () => {
    const { bodies, tooLarge } = keepaliveBatch([[1, { content: 'é'.repeat(40) }], [2, { content: 'x' }], [3, { content: 'y'.repeat(60) }]], 90)
    expect(tooLarge).toEqual([1])
    expect(bodies.map(b => b.id)).toEqual([2, 3])
  })
})
