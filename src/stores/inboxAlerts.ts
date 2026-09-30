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

const shown = new Set<number>()

onServerEvent(async m => {
  if (m.type !== 'notification') return
  const e = m as typeof m & { kind?: string; read_sync?: boolean; notification_id?: number }
  if (e.read_sync || e.notification_id == null || e.task_id == null || !e.kind) return
  const ctx = { enabled: desktopEnabled.value, permission: desktopNotificationsSupported() ? Notification.permission : undefined, hidden: document.hidden, meId: me.value?.id }
  if (!shouldNotify(ctx, { actor_id: e.actor_id ?? null, read_at: null, archived_at: null })) return
  if (shown.has(e.notification_id)) return
  shown.add(e.notification_id)
  if (shown.size > 200) shown.delete(shown.values().next().value as number)
  const taskId = e.task_id
  let n: InboxNotification | undefined
  try { n = (await get<{ notifications: InboxNotification[] }>('/inbox?filter=unread&archived=0')).notifications.find(x => x.id === e.notification_id) } catch { /* fall back below */ }
  if (!n) {
    const t = taskById.value.get(taskId)
    if (!t) return
    n = {
      id: e.notification_id, kind: e.kind as InboxNotification['kind'], source: '', task_id: taskId, project_id: e.project_id ?? t.project_id,
      actor_id: e.actor_id ?? null, comment_id: null, snippet: '', created_at: '', read_at: null, archived_at: null,
      task: { id: t.id, project_id: t.project_id, seq: t.seq, title: t.title, status: t.status, priority: t.priority, identifier: `${project(t.project_id)?.identifier ?? ''}-${t.seq}` },
    } as InboxNotification
  }
  // Re-check with the fetched item (it may have been read in another tab meanwhile) and the tab state now.
  if (!shouldNotify({ ...ctx, hidden: document.hidden }, n)) return
  showDesktopNotification(buildNotificationText(n, describe(n)), () => { peekTaskId.value = taskId }, baseIconHref())
})
