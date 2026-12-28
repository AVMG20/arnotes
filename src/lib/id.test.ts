import { afterEach, expect, it, vi } from 'vitest'
import { newId } from './id'

afterEach(() => vi.unstubAllGlobals())
it('makes a UUID v4 without crypto.randomUUID (plain http)', () => {
  const { crypto } = globalThis
  vi.stubGlobal('crypto', { getRandomValues: crypto.getRandomValues.bind(crypto) })
  const ids = [newId(), newId()]
  for (const id of ids) expect(id).toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/)
  expect(ids[0]).not.toBe(ids[1])
})
