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

/** Animatable (and any running animation on it stopped, so a quick re-toggle measures the real size). */
function ready(el: Element): el is HTMLElement {
  if (typeof (el as HTMLElement).animate !== 'function' || reducedMotion()) return false
  running.get(el as HTMLElement)?.cancel()
  return (el as HTMLElement).offsetHeight <= MAX_ANIMATED_HEIGHT
}

function run(el: HTMLElement, keyframes: Keyframe[], ms: number, done: () => void) {
  const prev = el.style.overflow
  el.style.overflow = 'hidden'
  const anim = el.animate(keyframes, { duration: ms, easing: EASE_OUT })
  running.set(el, anim)
  let finished = false
  const end = () => {
    if (finished) return
    finished = true
    el.style.overflow = prev
    if (running.get(el) === anim) running.delete(el)
    done()
  }
  anim.onfinish = end
  anim.oncancel = end
}

const CLOSED: Keyframe = { height: '0px', opacity: 0, paddingTop: '0px', paddingBottom: '0px', marginTop: '0px', marginBottom: '0px' }

/** Fades `el` out while its height (and vertical padding/margin) closes, so whatever is below glides up. */
export function collapseOut(el: Element, done: () => void, ms = 160) {
  if (!ready(el)) return done()
  run(el, [{ height: `${el.offsetHeight}px`, opacity: 1 }, CLOSED], ms, done)
}

/** The reverse of `collapseOut`: `el` opens from zero height and fades in. */
export function expandIn(el: Element, done: () => void, ms = 180) {
  if (!ready(el)) return done()
  run(el, [CLOSED, { height: `${el.offsetHeight}px`, opacity: 1 }], ms, done)
}

/**
 * Enter/leave hooks for a `<TransitionGroup :css="false">` whose rows should only animate right after
 * a user action (`arm()`), not on filter switches, reloads or realtime refreshes. A batch of more than
 * `maxBatch` rows changing at once (bulk archive, view switch) skips the animation.
 */
export function listMotion(opts: { windowMs?: number; maxBatch?: number } = {}) {
  const windowMs = opts.windowMs ?? 600, maxBatch = opts.maxBatch ?? 8
  let armedUntil = 0
  const armed = () => performance.now() < armedUntil
  function batcher(animate: (el: Element, done: () => void) => void) {
    let batch: [Element, () => void][] = []
    return (el: Element, done: () => void) => {
      if (!armed()) return done()
      batch.push([el, done])
      if (batch.length > 1) return
      // Vue calls the hook once per row in the same patch; decide once all of them are known.
      queueMicrotask(() => {
        const rows = batch
        batch = []
        for (const [e, d] of rows) rows.length > maxBatch ? d() : animate(e, d)
      })
    }
  }
  return {
    arm() { armedUntil = performance.now() + windowMs },
    onEnter: batcher(expandIn),
    onLeave: batcher(collapseOut),
  }
}

/** Plain enter/leave hooks for a `<Transition :css="false">` around one block (a section, an expanded row). */
export const reveal = { onEnter: (el: Element, done: () => void) => expandIn(el, done), onLeave: (el: Element, done: () => void) => collapseOut(el, done) }
