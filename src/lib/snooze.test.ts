import { describe, expect, it } from 'vitest'
import { fromServer, snoozeLabel, snoozeOnDay, snoozeUntil } from './snooze'

// Local times (the test runner's zone): Friday 2026-10-02 14:20.
const fri = new Date(2026, 9, 2, 14, 20)

describe('snoozeUntil', () => {
  it('later today is three hours out', () => {
    expect(snoozeUntil('later', fri).getTime() - fri.getTime()).toBe(3 * 3600_000)
  })
  it('tomorrow is 09:00 the next day', () => {
    expect(snoozeUntil('tomorrow', fri)).toEqual(new Date(2026, 9, 3, 9, 0))
    // Across a month end.
    expect(snoozeUntil('tomorrow', new Date(2026, 9, 31, 23, 59))).toEqual(new Date(2026, 10, 1, 9, 0))
  })
  it('next week is the coming Monday 09:00, a full week out on a Monday', () => {
    expect(snoozeUntil('next_week', fri)).toEqual(new Date(2026, 9, 5, 9, 0))
    expect(snoozeUntil('next_week', new Date(2026, 9, 4, 8, 0))).toEqual(new Date(2026, 9, 5, 9, 0)) // Sunday
    expect(snoozeUntil('next_week', new Date(2026, 9, 5, 7, 0))).toEqual(new Date(2026, 9, 12, 9, 0)) // Monday
  })
})

describe('snoozeOnDay', () => {
  it('a picked day snoozes until 09:00 that day, only in the future', () => {
    expect(snoozeOnDay('2026-10-10', fri)).toEqual(new Date(2026, 9, 10, 9, 0))
    expect(snoozeOnDay('2026-10-02', fri)).toBeNull() // today 09:00 already passed
    expect(snoozeOnDay('2026-10-02', new Date(2026, 9, 2, 8, 0))).toEqual(new Date(2026, 9, 2, 9, 0))
    expect(snoozeOnDay('nope', fri)).toBeNull()
    expect(snoozeOnDay('2026-10-02', fri, '18:30')).toEqual(new Date(2026, 9, 2, 18, 30))
    expect(snoozeOnDay('2027-11-02', fri)).toBeNull() // past the server's one-year limit
  })
})

describe('snoozeLabel', () => {
  it('says when it comes back', () => {
    expect(snoozeLabel(new Date(2026, 9, 2, 17, 20), fri)).toBe('Today 17:20')
    expect(snoozeLabel(new Date(2026, 9, 3, 9, 0), fri)).toBe('Tomorrow 09:00')
    expect(snoozeLabel(new Date(2026, 9, 5, 9, 0), fri)).toBe('Mon 09:00')
    expect(snoozeLabel(new Date(2026, 9, 20, 9, 0), fri)).toBe('Oct 20 09:00')
  })
  it('reads server UTC timestamps', () => {
    expect(fromServer('2026-10-03 07:00:00').toISOString()).toBe('2026-10-03T07:00:00.000Z')
  })
})
