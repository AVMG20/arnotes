import { describe, expect, it } from 'vitest'
import { stripTokens, tokenAt } from './filterSyntax'

describe('tokenAt', () => {
  it('finds the @/# word under the caret', () => {
    expect(tokenAt('@ol', 3)).toEqual({ kind: 'assignee', query: 'ol', start: 0, end: 3 })
    expect(tokenAt('fix #bu', 7)).toEqual({ kind: 'label', query: 'bu', start: 4, end: 7 })
    expect(tokenAt('#', 1)).toEqual({ kind: 'label', query: '', start: 0, end: 1 })
  })
  it('uses the word the caret is in, not the last one', () => {
    expect(tokenAt('@ol fix', 2)).toEqual({ kind: 'assignee', query: 'ol', start: 0, end: 3 })
    expect(tokenAt('@ol fix', 6)).toBeNull()
  })
  it('ignores @/# inside a word', () => {
    expect(tokenAt('a@b', 3)).toBeNull()
    expect(tokenAt('@ol', 0)).toBeNull() // caret before the @
    expect(tokenAt('issue#4', 7)).toBeNull()
  })
})

describe('stripTokens', () => {
  it('keeps plain words only', () => {
    expect(stripTokens('fix @ol navbar #bug')).toBe('fix navbar')
    expect(stripTokens('@')).toBe('')
    expect(stripTokens('issue#4')).toBe('issue#4')
  })
})
