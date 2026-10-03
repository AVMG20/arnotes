/*
 * Small, fast UI motion (Web Animations API, no CSS classes to keep in sync). Used only where it tells
 * the user what just changed: rows leaving or joining a list, sections opening. Never on navigation or
 * j/k movement. Everything is skipped under `prefers-reduced-motion` and where `el.animate` is missing.
 */

const EASE_OUT = 'cubic-bezier(.2, 0, 0, 1)'
/** Taller blocks open/close instantly: animating them costs layout for little gain. */
const MAX_ANIMATED_HEIGHT = 640

export function reducedMotion(): boolean {
  return typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches
}

const running = new WeakMap<HTMLElement, Animation>()
/** The element's own inline `overflow`, saved once while any of our animations runs on it. */
const ownOverflow = new WeakMap<HTMLElement, string>()

/**
 * Starts animating `el` or returns null (no WAAPI, reduced motion, too tall). An animation still
 * running on it is stopped first; its current height is returned so the new one starts from there.
 */
function start(el: Element): { from: number | null } | null {
  const h = el as HTMLElement
  if (typeof h.animate !== 'function' || reducedMotion()) return null
  const prev = running.get(h)
  const from = prev ? h.getBoundingClientRect().height : null
  prev?.cancel()
  return h.offsetHeight <= MAX_ANIMATED_HEIGHT ? { from } : null
}

function run(el: HTMLElement, keyframes: Keyframe[], ms: number, done: () => void) {
  if (!ownOverflow.has(el)) ownOverflow.set(el, el.style.overflow)
  el.style.overflow = 'hidden'
  const anim = el.animate(keyframes, { duration: ms, easing: EASE_OUT })
  running.set(el, anim)
  let finished = false
  const end = () => {
    if (finished) return
    finished = true
    // A cancelled animation reports asynchronously, after its replacement started: only the latest restores.
    if (running.get(el) === anim) {
      running.delete(el)
      el.style.overflow = ownOverflow.get(el) ?? ''
      ownOverflow.delete(el)
    }
    done()
  }
  anim.onfinish = end
  anim.oncancel = end
}

const CLOSED: Keyframe = { height: '0px', opacity: 0, paddingTop: '0px', paddingBottom: '0px', marginTop: '0px', marginBottom: '0px' }

/** Fades `el` out while its height (and vertical padding/margin) closes, so whatever is below glides up. */
export function collapseOut(el: Element, done: () => void, ms = 160) {
  const s = start(el)
  if (!s) return done()
  const h = el as HTMLElement
  run(h, [{ height: `${s.from ?? h.offsetHeight}px`, opacity: 1 }, CLOSED], ms, done)
}

/** The reverse of `collapseOut`: `el` opens from zero (or its current, interrupted) height and fades in. */
export function expandIn(el: Element, done: () => void, ms = 180) {
  const s = start(el)
  if (!s) return done()
  const h = el as HTMLElement
  run(h, [s.from == null ? CLOSED : { height: `${s.from}px`, opacity: 1 }, { height: `${h.offsetHeight}px`, opacity: 1 }], ms, done)
}

type Hook = (el: Element, done: () => void) => void

/**
 * Wraps `animate` so that the hooks Vue calls in one patch are decided together: more than `maxBatch`
 * at once (bulk archive, a filter that opens every block) skip the animation; so does `enabled() === false`.
 */
function batched(animate: Hook, maxBatch: number, enabled: () => boolean = () => true): Hook {
  let batch: [Element, () => void][] = []
  return (el, done) => {
    if (!enabled()) return done()
    batch.push([el, done])
    if (batch.length > 1) return
    queueMicrotask(() => {
      const items = batch
      batch = []
      for (const [e, d] of items) items.length > maxBatch ? d() : animate(e, d)
    })
  }
}

/**
 * Enter/leave hooks for a `<TransitionGroup :css="false">` whose rows should only animate right after
 * a user action (`arm()`), not on filter switches, reloads or realtime refreshes. A batch of more than
 * `maxBatch` rows changing at once (bulk archive, view switch) skips the animation.
 */
export function listMotion(opts: { windowMs?: number; maxBatch?: number } = {}) {
  // Vue patches within a tick of the action; keep the window short so a later refresh doesn't animate.
  const windowMs = opts.windowMs ?? 250, maxBatch = opts.maxBatch ?? 8
  let armedUntil = 0
  const armed = () => performance.now() < armedUntil
  return {
    arm() { armedUntil = performance.now() + windowMs },
    onEnter: batched(expandIn, maxBatch, armed),
    onLeave: batched(collapseOut, maxBatch, armed),
  }
}

/** Enter/leave hooks for a `<Transition :css="false">` around one block (a section, an expanded row); many at once stay instant. */
export const reveal = { onEnter: batched(expandIn, 3), onLeave: batched(collapseOut, 3) }
