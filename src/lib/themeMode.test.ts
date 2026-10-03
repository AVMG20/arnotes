import { describe, expect, it } from 'vitest'
import { isDark, modeFor } from './themeMode'

describe('isDark', () => {
  it('follows the OS in system mode', () => {
    expect(isDark('system', true)).toBe(true)
    expect(isDark('system', false)).toBe(false)
  })
  it('ignores the OS in explicit modes', () => {
    expect(isDark('dark', false)).toBe(true)
    expect(isDark('light', true)).toBe(false)
  })
})

describe('modeFor', () => {
  it('keeps the mode when it already renders that way', () => {
    expect(modeFor('system', true, true)).toBe('system')
    expect(modeFor('dark', true, false)).toBe('dark')
    expect(modeFor('light', false, true)).toBe('light')
  })
  it('leaves system mode when toggled away from the OS', () => {
    expect(modeFor('system', true, false)).toBe('dark')
    expect(modeFor('system', false, true)).toBe('light')
  })
  it('flips an explicit mode so the toggle persists across reloads', () => {
    expect(modeFor('light', true, true)).toBe('dark')
    expect(modeFor('light', true, false)).toBe('dark')
    expect(modeFor('dark', false, false)).toBe('light')
    expect(modeFor('dark', false, true)).toBe('light')
  })
})
