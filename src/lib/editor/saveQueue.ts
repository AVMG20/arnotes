// Autosave behind the note editor and the task description. One queue per kind of document:
//   - one request per document at a time, so an older save can never land after a newer one;
//   - edits made meanwhile are merged and sent next;
//   - a failed patch is kept (merged under later edits) and sent again, so text typed offline
//     survives a closed panel, a switch to another document and reopening it.
// Pure logic (no Vue, no stores) apart from `saveOnUnload`; memory only, nothing is written to disk.

export type SaveOutcome<P, R> =
  | { id: number; patch: P; ok: true; result: R }
  /** `first`: the previous attempt for this document (if any) had succeeded. */
  | { id: number; patch: P; ok: false; error: unknown; first: boolean }

interface Entry<P> {
  sending: P | null
  waiting: P | null
  failed: boolean
  error: unknown
  attempts: number
  timer?: ReturnType<typeof setTimeout>
  waiters: (() => void)[]
}

export interface SaveQueueOptions<P, R> {
  send: (id: number, patch: P) => Promise<R>
  /** Could the same request work later (offline, server error)? Default: always. */
  retryable?: (error: unknown) => boolean
  /** Waits before automatic retries, the last one repeats; empty = only `retry()` and new edits. */
  retryDelays?: number[]
}

export function createSaveQueue<P extends object, R>({ send, retryable = () => true, retryDelays = [] }: SaveQueueOptions<P, R>) {
  const entries = new Map<number, Entry<P>>()
  const listeners = new Set<(outcome: SaveOutcome<P, R>) => void>()

  function pump(id: number, entry: Entry<P>) {
    if (entry.sending || !entry.waiting) return
    clearTimeout(entry.timer)
    const patch = entry.waiting
    entry.sending = patch
    entry.waiting = null
    send(id, patch).then(
      result => settle(id, entry, { id, patch, ok: true, result }),
      error => settle(id, entry, { id, patch, ok: false, error, first: !entry.failed }),
    )
  }
  function settle(id: number, entry: Entry<P>, outcome: SaveOutcome<P, R>) {
    entry.sending = null
    if (entries.get(id) !== entry) { wake(entry); return } // cleared meanwhile
    entry.failed = !outcome.ok
    if (outcome.ok) {
      entry.attempts = 0
      if (entry.waiting) pump(id, entry)
      else entries.delete(id)
    } else {
      entry.waiting = { ...outcome.patch, ...entry.waiting } // newer edits win
      entry.error = outcome.error
      if (retryDelays.length && retryable(outcome.error)) {
        entry.timer = setTimeout(() => pump(id, entry), retryDelays[Math.min(entry.attempts++, retryDelays.length - 1)])
      }
    }
    if (!entry.sending) wake(entry)
    for (const fn of listeners) fn(outcome)
  }
  function wake(entry: Entry<P>) { for (const fn of entry.waiters.splice(0)) fn() }

  return {
    save(id: number, patch: P) {
      let entry = entries.get(id)
      if (!entry) entries.set(id, entry = { sending: null, waiting: null, failed: false, error: null, attempts: 0, waiters: [] })
      entry.waiting = { ...entry.waiting, ...patch }
      pump(id, entry)
    },
    /** What the server hasn't confirmed yet, or null. */
    unsaved(id: number): P | null {
      const entry = entries.get(id)
      return entry ? { ...entry.sending, ...entry.waiting } as P : null
    },
    allUnsaved(): [number, P][] { return [...entries].map(([id, e]) => [id, { ...e.sending, ...e.waiting } as P]) },
    /** The last attempt failed and nothing is on its way. */
    failed(id: number) { const entry = entries.get(id); return !!entry && entry.failed && !entry.sending },
    /** Some document is waiting for the server to come back. */
    failing() { return [...entries.values()].some(e => e.failed && retryable(e.error)) },
    /** Resolves once no request for this document is in flight (saved, or failed). */
    idle(id: number): Promise<void> {
      const entry = entries.get(id)
      return entry?.sending ? new Promise(resolve => { entry.waiters.push(resolve) }) : Promise.resolve()
    },
    /** Sends failed patches again: one document, or every one that may work now (reconnected). */
    retry(id?: number) {
      for (const [key, entry] of entries) if (id === undefined ? entry.failed && retryable(entry.error) : key === id) pump(key, entry)
    },
    clear() {
      for (const entry of entries.values()) { clearTimeout(entry.timer); if (!entry.sending) wake(entry) }
      entries.clear()
    },
    onSettled(fn: (outcome: SaveOutcome<P, R>) => void) { listeners.add(fn); return () => { listeners.delete(fn) } },
  }
}
export type SaveQueue<P extends object, R> = ReturnType<typeof createSaveQueue<P, R>>

/** Browsers refuse `keepalive` requests once their bodies add up to more than 64 KiB. */
const KEEPALIVE_BYTES = 60_000
/** Splits unsaved patches into request bodies that fit in `keepalive` requests and ids that don't. */
export function keepaliveBatch<P>(unsaved: [number, P][], limit = KEEPALIVE_BYTES) {
  const bodies: { id: number; body: string }[] = []
  const tooLarge: number[] = []
  let left = limit
  for (const [id, patch] of unsaved) {
    const body = JSON.stringify(patch)
    const size = new TextEncoder().encode(body).length
    if (size > left) { tooLarge.push(id); continue }
    left -= size
    bodies.push({ id, body })
  }
  return { bodies, tooLarge }
}

/**
 * Closing the page: unsaved patches go out as `keepalive` requests to `url(id)`. When that can't work
 * (too large, or the server is unreachable) the browser asks before leaving. Editors hand their last
 * keystrokes to the queue first, from capturing listeners on the same events.
 */
export function saveOnUnload<P extends object, R>(queue: SaveQueue<P, R>, url: (id: number) => string | null, method: 'PATCH' | 'PUT' = 'PATCH') {
  window.addEventListener('beforeunload', e => {
    if (queue.failing() || keepaliveBatch(queue.allUnsaved()).tooLarge.length) e.preventDefault()
  })
  window.addEventListener('pagehide', () => {
    for (const { id, body } of keepaliveBatch(queue.allUnsaved()).bodies) {
      const target = url(id)
      if (target) fetch(target, { method, credentials: 'include', keepalive: true, headers: { 'Content-Type': 'application/json' }, body }).catch(() => {})
    }
  })
}
