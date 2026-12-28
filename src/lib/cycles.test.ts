import { describe, expect, it } from 'vitest'
import { burndownSeries, burndownUnit, cycleProgress, cycleStatus, estimateValues, scaleForKeptEstimates, sumEstimates } from './cycles'
import { groupPatch, groupTasks } from '@/components/views/grouping'
import type { Cycle, Task } from './types'

const task = (over: Partial<Task>): Task => ({
  id: 1, project_id: 1, seq: 1, parent_id: null, title: 't', description: '', status: 'todo', priority: 'none', assignee_id: null,
  start_date: null, due_date: null, position: 0, label_ids: [], fields: {}, created_by: null, created_at: '', updated_at: '', completed_at: null,
  estimate: null, cycle_id: null, ...over,
})

describe('cycles helpers', () => {
  it('turns estimates back on with the scale the kept values fit', () => {
    expect(scaleForKeptEstimates([])).toBe('points')
    expect(scaleForKeptEstimates([null, 3, 8, undefined])).toBe('points')
    expect(scaleForKeptEstimates([3, 4])).toBe('linear')
    expect(scaleForKeptEstimates([0])).toBe('linear')
  })

  it('derives the cycle status from dates and completion', () => {
    const c = { start_date: '2026-09-01', end_date: '2026-09-14', completed_at: null }
    expect(cycleStatus(c, '2026-08-31')).toBe('upcoming')
    expect(cycleStatus(c, '2026-09-01')).toBe('current')
    expect(cycleStatus(c, '2026-09-14')).toBe('current')
    expect(cycleStatus(c, '2026-09-15')).toBe('ended')
    expect(cycleStatus({ ...c, completed_at: '2026-09-10 10:00:00' }, '2026-09-05')).toBe('completed')
  })

  it('sums estimates and progress', () => {
    const tasks = [task({ estimate: 3, status: 'done' }), task({ estimate: 5 }), task({ estimate: null, status: 'cancelled' })]
    expect(sumEstimates(tasks)).toBe(8)
    expect(cycleProgress(tasks)).toEqual({ total: 3, done: 2, points: 8, donePoints: 3 })
    expect(estimateValues('points')).toEqual([1, 2, 3, 5, 8, 13])
    expect(estimateValues('off')).toEqual([])
  })

  it('computes a burndown series in points', () => {
    const tasks = [
      task({ estimate: 5, status: 'done', completed_at: '2026-09-02 10:00:00' }),
      task({ estimate: 3, status: 'done', completed_at: '2026-09-04 10:00:00' }),
      task({ estimate: 2 }),
      // Re-opened task: completed_at is cleared server-side, but guard against stale values.
      task({ estimate: 8, status: 'in_progress', completed_at: '2026-09-01 09:00:00' }),
    ]
    const s = burndownSeries(tasks, '2026-09-01', '2026-09-05', '2026-09-04', 'points')
    expect(s.days).toEqual(['2026-09-01', '2026-09-02', '2026-09-03', '2026-09-04', '2026-09-05'])
    expect(s.total).toBe(18)
    expect(s.ideal).toEqual([18, 13.5, 9, 4.5, 0])
    expect(s.actual).toEqual([18, 13, 13, 10, null])
  })

  it('burns a task on the local day it was completed, whatever the UTC date', () => {
    const utc = (d: Date) => d.toISOString().slice(0, 19).replace('T', ' ')
    for (const hour of [0, 23]) {
      const tasks = [task({ status: 'done', completed_at: utc(new Date(2026, 8, 2, hour, 30)) })]
      expect(burndownSeries(tasks, '2026-09-01', '2026-09-03', '2026-09-03', 'tasks').actual).toEqual([1, 0, 0])
    }
  })

  it('counts tasks when there are no estimates', () => {
    const tasks = [task({ status: 'done', completed_at: '2026-09-01 10:00:00' }), task({})]
    expect(burndownUnit('points', tasks)).toBe('tasks')
    expect(burndownUnit('off', [task({ estimate: 3 })])).toBe('tasks')
    expect(burndownUnit('points', [task({ estimate: 3 })])).toBe('points')
    const s = burndownSeries(tasks, '2026-09-01', '2026-09-01', '2026-09-30', 'tasks')
    expect(s).toMatchObject({ total: 2, ideal: [2], actual: [1], unit: 'tasks' })
  })

  it('groups tasks by cycle', () => {
    const cycles: Cycle[] = [
      { id: 7, project_id: 1, name: 'Sprint 7', start_date: '2026-09-01', end_date: '2026-09-14', created_by: null, created_at: '', completed_at: null },
      { id: 8, project_id: 1, name: 'Sprint 8', start_date: '2026-09-15', end_date: '2026-09-28', created_by: null, created_at: '', completed_at: '2026-09-28 10:00:00' },
    ]
    const tasks = [task({ id: 1, cycle_id: 7 }), task({ id: 2 }), task({ id: 3, cycle_id: 99 })]
    // Completed cycles only show up while they hold tasks of the view.
    const groups = groupTasks(tasks, 'cycle', { members: [], labels: [], cycles })
    expect(groups.map(g => [g.label, g.tasks.map(t => t.id)])).toEqual([['Sprint 7', [1]], ['No cycle', [2, 3]]])
    const withDone = groupTasks([...tasks, task({ id: 4, cycle_id: 8 })], 'cycle', { members: [], labels: [], cycles })
    expect(withDone.map(g => g.label)).toEqual(['Sprint 7', 'Sprint 8', 'No cycle'])
    expect(groupPatch(groups[0], tasks[1])).toEqual({ cycle_id: 7 })
    expect(groupPatch(groups[1], tasks[0])).toEqual({ cycle_id: null })
    expect(groupPatch(groups[0], tasks[0])).toEqual({})
  })
})
