import { describe, expect, it } from 'vitest'
import { timeUntil } from './meta'

describe('timeUntil', () => {
  const now = Date.parse('2026-09-30T12:00:00Z')
  it('counts down in the largest whole unit', () => {
    expect(timeUntil('2026-10-07 12:00:00', now)).toBe('in 7d')
    expect(timeUntil('2026-10-01 11:00:00', now)).toBe('in 23h')
    expect(timeUntil('2026-09-30 12:30:00', now)).toBe('in 30m')
    expect(timeUntil('2026-09-30 12:00:10', now)).toBe('in 1m')
  })
  it('says expired once the time has passed', () => {
    expect(timeUntil('2026-09-30 12:00:00', now)).toBe('expired')
    expect(timeUntil('2026-09-29 00:00:00', now)).toBe('expired')
  })
})
