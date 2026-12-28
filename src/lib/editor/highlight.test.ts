import { common, createLowlight } from 'lowlight'
import { describe, expect, it, vi } from 'vitest'
import { cachedHighlighter } from './highlight'

const code = Array.from({ length: 30 }, (_, i) => `const value${i} = await load(${i}) // note`).join('\n')

describe('cachedHighlighter', () => {
  it('highlights each text once', () => {
    const base = createLowlight(common)
    const spy = vi.spyOn(base, 'highlight')
    const cached = cachedHighlighter(base)
    const tree = cached.highlight('javascript', 'let a = 1')
    expect(cached.highlight('javascript', 'let a = 1')).toBe(tree)
    expect(cached.highlight('typescript', 'let a = 1')).not.toBe(tree)
    expect(spy.mock.calls.map(c => c[0])).toEqual(['javascript', 'typescript'])
  })

  it('keeps the detected language while a longer block is edited, and detects again after a rewrite', () => {
    const base = createLowlight(common)
    const detect = vi.spyOn(base, 'highlightAuto')
    const cached = cachedHighlighter(base)
    const first = cached.highlightAuto(code)
    let text = code
    for (const c of ' // more') { text += c; expect(cached.highlightAuto(text).data?.language).toBe(first.data?.language) }
    expect(detect).toHaveBeenCalledTimes(1)
    cached.highlightAuto('SELECT id, name FROM members WHERE role = 1;\n'.repeat(12))
    cached.highlightAuto(`${code}\n${code}`)
    expect(detect).toHaveBeenCalledTimes(3)
  })

  it('does again what was rendered before the grammars loaded', () => {
    const base = createLowlight()
    const cached = cachedHighlighter(base)
    expect(cached.highlightAuto(code).children).toHaveLength(0)
    cached.register(common)
    expect(cached.highlightAuto(code).children.length).toBeGreaterThan(0)
  })
})
