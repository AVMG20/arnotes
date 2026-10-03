/*
 * Timeline dependency arrows (TimelineView.vue): pure geometry, no DOM reads. A `blocks` relation
 * (task_id blocks related_id) is drawn from the end of the blocker's bar to the start of the blocked
 * bar with elbow routing; `conflict` when the blocked task starts before the blocker is done (start
 * on or before the blocker's due day — bars include their last day), unless the blocker is done or cancelled. Tasks without a bar (no dates,
 * filtered out) get no arrows.
 */
import type { TaskRelation } from './types'

/** A bar as drawn: left / right edge (px from the grid start), row centre (px) and its dates. */
export interface BarBox { x0: number; x1: number; y: number; start: string; due: string; done?: boolean }
export interface Arrow { id: number; from: number; to: number; path: string; head: string; conflict: boolean }

/** Horizontal stub out of / into a bar, px. */
export const ARROW_GAP = 8
const HEAD = 5

/**
 * Elbow route from the end of `a` to the start of `b`: out right, down, in from the left. When `b`
 * starts left of that stub the line drops to the row boundary below/above `a` first and comes back.
 */
export function elbowPath(a: Pick<BarBox, 'x1' | 'y'>, b: Pick<BarBox, 'x0' | 'y'>, rowH: number, gap = ARROW_GAP): string {
  const sx = a.x1, sy = a.y, tx = b.x0 - 1, ty = b.y
  const out = sx + gap
  if (tx - HEAD >= out) return `M${sx} ${sy}H${out}V${ty}H${tx}`
  const mid = sy + (ty >= sy ? rowH / 2 : -rowH / 2)
  const back = tx - gap
  return `M${sx} ${sy}H${out}V${mid}H${back}V${ty}H${tx}`
}

/** Arrowhead (filled triangle) pointing right with its tip at the bar start. */
export function arrowHead(b: Pick<BarBox, 'x0' | 'y'>): string {
  const x = b.x0, y = b.y
  return `M${x - HEAD} ${y - 3.5}L${x} ${y}L${x - HEAD} ${y + 3.5}Z`
}

/** One arrow per `blocks` relation whose two tasks both have a bar (`bars` by task id). */
export function dependencyArrows(relations: readonly TaskRelation[] | undefined, bars: ReadonlyMap<number, BarBox>, rowH: number): Arrow[] {
  const out: Arrow[] = []
  for (const r of relations ?? []) {
    if (r.kind !== 'blocks' || r.task_id === r.related_id) continue
    const a = bars.get(r.task_id), b = bars.get(r.related_id)
    if (!a || !b) continue
    out.push({ id: r.id, from: r.task_id, to: r.related_id, path: elbowPath(a, b, rowH), head: arrowHead(b), conflict: !a.done && b.start <= a.due })
  }
  return out
}
