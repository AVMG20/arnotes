import { ref } from 'vue'

/**
 * A drag-to-resize width persisted in localStorage. `edge` is the side of the element the handle sits on:
 * 'left' grows when dragged left (panels docked right), 'right' grows when dragged right.
 */
export function useResizableWidth(opts: { key: string; initial: number; min: number; max: () => number; edge: 'left' | 'right' }) {
  const clamp = (w: number) => Math.round(Math.max(opts.min, Math.min(w, Math.max(opts.min, opts.max()))))
  const read = () => { try { return Number(localStorage.getItem(opts.key)) || opts.initial } catch { return opts.initial } }
  const width = ref(clamp(read()))
  const resizing = ref(false)
  const save = () => { try { localStorage.setItem(opts.key, String(width.value)) } catch { /* private mode */ } }

  function start(e: PointerEvent) {
    const handle = e.currentTarget as HTMLElement
    handle.setPointerCapture(e.pointerId)
    resizing.value = true
    const startX = e.clientX
    const startWidth = width.value
    const move = (ev: PointerEvent) => {
      const delta = ev.clientX - startX
      width.value = clamp(startWidth + (opts.edge === 'left' ? -delta : delta))
    }
    const end = () => {
      resizing.value = false
      handle.removeEventListener('pointermove', move)
      handle.removeEventListener('pointerup', end)
      handle.removeEventListener('pointercancel', end)
      save()
    }
    handle.addEventListener('pointermove', move)
    handle.addEventListener('pointerup', end)
    handle.addEventListener('pointercancel', end)
  }
  function onKey(e: KeyboardEvent) {
    const step = e.shiftKey ? 60 : 16
    const grow = opts.edge === 'left' ? 'ArrowLeft' : 'ArrowRight'
    const shrink = opts.edge === 'left' ? 'ArrowRight' : 'ArrowLeft'
    if (e.key === grow) width.value = clamp(width.value + step)
    else if (e.key === shrink) width.value = clamp(width.value - step)
    else return
    e.preventDefault(); save()
  }
  function reset() { width.value = clamp(opts.initial); save() }
  return { width, resizing, start, onKey, reset, min: opts.min }
}
