import { describe, expect, it } from 'vitest'
import { faviconBadgeText, formatBadgeCount, stripCount, titleWithCount } from './unreadBadge'

describe('unread badge helpers', () => {
  it('formats and caps the count', () => {
    expect(formatBadgeCount(0)).toBe('')
    expect(formatBadgeCount(-3)).toBe('')
    expect(formatBadgeCount(NaN)).toBe('')
    expect(formatBadgeCount(7)).toBe('7')
    expect(formatBadgeCount(99)).toBe('99')
    expect(formatBadgeCount(100)).toBe('99+')
  })
  it('prefixes the title without stacking', () => {
    expect(titleWithCount('Arnotes', 3)).toBe('(3) Arnotes')
    expect(titleWithCount('(3) Arnotes', 4)).toBe('(4) Arnotes')
    expect(titleWithCount('(4) Arnotes', 0)).toBe('Arnotes')
    expect(titleWithCount('Arnotes', 150)).toBe('(99+) Arnotes')
  })
  it('strips an existing prefix only at the start', () => {
    expect(stripCount('(99+) Arnotes')).toBe('Arnotes')
    expect(stripCount('Fix (2) bug')).toBe('Fix (2) bug')
  })
  it('keeps the favicon text short', () => {
    expect(faviconBadgeText(0)).toBe('')
    expect(faviconBadgeText(5)).toBe('5')
    expect(faviconBadgeText(10)).toBe('9+')
  })
})
