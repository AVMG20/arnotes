import { computed, ref, shallowRef, watch } from 'vue'
import { toast } from 'vue-sonner'
import type { ActivityItem, CommentItem, NoteSummary, SavedView, Task } from '@/lib/types'
import {
  activeProjectId, activityBus, applyRemoteTask, connected, data, me, navigate, noWorkspace, onWorkspaceDeleted, peekTaskId, projectById, queueRefresh, refresh, refreshArchivedIfLoaded, removeRemoteTask, taskById,
} from '@/stores/workspace'

/*
 * Realtime collaboration over /api/ws (protocol: docs/openapi.yml → Realtime).
 * Persisted mutation events patch the store (task_changed carries the full task) or coalesce a
 * snapshot refetch; ephemeral signals (presence, typing, live drafts) live only here.
 *
 * NOTE: workspace.ts imports this module, so nothing here may touch workspace exports at module
 * evaluation time — only inside functions (watchers are installed lazily on first connect).
 */

export interface PresenceEntry { member_id: number; task_id: number | null; project_id: number | null }
export type DraftField = 'description' | 'title'
export interface RemoteDraft { member_id: number; content: string; at: number }
export type ClientMessage =
  | { type: 'presence'; task_id: number | null; project_id: number | null }
  | { type: 'typing'; task_id: number; target: 'comment'; active?: boolean }
  | { type: 'draft'; task_id: number; field: DraftField; content: string }
  | { type: 'note_editing'; note_id: number; active?: boolean }
  | { type: 'ping' }
export interface ServerEvent {
  type: string; group_id?: number; actor_id?: number; task_id?: number; project_id?: number
  task?: Task; comment?: CommentItem; update?: ActivityItem; comment_id?: number; deleted?: boolean
  online?: PresenceEntry[]; field?: DraftField; content?: string; active?: boolean
  related_ids?: number[]   // relation_changed: both task ids
  member_ids?: number[]    // watchers_changed
  view?: SavedView; view_id?: number; owner_id?: number   // view_changed
  note?: NoteSummary; id?: number   // note: {note} or {id, deleted: true}
  note_id?: number                  // note_editing
}

const TYPING_TTL = 4000
const DRAFT_TTL = 5000
const TYPING_THROTTLE = 2000
const DRAFT_THROTTLE = 250
const HEARTBEAT = 25000
/** "X is editing" on a note: sent on focus and while typing (≤ 1 per 10 s); receivers expire it after 30 s. */
const NOTE_EDITING_TTL = 30000
const NOTE_EDITING_THROTTLE = 10000

// ---------- state ----------
/** Members online in this workspace and what they are looking at (includes me). */
export const online = shallowRef<PresenceEntry[]>([])
export const onlineIds = computed(() => new Set(online.value.map(o => o.member_id)))
export const presenceOf = (memberId: number) => online.value.find(o => o.member_id === memberId)
/** Other members currently viewing a task. */
export const viewersOf = (taskId: number) => online.value.filter(o => o.task_id === taskId && o.member_id !== me.value?.id).map(o => o.member_id)
/** Latest activity-relevant event (comment, task_update, task_changed). */
export const lastActivityEvent = shallowRef<ServerEvent | null>(null)

const typing = ref<Record<number, Record<number, number>>>({})
const noteEditors = ref<Record<number, Record<number, number>>>({})
const drafts = ref<Record<string, RemoteDraft>>({})
const timers = new Map<string, ReturnType<typeof setTimeout>>()
const draftKey = (taskId: number, field: DraftField) => `${taskId}:${field}`

/** Member ids currently typing a comment on `taskId` (never me). */
export const typingIn = (taskId: number): number[] => Object.keys(typing.value[taskId] ?? {}).map(Number)
/** Member ids currently editing note `noteId` (never me). */
export const editingNote = (noteId: number): number[] => Object.keys(noteEditors.value[noteId] ?? {}).map(Number)
/** Live remote draft of a task field, or null. */
export const draftFor = (taskId: number, field: DraftField): RemoteDraft | null => drafts.value[draftKey(taskId, field)] ?? null

function expire(key: string, ms: number, fn: () => void) {
  clearTimeout(timers.get(key))
  timers.set(key, setTimeout(() => { timers.delete(key); fn() }, ms))
}
function setTyping(taskId: number, memberId: number, active: boolean) {
  const key = `typing:${taskId}:${memberId}`
  const current = { ...(typing.value[taskId] ?? {}) }
  if (active) { current[memberId] = Date.now(); expire(key, TYPING_TTL, () => setTyping(taskId, memberId, false)) }
  else { delete current[memberId]; clearTimeout(timers.get(key)); timers.delete(key) }
  const next = { ...typing.value }
  if (Object.keys(current).length) next[taskId] = current; else delete next[taskId]
  typing.value = next
}
function setNoteEditor(noteId: number, memberId: number, active: boolean) {
  const key = `note:${noteId}:${memberId}`
  const current = { ...(noteEditors.value[noteId] ?? {}) }
  if (active) { current[memberId] = Date.now(); expire(key, NOTE_EDITING_TTL, () => setNoteEditor(noteId, memberId, false)) }
  else { delete current[memberId]; clearTimeout(timers.get(key)); timers.delete(key) }
  const next = { ...noteEditors.value }
  if (Object.keys(current).length) next[noteId] = current; else delete next[noteId]
  noteEditors.value = next
}
function setDraft(taskId: number, field: DraftField, draft: RemoteDraft | null) {
  const key = draftKey(taskId, field)
  const next = { ...drafts.value }
  if (draft) { next[key] = draft; expire(`draft:${key}`, DRAFT_TTL, () => setDraft(taskId, field, null)) }
  else { delete next[key]; clearTimeout(timers.get(`draft:${key}`)); timers.delete(`draft:${key}`) }
  drafts.value = next
}
function clearMember(memberId: number) {
  for (const [taskId, members] of Object.entries(typing.value)) if (memberId in members) setTyping(Number(taskId), memberId, false)
  for (const [noteId, members] of Object.entries(noteEditors.value)) if (memberId in members) setNoteEditor(Number(noteId), memberId, false)
  for (const [key, d] of Object.entries(drafts.value)) if (d.member_id === memberId) {
    const [taskId, field] = key.split(':')
    setDraft(Number(taskId), field as DraftField, null)
  }
}
function resetEphemeral() {
  for (const t of timers.values()) clearTimeout(t)
  timers.clear()
  typing.value = {}
  noteEditors.value = {}
  drafts.value = {}
  online.value = []
}

// ---------- socket ----------
let socket: WebSocket | null = null
let retry: ReturnType<typeof setTimeout> | undefined
let heartbeat: ReturnType<typeof setInterval> | undefined
let attempt = 0
let intentional = false
let everConnected = false
/** Workspace this socket gets events of (`hello`): the session's active one when it connected. */
let socketGroup: number | null = null
/** A ping went out and nothing came back yet. */
let awaitingReply = false

export function send(message: ClientMessage) {
  if (socket?.readyState !== WebSocket.OPEN) return false
  socket.send(JSON.stringify(message))
  return true
}

export function connectRealtime() {
  if (!me.value || socket) return
  installWatchers()
  intentional = false
  socketGroup = null
  awaitingReply = false
  clearTimeout(retry)
  const ws = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/api/ws`)
  socket = ws
  ws.onopen = () => {
    connected.value = true
    attempt = 0
    // Changes made before this moment sent us no event: after an outage, and on the first connect
    // those between the server reading the snapshot and this socket opening.
    queueRefresh(everConnected ? undefined : 1000)
    everConnected = true
    lastPresence = ''
    syncPresence()
    if (myNoteEditing) { myNoteEditing.sentAt = 0; noteEditingActivity(myNoteEditing.noteId) }
    clearInterval(heartbeat)
    heartbeat = setInterval(checkAlive, HEARTBEAT)
  }
  ws.onmessage = event => {
    if (socket !== ws) return
    awaitingReply = false
    let message: ServerEvent
    try { message = JSON.parse(event.data) } catch { return }
    if (message && typeof message.type === 'string') handle(message)
  }
  ws.onclose = event => {
    if (socket !== ws) return
    detach()
    // Without a workspace there is nothing to connect to; the group watcher connects once there is one.
    if (intentional || !me.value || noWorkspace.value) return
    if (event.code === 4401 || event.code === 4403) {
      // Session ended or removed from the workspace: let the snapshot decide (sign-in / onboarding).
      refresh().then(() => { if (me.value && !noWorkspace.value) retry = setTimeout(connectRealtime, 2000) })
      return
    }
    retry = setTimeout(connectRealtime, Math.min(1000 * 2 ** attempt++, 15000))
  }
  ws.onerror = () => ws.close()
}
function detach() {
  socket = null
  connected.value = false
  clearInterval(heartbeat)
  resetEphemeral()
}
/**
 * Heartbeat. After sleep or a network switch a dead connection can look open for many minutes (no
 * close event), silently missing every change: no answer to the previous ping means it is gone.
 */
function checkAlive() {
  const ws = socket
  if (ws?.readyState !== WebSocket.OPEN) return
  if (awaitingReply) { detach(); ws.close(); connectRealtime(); return }
  awaitingReply = send({ type: 'ping' })
}
/** Back online, or the tab is looked at again: don't wait for the next heartbeat or retry. */
let wakeCheck: ReturnType<typeof setTimeout> | undefined
function wake() {
  if (document.hidden || intentional || !me.value || noWorkspace.value) return
  if (!socket) { attempt = 0; connectRealtime(); return }
  if (!awaitingReply) checkAlive()
  clearTimeout(wakeCheck)
  wakeCheck = setTimeout(() => { if (awaitingReply) checkAlive() }, 5000)
}
export function disconnectRealtime() {
  intentional = true
  clearTimeout(retry)
  const ws = socket
  detach()
  everConnected = false
  ws?.close()
}

/** Extra subscribers (e.g. stores/inbox.ts) see every server event before it is dispatched. */
const listeners = new Set<(m: ServerEvent) => void>()
export function onServerEvent(fn: (m: ServerEvent) => void) { listeners.add(fn); return () => { listeners.delete(fn) } }

function handle(m: ServerEvent) {
  if (m.type === 'hello') {
    socketGroup = m.group_id ?? null
    // The active workspace was switched in another tab: this one follows (it shares the session).
    if (socketGroup != null && data.value.group.id && socketGroup !== data.value.group.id) queueRefresh(0)
    return
  }
  // An event of another workspace than the one shown (a switch is on its way) must not end up in this one's data.
  if (m.group_id != null && data.value.group.id && m.group_id !== data.value.group.id && m.type !== 'group_deleted') return
  const mine = m.actor_id != null && m.actor_id === me.value?.id
  for (const fn of listeners) { try { fn(m) } catch (e) { console.error(e) } }
  switch (m.type) {
    case 'pong': return
    case 'notification': return // personal inbox event, handled by stores/inbox.ts
    case 'today_changed': return // my Home "Pinned" tasks (another tab of mine), handled by stores/pinned.ts
    case 'presence_state': {
      online.value = m.online ?? []
      const ids = onlineIds.value
      for (const d of Object.values(drafts.value)) if (!ids.has(d.member_id)) clearMember(d.member_id)
      for (const members of Object.values(typing.value)) for (const id of Object.keys(members)) if (!ids.has(Number(id))) clearMember(Number(id))
      for (const members of Object.values(noteEditors.value)) for (const id of Object.keys(members)) if (!ids.has(Number(id))) clearMember(Number(id))
      return
    }
    case 'typing':
      if (!mine && m.task_id != null && m.actor_id != null) setTyping(m.task_id, m.actor_id, m.active !== false)
      return
    case 'draft':
      if (!mine && m.task_id != null && m.actor_id != null && (m.field === 'description' || m.field === 'title') && typeof m.content === 'string')
        setDraft(m.task_id, m.field, { member_id: m.actor_id, content: m.content, at: Date.now() })
      return
    case 'note_editing':
      if (!mine && m.note_id != null && m.actor_id != null) setNoteEditor(m.note_id, m.actor_id, m.active !== false)
      return
    case 'resync': queueRefresh(); return
    case 'group_deleted': if (m.group_id != null) onWorkspaceDeleted(m.group_id); return // workspace deleted by an admin: switch to another
    case 'task_changed':
      if (m.task) {
        applyRemoteTask(m.task, !!mine)
        // A saved value that equals the live draft makes the draft redundant.
        for (const field of ['description', 'title'] as const) {
          const d = draftFor(m.task.id, field)
          if (d && d.member_id === m.actor_id && d.content === m.task[field]) setDraft(m.task.id, field, null)
        }
      } else queueRefresh()
      bumpActivity(m)
      return
    case 'task_deleted':
      if (m.task_id == null) { queueRefresh(); return }
      if (m.task_id === peekTaskId.value) { peekTaskId.value = null; if (!mine) toast('This task was deleted') }
      removeRemoteTask(m.task_id)
      return
    case 'comment':
      if (!mine && m.actor_id != null && m.task_id != null && !m.deleted) setTyping(m.task_id, m.actor_id, false)
      bumpActivity(m)
      return
    case 'note': case 'note_comment':
      return // notes list + open editor: stores/notes.ts, comments: stores/noteComments.ts (onServerEvent); never a workspace refetch
    case 'watchers_changed': case 'trash_changed': case 'view_changed': case 'template_changed':
      return // handled by onServerEvent subscribers (TaskWatchers, ProjectTrash, stores/views.ts, stores/transfer.ts)
    case 'ai_config_changed':
      return // lib/editor/ai.ts refetches /api/ai/config (onServerEvent)
    case 'task_update':
      bumpActivity(m)
      return
    case 'relation_changed': {
      // Snapshot carries relations; the open task panel reloads its history (both sides get events).
      queueRefresh()
      const open = peekTaskId.value
      if (open != null && m.related_ids?.includes(open)) bumpActivity({ ...m, type: 'task_changed', task_id: open, task: undefined })
      return
    }
    case 'project_archived': case 'project_restored': case 'project_deleted': {
      // Another client archived / restored / deleted a project: drop or re-add it in the sidebar
      // (snapshot) and keep the "Archived projects" list current.
      if (!mine && m.project_id != null && m.project_id === activeProjectId.value && m.type !== 'project_restored') {
        const name = projectById.value.get(m.project_id)?.name
        peekTaskId.value = null
        navigate({ name: 'home' })
        toast(`${name ? `"${name}"` : 'This project'} was ${m.type === 'project_archived' ? 'archived' : 'deleted'}`)
      }
      queueRefresh()
      void refreshArchivedIfLoaded()
      return
    }
    default:
      // project/field/label/member/group changes: coalesce bursts into one snapshot fetch.
      queueRefresh()
  }
}
function bumpActivity(m: ServerEvent) {
  lastActivityEvent.value = m
  activityBus.value++
}

// ---------- presence ----------
let lastPresence = ''
let watchersInstalled = false
function currentPresence() {
  const taskId = peekTaskId.value
  const projectId = activeProjectId.value ?? (taskId != null ? taskById.value.get(taskId)?.project_id ?? null : null)
  return { task_id: taskId, project_id: projectId }
}
function syncPresence() {
  const p = currentPresence()
  const key = JSON.stringify(p)
  if (key === lastPresence) return
  if (send({ type: 'presence', ...p })) lastPresence = key
}
function installWatchers() {
  if (watchersInstalled) return
  watchersInstalled = true
  watch([peekTaskId, activeProjectId], syncPresence)
  // The session's workspace changed under us (joined by invite, switched in another tab): events come from the old one.
  watch(() => data.value.group.id, id => {
    if (!id || (socket && (socketGroup == null || socketGroup === id))) return
    disconnectRealtime(); connectRealtime()
  })
  window.addEventListener('online', wake)
  document.addEventListener('visibilitychange', wake)
}

// ---------- outgoing throttles ----------
const typingSentAt = new Map<number, number>()
/** Call on every keystroke in a comment composer; sends at most every 2s. */
export function notifyTyping(taskId: number) {
  const now = Date.now()
  if (now - (typingSentAt.get(taskId) ?? 0) < TYPING_THROTTLE) return
  if (send({ type: 'typing', task_id: taskId, target: 'comment' })) typingSentAt.set(taskId, now)
}
/** Call when the composer is sent/cleared/left, so others drop the indicator immediately. */
export function stopTyping(taskId: number) {
  if (!typingSentAt.has(taskId)) return
  typingSentAt.delete(taskId)
  send({ type: 'typing', task_id: taskId, target: 'comment', active: false })
}

let myNoteEditing: { noteId: number; sentAt: number } | null = null
/**
 * Call when I focus a shared note's editor and on every edit: tells the note's audience "I am
 * editing" (server checks edit rights), at most every 10 s.
 */
export function noteEditingActivity(noteId: number) {
  if (myNoteEditing && myNoteEditing.noteId !== noteId) stopNoteEditing()
  const now = Date.now()
  if (myNoteEditing && now - myNoteEditing.sentAt < NOTE_EDITING_THROTTLE) return
  myNoteEditing = { noteId, sentAt: send({ type: 'note_editing', note_id: noteId }) ? now : 0 }
}
/** Call on blur / leaving the note, so others drop the indicator immediately. */
export function stopNoteEditing() {
  if (!myNoteEditing) return
  send({ type: 'note_editing', note_id: myNoteEditing.noteId, active: false })
  myNoteEditing = null
}

const draftState = new Map<string, { timer?: ReturnType<typeof setTimeout>; pending?: string; sent?: string }>()
/** Live-draft broadcast of a field while editing: leading + trailing, at most every 250ms. */
export function sendDraft(taskId: number, field: DraftField, content: string) {
  const key = draftKey(taskId, field)
  const s = draftState.get(key) ?? {}
  draftState.set(key, s)
  s.pending = content
  if (s.timer) return
  const flush = () => {
    if (s.pending !== undefined && s.pending !== s.sent) {
      send({ type: 'draft', task_id: taskId, field, content: s.pending })
      s.sent = s.pending
      s.timer = setTimeout(flush, DRAFT_THROTTLE)
    } else {
      s.timer = undefined
      draftState.delete(key)
    }
  }
  flush()
}
