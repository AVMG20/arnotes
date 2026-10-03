import { describe, expect, it } from 'vitest'
import { arrowHead, dependencyArrows, elbowPath, type BarBox } from './timelineArrows'
import type { TaskRelation } from './types'

const rel = (id: number, task_id: number, related_id: number, kind: TaskRelation['kind'] = 'blocks'): TaskRelation =>
  ({ id, task_id, related_id, kind, created_by: null, created_at: '' })
const bar = (x0: number, x1: number, row: number, start: string, due: string): BarBox => ({ x0, x1, y: row * 36 + 18, start, due })

describe('elbowPath', () => {
  it('goes out right, down and in when the target starts after the stub', () => {
    expect(elbowPath({ x1: 100, y: 18 }, { x0: 160, y: 90 }, 36)).toBe('M100 18H108V90H159')
  })
  it('routes up as well', () => {
    expect(elbowPath({ x1: 100, y: 90 }, { x0: 160, y: 18 }, 36)).toBe('M100 90H108V18H159')
  })
  it('loops back through the row boundary when the target starts before the source ends', () => {
    // Down to the boundary under the source row (90 + 18), left to 8px before the target, down, in.
    expect(elbowPath({ x1: 200, y: 90 }, { x0: 120, y: 162 }, 36)).toBe('M200 90H208V108H111V162H119')
    // Target above: the boundary over the source row.
    expect(elbowPath({ x1: 200, y: 90 }, { x0: 120, y: 18 }, 36)).toBe('M200 90H208V72H111V18H119')
  })
  it('loops when the gap is too small for the arrowhead', () => {
    expect(elbowPath({ x1: 100, y: 18 }, { x0: 112, y: 54 }, 36)).toContain('V36H')
  })
})

describe('arrowHead', () => {
  it('has its tip at the bar start', () => {
    expect(arrowHead({ x0: 50, y: 18 })).toBe('M45 14.5L50 18L45 21.5Z')
  })
})

describe('dependencyArrows', () => {
  const bars = new Map<number, BarBox>([
    [1, bar(0, 100, 0, '2026-10-01', '2026-10-04')],
    [2, bar(130, 200, 1, '2026-10-05', '2026-10-07')],
    [3, bar(60, 120, 2, '2026-10-03', '2026-10-05')],
  ])
  it('draws blocks relations between visible bars, red when the blocked task starts before the blocker is done', () => {
    const arrows = dependencyArrows([rel(10, 1, 2), rel(11, 1, 3), rel(12, 2, 3)], bars, 36)
    expect(arrows.map(a => [a.id, a.from, a.to, a.conflict])).toEqual([[10, 1, 2, false], [11, 1, 3, true], [12, 2, 3, true]])
    expect(arrows[0].path).toBe('M100 18H108V54H129')
  })
  it('counts starting on the blocker\'s due day as a conflict (bars include their last day)', () => {
    const b = new Map([[1, bar(0, 100, 0, '2026-10-01', '2026-10-04')], [2, bar(100, 150, 1, '2026-10-04', '2026-10-05')]])
    expect(dependencyArrows([rel(1, 1, 2)], b, 36)[0].conflict).toBe(true)
  })
  it('a finished blocker is never a conflict', () => {
    const b = new Map([[1, { ...bar(0, 100, 0, '2026-10-01', '2026-10-04'), done: true }], [2, bar(100, 150, 1, '2026-10-02', '2026-10-05')]])
    expect(dependencyArrows([rel(1, 1, 2)], b, 36)[0].conflict).toBe(false)
  })
  it('skips other kinds, tasks without a bar and self links', () => {
    expect(dependencyArrows([rel(1, 1, 2, 'relates_to'), rel(2, 1, 99), rel(3, 99, 1), rel(4, 1, 1), rel(5, 1, 2, 'duplicate_of')], bars, 36)).toEqual([])
    expect(dependencyArrows(undefined, bars, 36)).toEqual([])
  })
})
