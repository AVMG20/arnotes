import { ref, shallowRef, watch } from 'vue'
import { toast } from 'vue-sonner'
import { get, post } from '@/lib/api'
import type { InboxNotification } from '@/lib/types'
import { mergeSticky, rollbackRows } from '@/lib/inboxGroups'
import { snoozeLabel } from '@/lib/snooze'
import { connected, data, me, member, navigate, peekTaskId, project, taskById } from '@/stores/workspace'
import type { Task } from '@/lib/types'
import { onServerEvent } from '@/stores/realtime'
import { openNoteComment } from '@/stores/noteComments'

/*
 * Personal inbox (notifications) — backend: inbox.rs, contract: docs/openapi.yml → Inbox.
 * `unreadCount` is kept fresh for the sidebar badge (on workspace load, reconnect and every
 * targeted `notification` websocket event). The list itself loads lazily (InboxPage).
 */
export type InboxFilter = 'all' | 'unread' | 'mentions' | 'assigned'
export const INBOX_FILTERS: InboxFilter[] = ['unread', 'all', 'mentions', 'assigned']
const FILTER_KEY = 'arnotes-inbox-filter'
/** The Inbox page's remembered filter tab (default Unread). */
export function savedInboxFilter(): InboxFilter {
  try { const v = localStorage.getItem(FILTER_KEY) as InboxFilter; return INBOX_FILTERS.includes(v) ? v : 'unread' } catch { return 'unread' }
}
export function saveInboxFilter(v: InboxFilter) { try { localStorage.setItem(FILTER_KEY, v) } catch { /* private mode */ } }

export const unreadCount = ref(0)
export const notifications = shallowRef<InboxNotification[]>([])
export const inboxFilter = ref<InboxFilter>(savedInboxFilter())
export const showArchived = ref(false)
/** Snoozed view (server `snoozed=1`): only snoozed rows, soonest first; the filter tabs don't apply. */
export const showSnoozed = ref(false)
export const inboxLoading = ref(false)

let listLoaded = false

function fail(e: unknown) { toast.error(e instanceof Error ? e.message : String(e)) }

export async function loadCount() {
  if (!me.value || !data.value.group.id) return
  try { unreadCount.value = (await get<{ unread: number }>('/inbox/count')).unread } catch { /* badge is best effort */ }
}

let seq = 0
/** Unread tab: ids read in this session stay listed until the filter changes (see mergeSticky). */
const sticky = new Set<number>()
let lastQuery = ''
export async function loadInbox() {
  const mine = ++seq
  inboxLoading.value = true
  const q = showSnoozed.value ? 'filter=all&snoozed=1' : `filter=${inboxFilter.value}&archived=${showArchived.value ? 1 : 0}`
  if (q !== lastQuery) { sticky.clear(); lastQuery = q }
  try {
    const result = await get<{ notifications: InboxNotification[]; unread: number }>(`/inbox?${q}`)
    if (mine !== seq) return
    notifications.value = inboxFilter.value === 'unread' ? mergeSticky(notifications.value, result.notifications, sticky) : result.notifications
    unreadCount.value = result.unread
    listLoaded = true
  } catch (e) { if (mine === seq) fail(e) } finally { if (mine === seq) inboxLoading.value = false }
}

/** Patches local items, then calls the endpoint; rolls back on failure. */
async function mutate(path: string, body: object, patch: (n: InboxNotification) => InboxNotification | null, ids: number[] | 'all') {
  const before = notifications.value
  const groupId = data.value.group.id
  const hit = (n: InboxNotification) => ids === 'all' || ids.includes(n.id)
  notifications.value = before.flatMap(n => (hit(n) ? (patch(n) ?? []) : [n]))
  try { unreadCount.value = (await post<{ unread: number }>(path, body)).unread; return true }
  catch (e) {
    if (groupId === data.value.group.id && me.value) notifications.value = rollbackRows(before, notifications.value, hit)
    fail(e)
    return false
  }
}
const now = () => new Date().toISOString().slice(0, 19).replace('T', ' ')

export const markRead = (ids: number[]) => {
  if (inboxFilter.value === 'unread') for (const id of ids) sticky.add(id)
  return markReadNow(ids)
}
const markReadNow = (ids: number[]) => ids.length
  ? mutate('/inbox/read', { ids }, n => ({ ...n, read_at: n.read_at ?? now() }), ids) : Promise.resolve()
export const markUnread = (ids: number[]) => ids.length
  ? mutate('/inbox/read', { ids, unread: true }, n => ({ ...n, read_at: null }), ids) : Promise.resolve()
export const markAllRead = () => mutate('/inbox/read', { all: true }, n => ({ ...n, read_at: n.read_at ?? now() }), 'all')
/** Archived items leave the current (non-archived) list, and vice versa. */
export const archive = (ids: number[]) => ids.length
  ? mutate('/inbox/archive', { ids }, n => (showArchived.value ? { ...n, archived_at: now(), read_at: n.read_at ?? now() } : null), ids) : Promise.resolve()
export const unarchive = (ids: number[]) => ids.length
  ? mutate('/inbox/unarchive', { ids }, n => (showArchived.value ? null : { ...n, archived_at: null }), ids) : Promise.resolve()
/** Snoozed rows leave every list but the Snoozed view (where they move to the new time); `until` is local → sent as UTC. */
export function snooze(ids: number[], until: Date) {
  if (!ids.length) return Promise.resolve()
  const at = until.toISOString().slice(0, 19).replace('T', ' ')
  return mutate('/inbox/snooze', { ids, until: until.toISOString() }, n => (showSnoozed.value ? { ...n, snoozed_until: at, archived_at: null } : null), ids)
    .then(ok => { if (ok) toast(`Snoozed until ${snoozeLabel(until)}`) })
}
/** Back now, unread (like an ended snooze). */
export const unsnooze = (ids: number[]) => ids.length
  ? mutate('/inbox/unsnooze', { ids }, n => (showSnoozed.value ? null : { ...n, snoozed_until: null }), ids) : Promise.resolve()

/** "Olivia mentioned you" style sentence (without the task). */
export function describe(n: Pick<InboxNotification, 'kind' | 'actor_id' | 'source' | 'snippet'>) {
  const who = member(n.actor_id)?.name.split(' ')[0] ?? 'Someone'
  switch (n.kind) {
    case 'mentioned': return `${who} mentioned you${n.source === 'description' ? ' in the description' : n.source === 'note_comment' ? ' in a comment' : ''}`
    case 'assigned': return `${who} assigned you`
    case 'commented': return n.source === 'note_reply' ? `${who} replied` : `${who} commented`
    case 'status_changed': return `${who} changed the status`
    // `source` = the reminder's stage (server inbox.rs); older reminders have none and use the date.
    case 'due_soon': return n.source === 'overdue' ? 'Overdue' : n.source === 'today' ? 'Due today' : n.source === 'tomorrow' ? 'Due tomorrow'
      : n.snippet && n.snippet <= new Date().toLocaleDateString('en-CA') ? 'Due today' : 'Due tomorrow'
  }
}

/** Live task data when the workspace has it (title/status may have changed since the snapshot); null for note rows. */
export const liveTask = (n: InboxNotification): Task | InboxNotification['task'] => (n.task_id == null ? null : taskById.value.get(n.task_id) ?? n.task)

/** Opens what a notification is about: the task panel, or the note with its comment focused. */
export function openNotification(n: Pick<InboxNotification, 'task_id' | 'note_id' | 'comment_id'>) {
  if (n.note_id != null) openNoteComment(n.note_id, n.comment_id)
  else if (n.task_id != null) peekTaskId.value = n.task_id
}

/** Navigates to the Inbox page, optionally on a filter tab. */
export function openInbox(filter?: InboxFilter) {
  if (filter) saveInboxFilter(filter)
  navigate({ name: 'inbox' })
}

// ---------- lifecycle & realtime ----------
watch(() => [data.value.group.id, me.value?.id] as const, ([groupId, memberId], old) => {
  if (old && (old[0] !== groupId || old[1] !== memberId)) {
    seq++ // a list still loading is the old account's / workspace's
    inboxLoading.value = false
    notifications.value = []; listLoaded = false; unreadCount.value = 0
  }
  if (groupId && memberId) loadCount()
}, { immediate: true })
// Reconnect: notifications of the outage sent us no event.
watch(connected, v => { if (v) void (listLoaded ? loadInbox() : loadCount()) })

let reloadTimer: ReturnType<typeof setTimeout> | undefined
onServerEvent(m => {
  if (m.type !== 'notification') return
  const e = m as typeof m & { kind?: string; read_sync?: boolean }
  // Coalesce bursts; refresh whatever is loaded.
  clearTimeout(reloadTimer)
  reloadTimer = setTimeout(() => { if (listLoaded) loadInbox(); else loadCount() }, 150)
  const note = e as typeof e & { note_id?: number; comment_id?: number; source?: string }
  if (!e.read_sync && note.note_id != null && (e.kind === 'mentioned' || note.source === 'note_reply')) {
    const noteId = note.note_id, commentId = note.comment_id ?? null
    toast(describe({ kind: e.kind as InboxNotification['kind'], actor_id: e.actor_id ?? null, source: (note.source ?? '') as InboxNotification['source'], snippet: '' }), {
      action: { label: 'Open', onClick: () => openNoteComment(noteId, commentId) },
    })
    return
  }
  if (e.read_sync || (e.kind !== 'mentioned' && e.kind !== 'assigned') || e.task_id == null || e.task_id === peekTaskId.value) return
  const taskId = e.task_id
  const actor = member(e.actor_id)?.name.split(' ')[0] ?? 'Someone'
  const p = project(e.project_id)
  toast(`${actor} ${e.kind === 'mentioned' ? 'mentioned' : 'assigned'} you${p ? ` · ${p.identifier}` : ''}`, {
    action: { label: 'Open', onClick: () => { peekTaskId.value = taskId } },
  })
})
