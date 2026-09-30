import { describe, expect, it } from 'vitest'
import { normalizeHex } from './color'

describe('normalizeHex', () => {
  it('accepts #rrggbb with or without #', () => {
    expect(normalizeHex('#FF5f3d')).toBe('#ff5f3d')
    expect(normalizeHex(' 3b82f6 ')).toBe('#3b82f6')
  })
  it('rejects everything else', () => {
    for (const bad of ['', '#fff', '#12345', '#1234567', '#gggggg', 'red', '##123456']) expect(normalizeHex(bad)).toBeNull()
  })
})
