import { nextTick, onScopeDispose, ref, type Ref } from 'vue'
import { between } from '@/lib/meta'
import { reducedMotion } from '@/lib/motion'
import type { Task, TaskPatch } from '@/lib/types'
import { canEdit, taskById, updateTask } from '@/stores/workspace'
import { groupPatch, type TaskGroup } from './grouping'

/** Where a dragged card (or List row) lands: in front of `beforeId`, else right after `afterId`, else at the end of the group. */
export interface DropSpot { groupId: string; beforeId: number | null; afterId: number | null }

/**
 * The patch that moves `task` to `spot` in `group` (position between its new neighbours plus the group's
 * defining property), or null when it would land where it already is.
 */
export function dropPatch(group: TaskGroup, task: Task, spot: DropSpot): TaskPatch | null {
  const siblings = group.tasks.filter(t => t.id !== task.id)
  let at = siblings.length
  // In front of itself (the List's hint over its own row) = in front of whatever follows it now.
  const beforeId = spot.beforeId === task.id ? group.tasks[group.tasks.findIndex(t => t.id === task.id) + 1]?.id ?? null : spot.beforeId
  if (beforeId != null) at = siblings.findIndex(t => t.id === beforeId)
  else if (spot.afterId != null) at = siblings.findIndex(t => t.id === spot.afterId) + 1
  if (at < 0 || (spot.afterId != null && at === 0)) return null // neighbour vanished mid-drag (live update)
  const patch = groupPatch(group, task)
  if (!Object.keys(patch).length && group.tasks.findIndex(t => t.id === task.id) === at) return null
  return { position: between(siblings[at - 1]?.position, siblings[at]?.position), ...patch }
}

const EASE = 'cubic-bezier(.2, 0, 0, 1)'
const MOUSE_SLOP = 4 // px a mouse press moves before it becomes a drag (a shorter one is a click)
const TOUCH_HOLD = 220 // ms a finger rests on a card before it lifts (moving sooner scrolls the board)
const TOUCH_SLOP = 8
const EDGE = 72 // auto-scroll zone at the board / column edges (px)
const MAX_SPEED = 20 // auto-scroll px per frame at the very edge
/** The card in hand shrinks to this size, off to the cursor's lower right, so the drop preview under it stays readable. */
const HAND_SCALE = .6
const HAND_OFFSET = 14 // px between the cursor and the shrunken card
const REST: Keyframe = { transform: 'none', boxShadow: '0 1px 2px 0 rgb(0 0 0 / .05)' }

function play(el: HTMLElement, frames: Keyframe[], ms: number): Promise<unknown> {
  if (typeof el.animate !== 'function' || reducedMotion()) return Promise.resolve()
  return el.animate(frames, { duration: ms, easing: EASE, fill: 'forwards' }).finished.catch(() => {})
}
const cardId = (el: HTMLElement) => Number(el.dataset.boardCard)

/**
 * Pointer-driven card dragging for BoardView (mouse, pen and touch). The card shrinks into a small ghost that
 * follows the pointer, a faded full-size preview of it opens where it would land and the other cards glide out of the way
 * (FLIP); the board and columns auto-scroll near their edges; on release the ghost settles into the card's new
 * spot. Escape cancels. Touch: hold a card briefly, then drag (a quick swipe still scrolls).
 *
 * DOM contract inside `root` (the horizontal scroller): `[data-board-column=groupId]` per column,
 * `[data-board-list]` for an expanded column's (positioned, scrolling) card list, `[data-board-card=taskId]` per card.
 */
export function useBoardDrag(root: Ref<HTMLElement | null>, groups: () => TaskGroup[]) {
  /** Card being dragged: hidden in its column while the ghost stands in for it. */
  const dragId = ref<number | null>(null)
  /** Its task, for the drop preview. */
  const dragTask = ref<Task | null>(null)
  const spot = ref<DropSpot | null>(null)
  /** Card the ghost is gliding into after a drop (kept invisible until it arrives). */
  const settlingId = ref<number | null>(null)
  /** Touch: held long enough, lifts on the first move. */
  const armedId = ref<number | null>(null)

  let press: { task: Task; el: HTMLElement; pointerId: number; touch: boolean; x: number; y: number; timer: number } | null = null
  let ghost: { wrap: HTMLElement; card: HTMLElement; dx: number; dy: number; lifted: Keyframe } | null = null
  let pointer = { x: 0, y: 0 }
  let frame = 0
  const flipping = new WeakMap<HTMLElement, Animation>()

  function onPointerDown(e: PointerEvent, task: Task) {
    if (!canEdit.value || e.button !== 0 || press || settlingId.value != null) return
    // Property chips on the card keep their own click (pickers open on pointerdown).
    if ((e.target as HTMLElement).closest('button, a, input, textarea, select, [contenteditable="true"]')) return
    const touch = e.pointerType === 'touch'
    press = { task, el: e.currentTarget as HTMLElement, pointerId: e.pointerId, touch, x: e.clientX, y: e.clientY, timer: 0 }
    pointer = { x: e.clientX, y: e.clientY }
    if (touch) press.timer = window.setTimeout(() => { armedId.value = task.id; navigator.vibrate?.(8) }, TOUCH_HOLD)
    window.addEventListener('pointermove', onMove)
    window.addEventListener('pointerup', onUp)
    window.addEventListener('pointercancel', onCancel)
    window.addEventListener('keydown', onKey, true)
    window.addEventListener('contextmenu', onContextMenu, true)
    window.addEventListener('blur', onCancel)
  }

  /** Card `touchmove` (non-passive): once a card is held, the finger drags it instead of scrolling. */
  function onTouchMove(e: TouchEvent) {
    if (armedId.value != null || dragId.value != null) e.preventDefault()
  }

  function onMove(e: PointerEvent) {
    if (!press || e.pointerId !== press.pointerId) return
    pointer = { x: e.clientX, y: e.clientY }
    if (dragId.value == null) {
      const dist = Math.hypot(e.clientX - press.x, e.clientY - press.y)
      if (press.touch && armedId.value == null) { if (dist > TOUCH_SLOP) release(); return }
      if (dist < (press.touch ? 2 : MOUSE_SLOP)) return
      // Held still long enough for the right-click menu to open: that wins.
      if (press.el.dataset.state === 'open') { release(); return }
      lift()
    }
    moveGhost()
    updateSpot()
  }

  function lift() {
    const { el, task } = press!
    const rect = el.getBoundingClientRect()
    const wrap = document.createElement('div')
    wrap.style.cssText = `position:fixed;left:0;top:0;width:${rect.width}px;z-index:100;pointer-events:none;will-change:transform`
    const card = el.cloneNode(true) as HTMLElement
    card.removeAttribute('data-board-card')
    card.classList.remove('row-fresh')
    card.style.margin = '0'
    card.style.cursor = 'grabbing'
    card.style.transformOrigin = `${press!.x - rect.left}px ${press!.y - rect.top}px`
    wrap.appendChild(card)
    document.body.appendChild(wrap)
    const dx = press!.x - rect.left
    const dy = press!.y - rect.top
    // Scaled around the grab point, then nudged so its top-left corner sits just below-right of the cursor.
    const lifted: Keyframe = {
      transform: `translate(${dx * HAND_SCALE + HAND_OFFSET}px, ${dy * HAND_SCALE + HAND_OFFSET}px) rotate(2deg) scale(${HAND_SCALE})`,
      boxShadow: '0 14px 32px -10px rgb(0 0 0 / .45), 0 4px 12px -4px rgb(0 0 0 / .25)',
    }
    ghost = { wrap, card, dx, dy, lifted }
    play(card, [REST, lifted], 160)

    // The preview opens exactly where the card was, so nothing moves on pickup.
    const list = el.closest<HTMLElement>('[data-board-list]')
    const cards = list ? [...list.querySelectorAll<HTMLElement>('[data-board-card]')] : []
    const i = cards.indexOf(el)
    spot.value = {
      groupId: el.closest<HTMLElement>('[data-board-column]')?.dataset.boardColumn ?? '',
      beforeId: cards[i + 1] ? cardId(cards[i + 1]) : null,
      afterId: cards[i - 1] ? cardId(cards[i - 1]) : null,
    }
    dragId.value = task.id
    dragTask.value = task
    armedId.value = null
    document.documentElement.classList.add('board-dragging')
    window.getSelection()?.removeAllRanges()
    root.value?.addEventListener('scroll', updateSpot, true)
    frame = requestAnimationFrame(autoScroll)
  }

  function moveGhost() {
    if (ghost) ghost.wrap.style.transform = `translate3d(${pointer.x - ghost.dx}px, ${pointer.y - ghost.dy}px, 0)`
  }

  function columnAt(x: number): HTMLElement | null {
    let best: HTMLElement | null = null
    let bestDist = Infinity
    for (const col of root.value?.querySelectorAll<HTMLElement>('[data-board-column]') ?? []) {
      const r = col.getBoundingClientRect()
      const d = x < r.left ? r.left - x : x > r.right ? x - r.right : 0
      if (d < bestDist) { best = col; bestDist = d }
    }
    return best
  }

  function updateSpot() {
    if (dragId.value == null) return
    const col = columnAt(pointer.x)
    if (!col) return
    const next: DropSpot = { groupId: col.dataset.boardColumn!, beforeId: null, afterId: null }
    const list = col.querySelector<HTMLElement>('[data-board-list]')
    if (list) {
      // Layout positions (offsetTop), not rects: cards mid-FLIP would otherwise flicker the target.
      const top = list.getBoundingClientRect().top - list.scrollTop
      const cards = [...list.querySelectorAll<HTMLElement>('[data-board-card]')].filter(c => cardId(c) !== dragId.value)
      const i = cards.findIndex(c => top + c.offsetTop + c.offsetHeight / 2 > pointer.y)
      const prev = i >= 0 ? cards[i - 1] : cards.at(-1)
      next.beforeId = i >= 0 ? cardId(cards[i]) : null
      next.afterId = prev ? cardId(prev) : null
    }
    const cur = spot.value
    if (cur && cur.groupId === next.groupId && cur.beforeId === next.beforeId && cur.afterId === next.afterId) return
    flip(() => { spot.value = next })
  }

  /** Runs `mutate`, then slides every card from where it was to where it ended up. */
  async function flip(mutate: () => void) {
    const before = new Map<HTMLElement, number>()
    // Hidden cards (the dragged one) have no place to slide from.
    for (const el of root.value?.querySelectorAll<HTMLElement>('[data-board-card]') ?? []) if (el.offsetParent) before.set(el, el.getBoundingClientRect().top)
    mutate()
    await nextTick()
    if (reducedMotion()) return
    const moved: [HTMLElement, number][] = []
    for (const [el, top] of before) {
      if (!el.isConnected) continue
      flipping.get(el)?.cancel()
      moved.push([el, top])
    }
    for (const [el, top] of moved) {
      const dy = top - el.getBoundingClientRect().top
      if (Math.abs(dy) < 1 || typeof el.animate !== 'function') continue
      flipping.set(el, el.animate([{ transform: `translateY(${dy}px)` }, { transform: 'none' }], { duration: 180, easing: EASE }))
    }
  }

  function edgeScroll(el: HTMLElement, axis: 'x' | 'y') {
    const r = el.getBoundingClientRect()
    const [start, end, p] = axis === 'x' ? [r.left, r.right, pointer.x] : [r.top, r.bottom, pointer.y]
    const zone = Math.min(EDGE, (end - start) / 4)
    let pull = 0
    if (p < start + zone) pull = -Math.min(1, (start + zone - p) / zone)
    else if (p > end - zone) pull = Math.min(1, (p - (end - zone)) / zone)
    if (!pull) return
    const step = Math.sign(pull) * Math.ceil(pull * pull * MAX_SPEED)
    if (axis === 'x') el.scrollLeft += step
    else el.scrollTop += step
  }

  function autoScroll() {
    if (dragId.value == null || !root.value) return
    edgeScroll(root.value, 'x')
    const list = columnAt(pointer.x)?.querySelector<HTMLElement>('[data-board-list]')
    if (list) edgeScroll(list, 'y')
    frame = requestAnimationFrame(autoScroll)
  }

  function onUp(e: PointerEvent) {
    if (!press || e.pointerId !== press.pointerId) return
    if (dragId.value == null) return release()
    // The click that follows this release must not open the task under the pointer.
    window.addEventListener('click', swallowClick, true)
    setTimeout(() => window.removeEventListener('click', swallowClick, true))
    drop(true)
  }
  function onCancel() {
    if (dragId.value != null) drop(false)
    else release()
  }
  function onKey(e: KeyboardEvent) {
    if (e.key !== 'Escape' || dragId.value == null) return
    e.preventDefault()
    e.stopPropagation()
    drop(false)
  }
  function onContextMenu(e: Event) { if (dragId.value != null) e.preventDefault() }
  function swallowClick(e: Event) { e.preventDefault(); e.stopPropagation() }

  function drop(commit: boolean) {
    const task = taskById.value.get(press!.task.id) ?? press!.task // as it is now: it may have changed mid-drag
    const target = spot.value
    release()
    if (commit && target) {
      const group = groups().find(g => g.id === target.groupId)
      const patch = group && dropPatch(group, task, target)
      if (patch) updateTask(task.id, patch)
    }
    settlingId.value = task.id
    flip(() => { dragId.value = null; dragTask.value = null; spot.value = null }).then(() => settle(task.id, target?.groupId))
  }

  /** Glides the ghost into the card's (new) place, then hands over to the real card. */
  async function settle(id: number, groupId?: string) {
    const g = ghost
    ghost = null
    if (g) {
      const el = root.value?.querySelector<HTMLElement>(`[data-board-column="${CSS.escape(groupId ?? '')}"] [data-board-card="${id}"]`)
        ?? root.value?.querySelector<HTMLElement>(`[data-board-card="${id}"]`)
      const r = el?.getBoundingClientRect()
      const from = g.wrap.style.transform
      if (r && r.width) {
        await Promise.all([
          play(g.wrap, [{ transform: from }, { transform: `translate3d(${r.left}px, ${r.top}px, 0)` }], 200),
          play(g.card, [g.lifted, REST], 200),
        ])
      } else {
        // Dropped on a collapsed column: the card has no place to fly to.
        await play(g.wrap, [{ transform: from, opacity: 1 }, { transform: `${from} scale(.92)`, opacity: 0 }], 160)
      }
      g.wrap.remove()
    }
    if (settlingId.value === id) settlingId.value = null
  }

  /** Ends the gesture (listeners, timers, auto-scroll); the ghost is left to `settle`. */
  function release() {
    if (press) clearTimeout(press.timer)
    press = null
    armedId.value = null
    cancelAnimationFrame(frame)
    window.removeEventListener('pointermove', onMove)
    window.removeEventListener('pointerup', onUp)
    window.removeEventListener('pointercancel', onCancel)
    window.removeEventListener('keydown', onKey, true)
    window.removeEventListener('contextmenu', onContextMenu, true)
    window.removeEventListener('blur', onCancel)
    root.value?.removeEventListener('scroll', updateSpot, true)
    document.documentElement.classList.remove('board-dragging')
  }

  // The view can go away mid-drag (keys 1–5, a live project deletion): no card may keep hanging over the page.
  onScopeDispose(() => { release(); ghost?.wrap.remove(); ghost = null; dragId.value = null })

  const placeholderBefore = (group: TaskGroup, task: Task) =>
    dragId.value != null && spot.value?.groupId === group.id && spot.value.beforeId === task.id
  const placeholderAtEnd = (group: TaskGroup) =>
    dragId.value != null && spot.value?.groupId === group.id && spot.value.beforeId == null
  const isDropColumn = (group: TaskGroup) => dragId.value != null && spot.value?.groupId === group.id

  return { dragId, dragTask, settlingId, armedId, onPointerDown, onTouchMove, placeholderBefore, placeholderAtEnd, isDropColumn }
}
