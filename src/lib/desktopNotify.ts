/*
 * Opt-in desktop notifications for live inbox arrivals (no service worker: they only work while
 * a tab is open but hidden). Pure parts (preference, decision, text) are unit-tested.
 */
import type { InboxNotification } from '@/lib/types'

export const DESKTOP_NOTIFY_KEY = 'arnotes-desktop-notifications'

export const desktopNotificationsSupported = () => typeof window !== 'undefined' && 'Notification' in window

export function readDesktopPref(storage?: Pick<Storage, 'getItem'>): boolean {
  try { return (storage ?? localStorage).getItem(DESKTOP_NOTIFY_KEY) === '1' } catch { return false }
}
export function writeDesktopPref(on: boolean, storage?: Pick<Storage, 'setItem' | 'removeItem'>) {
  try { const s = storage ?? localStorage; if (on) s.setItem(DESKTOP_NOTIFY_KEY, '1'); else s.removeItem(DESKTOP_NOTIFY_KEY) } catch { /* private mode */ }
}

export interface NotifyContext {
  enabled: boolean
  permission: string | undefined   // Notification.permission, undefined when unsupported
  hidden: boolean                  // document.hidden
  meId: number | null | undefined
}
export type NotifyItem = Pick<InboxNotification, 'actor_id' | 'read_at' | 'archived_at'>

/** Notify only for someone else's new, unread item, when opted in, permitted and the tab is hidden. */
export function shouldNotify(ctx: NotifyContext, n: NotifyItem): boolean {
  if (!ctx.enabled || ctx.permission !== 'granted' || !ctx.hidden) return false
  if (ctx.meId != null && n.actor_id === ctx.meId) return false
  return !n.read_at && !n.archived_at
}

export interface NotificationText { title: string; body: string; tag: string }

/** Title = "ENG-12 Task title" (or the note's title), body = "Olivia mentioned you: snippet". `sentence` is inbox.ts `describe(n)`. */
export function buildNotificationText(
  n: Pick<InboxNotification, 'task_id' | 'kind' | 'snippet'> & {
    task: Pick<NonNullable<InboxNotification['task']>, 'identifier' | 'title'> | null; note_id?: number | null; note?: { title: string } | null
  },
  sentence: string,
): NotificationText {
  const title = (n.note_id != null ? n.note?.title || 'Untitled note' : [n.task?.identifier, n.task?.title].filter(Boolean).join(' ')) || 'Arnotes'
  // A due_soon snippet is the date, not text worth repeating.
  const snippet = n.kind === 'due_soon' ? '' : n.snippet.replace(/\s+/g, ' ').trim()
  const short = snippet.length > 140 ? `${snippet.slice(0, 139)}…` : snippet
  return { title, body: short ? `${sentence}: ${short}` : sentence, tag: n.note_id != null ? `arnotes-note-${n.note_id}` : `arnotes-task-${n.task_id}` }
}

/** Shows the notification; clicking focuses the window, runs `onOpen` and closes it. Returns null if not shown. */
export function showDesktopNotification(text: NotificationText, onOpen: () => void, icon?: string): Notification | null {
  if (!desktopNotificationsSupported()) return null
  try {
    // renotify: a repeat for the same task (same tag) alerts again instead of replacing silently.
    const notification = new Notification(text.title, { body: text.body, tag: text.tag, renotify: true, ...(icon ? { icon } : {}) } as NotificationOptions)
    notification.onclick = () => { window.focus(); onOpen(); notification.close() }
    return notification
  } catch { return null }   // e.g. Android Chrome requires a service worker
}
