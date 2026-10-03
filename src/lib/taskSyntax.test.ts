import { describe, expect, it } from 'vitest'
import { parseTaskSyntax, stripTokens, type SyntaxContext } from './taskSyntax'

// 2026-10-03 is a Saturday.
const ctx: SyntaxContext = {
  today: '2026-10-03',
  meId: 1,
  people: [{ id: 1, name: 'Olivia Rhye' }, { id: 2, name: 'Phoenix Baker' }, { id: 3, name: 'Lana Steiner' }, { id: 4, name: 'Lana Jones' }],
  labels: [{ id: 10, name: 'bug' }, { id: 11, name: 'Needs design' }],
  projects: [{ id: 100, name: 'Website refresh', identifier: 'WEB' }, { id: 101, name: 'Mobile app', identifier: 'MOB' }],
}
type Parsed = { title: string; labels: (string | number)[]; due?: string; priority?: string; assignee?: number; project?: number }
const parse = (s: string): Parsed => {
  const tokens = parseTaskSyntax(s, ctx)
  return { title: stripTokens(s, tokens), ...Object.fromEntries(tokens.filter(t => t.kind !== 'label').map(t => [t.kind, t.value])), labels: tokens.filter(t => t.kind === 'label').map(t => t.value) } as Parsed
}

describe('parseTaskSyntax', () => {
  it('parses the full example', () => {
    expect(parse('Fix login tomorrow p1 @olivia #bug +WEB')).toEqual({ title: 'Fix login', due: '2026-10-04', priority: 'urgent', assignee: 1, project: 100, labels: [10] })
  })
  it('relative dates', () => {
    expect(parse('Ship it today').due).toBe('2026-10-03')
    expect(parse('Ship it tmr').due).toBe('2026-10-04')
    expect(parse('Ship it next week').due).toBe('2026-10-05')
    expect(parse('Ship it in 3 days').due).toBe('2026-10-06')
    expect(parse('Ship it in 2 weeks').due).toBe('2026-10-17')
    expect(parse('Ship it fri').due).toBe('2026-10-09')
    expect(parse('Ship it saturday').due).toBe('2026-10-10') // same weekday = next week
    expect(parse('Ship it due monday').title).toBe('Ship it')
  })
  it('absolute dates roll to next year when past', () => {
    expect(parse('Plan oct 12').due).toBe('2026-10-12')
    expect(parse('Plan 2 jan').due).toBe('2027-01-02')
    expect(parse('Plan 2026-11-30').due).toBe('2026-11-30')
    expect(parse('Plan feb 30').due).toBeUndefined()
  })
  it('keeps the first word and unknown tokens as text', () => {
    expect(parse('Monday standup notes')).toEqual({ title: 'Monday standup notes', labels: [] })
    expect(parse('Email @nobody about #unknown').title).toBe('Email @nobody about #unknown')
    expect(parse('Sync with @lana').assignee).toBeUndefined() // ambiguous
    expect(parse('Sync with @lanas').assignee).toBeUndefined()
    expect(parse('Sync with @phoenix').assignee).toBe(2)
    expect(parse('Sync with @me').assignee).toBe(1)
  })
  it('priority words and the last one wins', () => {
    expect(parse('Do it !high').priority).toBe('high')
    expect(parse('Do it p3 p4').priority).toBe('low')
    expect(parse('Do it p4 p3').title).toBe('Do it p4')
  })
  it('labels with hyphens and project name prefix', () => {
    expect(parse('Hero #needs-design +mobile').labels).toEqual([11])
    expect(parse('Hero #needs-design +mobile').project).toBe(101)
  })
  it('trailing punctuation stays in the title', () => {
    expect(parse('Call mom tomorrow, then rest').title).toBe('Call mom, then rest')
  })
})
