import { describe, expect, it } from 'vitest'
import { bucketOf } from './taskBuckets'

describe('bucketOf', () => {
  const today = '2026-09-30'
  it('sorts tasks into urgency buckets', () => {
    expect(bucketOf({ due_date: null }, today)).toBe('nodate')
    expect(bucketOf({ due_date: '2026-09-29' }, today)).toBe('overdue')
    expect(bucketOf({ due_date: '2026-09-30' }, today)).toBe('today')
    expect(bucketOf({ due_date: '2026-10-07' }, today)).toBe('week')
    expect(bucketOf({ due_date: '2026-10-08' }, today)).toBe('later')
  })
  it('soonDays widens the today bucket (Home: today & tomorrow)', () => {
    expect(bucketOf({ due_date: '2026-10-01' }, today)).toBe('week')
    expect(bucketOf({ due_date: '2026-10-01' }, today, 1)).toBe('today')
    expect(bucketOf({ due_date: '2026-10-02' }, today, 1)).toBe('week')
    expect(bucketOf({ due_date: '2026-09-29' }, today, 1)).toBe('overdue')
  })
})
