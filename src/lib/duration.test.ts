import { describe, expect, it } from 'vitest'
import { MAX_DURATION_MINUTES, formatDuration, parseDuration } from './duration'

describe('parseDuration', () => {
  it('reads hour / minute units', () => {
    expect(parseDuration('2h 30m')).toBe(150)
    expect(parseDuration('2h30m')).toBe(150)
    expect(parseDuration('2h')).toBe(120)
    expect(parseDuration('200h')).toBe(12_000)
    expect(parseDuration('45m')).toBe(45)
    expect(parseDuration('1.5h')).toBe(90)
    expect(parseDuration('0m')).toBe(0)
  })

  it('ignores case and spacing and accepts long unit names', () => {
    expect(parseDuration('  2H 30M ')).toBe(150)
    expect(parseDuration('2 hours 30 minutes')).toBe(150)
    expect(parseDuration('1 hr 5 min')).toBe(65)
    expect(parseDuration('3hrs')).toBe(180)
    expect(parseDuration('10 mins')).toBe(10)
    expect(parseDuration('1,5h')).toBe(90)
    expect(parseDuration('.5h')).toBe(30)
  })

  it('treats a bare number as hours and h:mm as a clock duration', () => {
    expect(parseDuration('2')).toBe(120)
    expect(parseDuration('90')).toBe(5_400)
    expect(parseDuration('0.25')).toBe(15)
    expect(parseDuration('2:30')).toBe(150)
    expect(parseDuration('0:05')).toBe(5)
    expect(parseDuration('120:00')).toBe(7_200)
  })

  it('rounds to whole minutes', () => {
    expect(parseDuration('0.01h')).toBe(1)
    expect(parseDuration('1.4m')).toBe(1)
  })

  it('rejects anything else', () => {
    for (const bad of ['', '   ', 'abc', 'h', 'm', '2x', '30m 2h', '2h 2h', '-1h', '2:60', '2:5', '1d', '1e3', '2h 30', 'NaN', 'Infinity', '2.h', ':30', '1:2:30'])
      expect(parseDuration(bad), bad).toBeNull()
  })

  it('caps the range', () => {
    expect(parseDuration('100000h')).toBe(MAX_DURATION_MINUTES)
    expect(parseDuration('100000h 1m')).toBeNull()
    expect(parseDuration('1000000')).toBeNull()
  })
})

describe('formatDuration', () => {
  it('shows hours and minutes compactly', () => {
    expect(formatDuration(150)).toBe('2h 30m')
    expect(formatDuration(120)).toBe('2h')
    expect(formatDuration(45)).toBe('45m')
    expect(formatDuration(12_000)).toBe('200h')
    expect(formatDuration(0)).toBe('0m')
    expect(formatDuration(61)).toBe('1h 1m')
  })

  it('round-trips through parseDuration', () => {
    for (const n of [0, 1, 59, 60, 61, 150, 12_000, MAX_DURATION_MINUTES]) expect(parseDuration(formatDuration(n))).toBe(n)
  })
})
