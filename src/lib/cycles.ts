// Pure helpers for cycles (sprints) + estimates — no store access, unit-tested in cycles.test.ts.
import type { Cycle, EstimateScale, Task } from './types'
import { addDays, isClosed, localISO } from './meta'
import { fromServer } from './snooze'

export const POINT_VALUES = [1, 2, 3, 5, 8, 13]
export const LINEAR_VALUES = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
export const ESTIMATE_SCALES: { id: EstimateScale; label: string; hint: string }[] = [
  { id: 'off', label: 'Off', hint: 'No estimates' },
  { id: 'points', label: 'Points', hint: '1, 2, 3, 5, 8, 13' },
  { id: 'linear', label: 'Linear', hint: '0 – 10' },
]
/** Values selectable on a scale (empty when estimates are off). */
export const estimateValues = (scale: EstimateScale) => (scale === 'points' ? POINT_VALUES : scale === 'linear' ? LINEAR_VALUES : [])
/**
 * The scale to turn estimates back on with: the project's kept values decide (any value that only
 * exists on the 0–10 scale means it was Linear), so they stay valid; points otherwise.
 */
export const scaleForKeptEstimates = (values: (number | null | undefined)[]): Exclude<EstimateScale, 'off'> =>
  (values.some(v => v != null && !POINT_VALUES.includes(v)) ? 'linear' : 'points')
export const estimateLabel = (n: number, scale: EstimateScale = 'points') => (scale === 'linear' ? `${n}` : `${n} ${n === 1 ? 'pt' : 'pts'}`)

/** Sum of the tasks' estimates (tasks without one count 0). */
export const sumEstimates = (tasks: Pick<Task, 'estimate'>[]) => tasks.reduce((sum, t) => sum + (t.estimate ?? 0), 0)

export type CycleStatus = 'current' | 'upcoming' | 'ended' | 'completed'
/**
 * completed = explicitly completed; ended = past its end date but not completed yet (still shown
 * with the current ones, prompting "Complete cycle"); current = today within its dates.
 */
export function cycleStatus(c: Pick<Cycle, 'start_date' | 'end_date' | 'completed_at'>, today: string): CycleStatus {
  if (c.completed_at) return 'completed'
  if (c.start_date > today) return 'upcoming'
  if (c.end_date < today) return 'ended'
  return 'current'
}

export interface CycleProgress { total: number; done: number; points: number; donePoints: number }
/** Completed (done/cancelled) vs total tasks and points. */
export function cycleProgress(tasks: Pick<Task, 'status' | 'estimate'>[]): CycleProgress {
  const done = tasks.filter(t => isClosed(t.status))
  return { total: tasks.length, done: done.length, points: sumEstimates(tasks), donePoints: sumEstimates(done) }
}

export interface BurndownSeries {
  days: string[]
  /** Straight line from the total on the first day to 0 on the last. */
  ideal: number[]
  /** Remaining work at the end of each day; null for days after `today`. */
  actual: (number | null)[]
  total: number
  unit: 'points' | 'tasks'
}
/**
 * Remaining work per day of a cycle. A task counts as burned from the (local) day of its
 * `completed_at` while it is still closed; `unit` 'points' weighs tasks by their estimate, 'tasks'
 * counts them. Cycles longer than 366 days are clipped.
 */
export function burndownSeries(tasks: Pick<Task, 'status' | 'estimate' | 'completed_at'>[], start: string, end: string, today: string, unit: 'points' | 'tasks'): BurndownSeries {
  const days: string[] = []
  for (let d = start; d <= end && days.length < 366; d = addDays(d, 1)) days.push(d)
  const weight = (t: Pick<Task, 'estimate'>) => (unit === 'points' ? (t.estimate ?? 0) : 1)
  const total = tasks.reduce((s, t) => s + weight(t), 0)
  const closedOn = tasks.map(t => (isClosed(t.status) && t.completed_at ? localISO(fromServer(t.completed_at)) : null))
  const span = Math.max(1, days.length - 1)
  const ideal = days.map((_, i) => Math.round((total * (1 - i / span)) * 100) / 100)
  const actual = days.map(day => {
    if (day > today) return null
    let remaining = total
    tasks.forEach((t, i) => { const c = closedOn[i]; if (c && c <= day) remaining -= weight(t) })
    return remaining
  })
  return { days, ideal, actual, total, unit }
}
/** Points when the project estimates and some task in the set has an estimate; otherwise tasks. */
export const burndownUnit = (scale: EstimateScale, tasks: Pick<Task, 'estimate'>[]): 'points' | 'tasks' =>
  scale !== 'off' && tasks.some(t => t.estimate != null && t.estimate > 0) ? 'points' : 'tasks'

/** "Sep 1 – Sep 14" */
export function cycleRange(c: Pick<Cycle, 'start_date' | 'end_date'>) {
  const fmt = (iso: string) => new Intl.DateTimeFormat('en', { month: 'short', day: 'numeric' }).format(new Date(`${iso}T12:00:00`))
  return `${fmt(c.start_date)} – ${fmt(c.end_date)}`
}
