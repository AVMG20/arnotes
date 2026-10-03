import { ref, watch } from 'vue'
import { get } from '@/lib/api'
import type { InboxNotification } from '@/lib/types'
import {
  buildNotificationText, desktopNotificationsSupported, readDesktopPref, shouldNotify, showDesktopNotification, writeDesktopPref,
} from '@/lib/desktopNotify'
import { applyUnreadBadge, baseIconHref } from '@/lib/unreadBadge'
import { describe, unreadCount } from '@/stores/inbox'
import { onServerEvent } from '@/stores/realtime'
import { me, peekTaskId, project, taskById } from '@/stores/workspace'
import { noteById } from '@/stores/notes'
import { openNoteComment } from '@/stores/noteComments'

/*
 * Things that react to the inbox outside the Inbox page (imported once from App.vue):
 *  - tab title "(N) Arnotes" + favicon badge from `unreadCount` (reset on logout),
 *  - opt-in desktop notifications for live `notification` websocket events while the tab is hidden.
 */

// ---------- tab title + favicon ----------
watch([unreadCount, () => me.value?.id], ([count, memberId]) => applyUnreadBadge(memberId != null ? count : 0), { immediate: true })

// ---------- desktop notifications ----------
export const desktopEnabled = ref(readDesktopPref())
export const desktopPermission = ref<NotificationPermission | undefined>(desktopNotificationsSupported() ? Notification.permission : undefined)

/** Turns the preference on/off; turning on asks for permission. Resolves to what ended up being true. */
export async function setDesktopNotifications(on: boolean): Promise<'on' | 'off' | 'denied' | 'unsupported'> {
  if (!desktopNotificationsSupported()) return 'unsupported'
  if (!on) { desktopEnabled.value = false; writeDesktopPref(false); return 'off' }
  let permission = Notification.permission
  if (permission === 'default') {
    try { permission = await Notification.requestPermission() } catch { permission = 'denied' }
  }
  desktopPermission.value = permission
  const granted = permission === 'granted'
  desktopEnabled.value = granted
  writeDesktopPref(granted)
  return granted ? 'on' : 'denied'
}
export function refreshDesktopPermission() {
  if (desktopNotificationsSupported()) desktopPermission.value = Notification.permission
}

/** About a task (`task_id`) or a note comment (`note_id` + `comment_id`). */
type AlertEvent = { notification_id: number; task_id?: number; note_id?: number; comment_id?: number; kind: string; source?: string; actor_id?: number | null; project_id?: number }
const ctx = () => ({ enabled: desktopEnabled.value, permission: desktopNotificationsSupported() ? Notification.permission : undefined, hidden: document.hidden, meId: me.value?.id })

// Events are batched: one `GET /inbox` per burst (e.g. a bulk assign) instead of one per event.
// No per-id dedupe on purpose: the server merges repeat comments / status changes into the same
// unread row (same id), and each of those should alert again (same `tag` replaces the old one).
let pending: AlertEvent[] = []
let flushTimer: ReturnType<typeof setTimeout> | null = null

onServerEvent(m => {
  if (m.type !== 'notification') return
  const e = m as typeof m & { kind?: string; source?: string; read_sync?: boolean; notification_id?: number; note_id?: number; comment_id?: number }
  if (e.read_sync || e.notification_id == null || (e.task_id == null && e.note_id == null) || !e.kind) return
  if (!shouldNotify(ctx(), { actor_id: e.actor_id ?? null, read_at: null, archived_at: null })) return
  pending = [...pending.filter(p => p.notification_id !== e.notification_id), {
    notification_id: e.notification_id, task_id: e.task_id, note_id: e.note_id, comment_id: e.comment_id, kind: e.kind, source: e.source, actor_id: e.actor_id, project_id: e.project_id,
  }]
  flushTimer ??= setTimeout(() => { flushTimer = null; void flush() }, 250)
})

async function flush() {
  const batch = pending
  pending = []
  let fetched: InboxNotification[] = []
  try { fetched = (await get<{ notifications: InboxNotification[] }>('/inbox?filter=unread&archived=0')).notifications } catch { /* fall back below */ }
  for (const e of batch) notifyOne(e, fetched.find(x => x.id === e.notification_id))
}

function notifyOne(e: AlertEvent, found: InboxNotification | undefined) {
  if (e.note_id != null) return notifyNote(e, e.note_id, found)
  const taskId = e.task_id
  if (taskId == null) return
  let n = found
  if (!n) {
    const t = taskById.value.get(taskId)
    if (!t) return
    n = {
      id: e.notification_id, kind: e.kind as InboxNotification['kind'], source: e.source ?? '', task_id: taskId, project_id: e.project_id ?? t.project_id,
      actor_id: e.actor_id ?? null, comment_id: null, snippet: '', created_at: '', read_at: null, archived_at: null,
      task: { id: t.id, project_id: t.project_id, seq: t.seq, title: t.title, status: t.status, priority: t.priority, identifier: `${project(t.project_id)?.identifier ?? ''}-${t.seq}` },
    } as InboxNotification
  }
  // Re-check with the fetched item (it may have been read in another tab meanwhile) and the tab state now.
  if (!shouldNotify(ctx(), n)) return
  showDesktopNotification(buildNotificationText(n, describe(n)), () => { peekTaskId.value = taskId }, baseIconHref())
}

function notifyNote(e: AlertEvent, noteId: number, found: InboxNotification | undefined) {
  const n = found ?? {
    id: e.notification_id, kind: e.kind as InboxNotification['kind'], source: (e.source ?? '') as InboxNotification['source'], task_id: null, project_id: null,
    actor_id: e.actor_id ?? null, comment_id: e.comment_id ?? null, snippet: '', created_at: '', read_at: null, archived_at: null, task: null,
    note_id: noteId, note: { id: noteId, title: noteById.value.get(noteId)?.title ?? '' },
  } satisfies InboxNotification
  if (!shouldNotify(ctx(), n)) return
  showDesktopNotification(buildNotificationText(n, describe(n)), () => openNoteComment(noteId, n.comment_id), baseIconHref())
}
