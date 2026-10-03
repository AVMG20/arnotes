import { describe, expect, it, vi } from 'vitest'
import { collapseOut, expandIn, listMotion, reveal } from './motion'

/** A stand-in element: `animate` records calls and returns an Animation whose onfinish we fire by hand. */
function fakeEl(height = 36) {
  const anims: { onfinish: (() => void) | null; oncancel: (() => void) | null; cancel: () => void }[] = []
  const el = {
    offsetHeight: height, style: { overflow: '' }, getBoundingClientRect: () => ({ height: height / 2 }),
    animate: vi.fn(() => {
      // Like browsers: cancel() stops the effect now, the cancel event arrives later.
      const a = { onfinish: null as (() => void) | null, oncancel: null as (() => void) | null, cancel: () => queueMicrotask(() => a.oncancel?.()) }
      anims.push(a)
      return a
    }),
  }
  return { el: el as unknown as HTMLElement, anims, animate: el.animate }
}
const tick = () => new Promise<void>(r => queueMicrotask(r))

describe('collapseOut', () => {
  it('animates, then calls done and restores overflow', () => {
    const { el, anims } = fakeEl()
    const done = vi.fn()
    collapseOut(el, done)
    expect(el.style.overflow).toBe('hidden')
    expect(done).not.toHaveBeenCalled()
    anims[0].onfinish?.()
    expect(done).toHaveBeenCalledOnce()
    expect(el.style.overflow).toBe('')
  })
  it('skips tall blocks', () => {
    const { el, animate } = fakeEl(2000)
    const done = vi.fn()
    collapseOut(el, done)
    expect(animate).not.toHaveBeenCalled()
    expect(done).toHaveBeenCalledOnce()
  })
  it('a second run cancels the first; overflow ends as it was (cancel reports late)', async () => {
    const { el, anims, animate } = fakeEl()
    el.style.overflow = 'auto'
    const first = vi.fn(), second = vi.fn()
    collapseOut(el, first)
    expandIn(el, second)
    // The replacement starts from the interrupted height, not from zero.
    expect((animate.mock.calls[1] as unknown as [Keyframe[]])[0][0].height).toBe('18px')
    await tick()
    expect(first).toHaveBeenCalledOnce()
    expect(el.style.overflow).toBe('hidden')
    anims[1].onfinish?.()
    expect(second).toHaveBeenCalledOnce()
    expect(el.style.overflow).toBe('auto')
  })
})

describe('listMotion', () => {
  it('does nothing until armed', async () => {
    const m = listMotion()
    const { el, animate } = fakeEl()
    const done = vi.fn()
    m.onLeave(el, done)
    expect(done).toHaveBeenCalledOnce()
    await tick()
    expect(animate).not.toHaveBeenCalled()
  })
  it('animates a few rows right after arm()', async () => {
    const m = listMotion()
    m.arm()
    const rows = [fakeEl(), fakeEl()]
    for (const r of rows) m.onLeave(r.el, () => {})
    await tick()
    for (const r of rows) expect(r.animate).toHaveBeenCalledOnce()
  })
  it('skips the animation when a big batch changes at once', async () => {
    const m = listMotion({ maxBatch: 2 })
    m.arm()
    const rows = [fakeEl(), fakeEl(), fakeEl()]
    const dones = rows.map(() => vi.fn())
    rows.forEach((r, i) => m.onLeave(r.el, dones[i]))
    await tick()
    for (const r of rows) expect(r.animate).not.toHaveBeenCalled()
    for (const d of dones) expect(d).toHaveBeenCalledOnce()
  })
})

describe('reveal', () => {
  it('skips the animation when many blocks open at once', async () => {
    const rows = [fakeEl(), fakeEl(), fakeEl(), fakeEl()]
    for (const r of rows) reveal.onEnter(r.el, () => {})
    await tick()
    for (const r of rows) expect(r.animate).not.toHaveBeenCalled()
  })
})
