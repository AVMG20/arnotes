<script setup lang="ts">
import { computed, onUnmounted, ref, watch } from 'vue'
import { History, SendHorizontal } from '@lucide/vue'
import { toast } from 'vue-sonner'
import { Button } from '@/components/ui/button'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import RichEditor from '@/components/editor/RichEditor.vue'
import TaskComment from '@/components/task/TaskComment.vue'
import { del, get, post } from '@/lib/api'
import { taskUploader } from '@/lib/attachments'
import type { ActivityItem, CommentItem, Member, TaskActivity } from '@/lib/types'
import { timeAgo } from '@/lib/meta'
import { connected, member, taskById } from '@/stores/workspace'
import { lastActivityEvent, notifyTyping, stopTyping, typingIn } from '@/stores/realtime'

const props = withDefaults(defineProps<{ taskId: number; mentionables?: Member[] }>(), { mentionables: () => [] })

const tab = ref<'all' | 'comments' | 'history'>('all')
const updates = ref<ActivityItem[]>([])
const comments = ref<CommentItem[]>([])
const loading = ref(true)
/** Rows that just arrived live (subtle entrance animation). */
const fresh = ref(new Set<string>())

let loadSeq = 0
async function load(silent = false) {
  const seq = ++loadSeq
  // Only the first load of a task shows the placeholder; live reloads swap rows in place so the
  // panel keeps its scroll position.
  if (!silent) loading.value = true
  try {
    const result = await get<TaskActivity>(`/tasks/${props.taskId}/activity`)
    if (seq !== loadSeq) return
    updates.value = result.updates
    comments.value = result.comments
  } catch (e) { if (!silent) toast.error(e instanceof Error ? e.message : String(e)) }
  finally { if (seq === loadSeq) loading.value = false }
}

let reloadTimer: ReturnType<typeof setTimeout> | undefined
const reloadSoon = () => { clearTimeout(reloadTimer); reloadTimer = setTimeout(() => load(true), 150) }

function markFresh(key: string) {
  fresh.value = new Set(fresh.value).add(key)
  setTimeout(() => { const next = new Set(fresh.value); next.delete(key); fresh.value = next }, 1200)
}
/** Insert, or replace in place (edits, reactions). */
const upsert = <T extends { id: number }>(list: T[], item: T) => (list.some(r => r.id === item.id) ? list.map(r => (r.id === item.id ? item : r)) : [...list, item])

// Apply live events directly; only field-change events need a (silent) refetch of the history rows.
watch(lastActivityEvent, event => {
  if (!event || event.task_id !== props.taskId) return
  if (event.type === 'comment') {
    if (event.deleted) comments.value = comments.value.filter(c => c.id !== event.comment_id && c.parent_id !== event.comment_id)
    else if (event.comment) {
      if (!comments.value.some(c => c.id === event.comment!.id)) markFresh(`comment-${event.comment.id}`)
      comments.value = upsert(comments.value, event.comment)
    } else reloadSoon()
  } else if (event.type === 'task_update') {
    if (event.update) updates.value = upsert(updates.value, event.update)
    else reloadSoon()
  } else if (event.type === 'task_changed') reloadSoon()
})
// Reconnected after a drop: we may have missed events.
watch(connected, (now, before) => { if (now && !before && !loading.value) reloadSoon() })

const rows = computed(() => {
  // Replies render inside their thread (TaskComment); orphans (parent gone) stay top-level.
  const ids = new Set(comments.value.map(c => c.id))
  const top = comments.value.filter(c => c.parent_id == null || !ids.has(c.parent_id))
  const merged: ActivityItem[] = tab.value === 'comments' ? top : tab.value === 'history' ? updates.value : [...updates.value, ...top]
  return [...merged].sort((a, b) => a.created_at.localeCompare(b.created_at) || a.id - b.id)
})
// Long runs of history events collapse to first + "N more changes" + last two, so comments stay visible.
type FeedEntry = { key: string; row: ActivityItem } | { key: string; collapsed: number; run: string }
const expandedRuns = ref(new Set<string>())
const feed = computed<FeedEntry[]>(() => {
  const out: FeedEntry[] = []
  let run: ActivityItem[] = []
  const flush = () => {
    const key = run[0] ? `run-${run[0].id}` : ''
    if (run.length > 5 && !expandedRuns.value.has(key)) {
      out.push({ key: `event-${run[0].id}`, row: run[0] }, { key, collapsed: run.length - 3, run: key })
      for (const r of run.slice(-2)) out.push({ key: `event-${r.id}`, row: r })
    } else for (const r of run) out.push({ key: `event-${r.id}`, row: r })
    run = []
  }
  for (const row of rows.value) {
    if (row.kind === 'event') { run.push(row); continue }
    flush()
    out.push({ key: `${row.kind}-${row.id}`, row })
  }
  flush()
  return out
})
const expandRun = (key: string) => { expandedRuns.value = new Set(expandedRuns.value).add(key) }

// ---------- composer ----------
const draft = ref('')
const sending = ref(false)
const composer = ref<InstanceType<typeof RichEditor>>()
const upload = computed(() => taskUploader(props.taskId))
const isMac = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent)
const placeholder = `Leave a comment… (${isMac ? '⌘' : 'Ctrl'}+Enter to send)`

function onDraft(value: string) {
  draft.value = value
  if (value) notifyTyping(props.taskId)
  else stopTyping(props.taskId)
}
async function send() {
  const content = draft.value
  if (!content || sending.value) return
  sending.value = true
  try {
    const created = await post<CommentItem>(`/tasks/${props.taskId}/comments`, { content })
    comments.value = upsert(comments.value, created)
    draft.value = ''
    stopTyping(props.taskId)
    tab.value = tab.value === 'history' ? 'all' : tab.value
  } catch (e) { toast.error(e instanceof Error ? e.message : String(e)) }
  finally { sending.value = false }
}

async function removeComment(c: CommentItem) {
  const before = comments.value
  comments.value = comments.value.filter(x => x.id !== c.id && x.parent_id !== c.id)
  try { await del(`/comments/${c.id}`) } catch (e) { comments.value = before; toast.error(e instanceof Error ? e.message : String(e)) }
}
const changeComment = (c: CommentItem) => { comments.value = upsert(comments.value, c) }
const repliesOf = (id: number) => comments.value.filter(c => c.parent_id === id).sort((a, b) => a.id - b.id)
const projectId = computed(() => taskById.value.get(props.taskId)?.project_id)

// ---------- "X is typing…" ----------
const typers = computed(() => typingIn(props.taskId).map(id => member(id)).filter((m): m is Member => !!m))
const typingText = computed(() => {
  const names = typers.value.map(m => m.name.split(' ')[0])
  if (!names.length) return ''
  if (names.length === 1) return `${names[0]} is typing`
  if (names.length === 2) return `${names[0]} and ${names[1]} are typing`
  return `${names[0]}, ${names[1]} and ${names.length - 2} other${names.length > 3 ? 's' : ''} are typing`
})

watch(() => props.taskId, (id, old) => {
  if (old !== undefined) { stopTyping(old); draft.value = '' }
  load()
}, { immediate: true })
onUnmounted(() => { clearTimeout(reloadTimer); stopTyping(props.taskId) })
</script>

<template>
  <section class="flex flex-1 flex-col">
    <div class="mb-2 flex items-center gap-1">
      <button v-for="t in (['all', 'comments', 'history'] as const)" :key="t" type="button"
        class="rounded-md px-2 py-1 text-xs font-medium capitalize transition-colors" :class="tab === t ? 'bg-accent text-foreground' : 'text-faint hover:text-foreground'"
        @click="tab = t">{{ t === 'all' ? 'All' : t }}</button>
    </div>

    <div v-if="loading" class="py-6 text-center text-xs text-faint">Loading activity…</div>
    <div v-else-if="!rows.length" class="py-6 text-center text-xs text-faint">No activity yet</div>
    <div v-else class="space-y-3">
      <template v-for="entry in feed" :key="entry.key">
      <button v-if="'collapsed' in entry" type="button" class="flex items-center gap-2 py-0.5 pl-[1px] text-xs text-muted-foreground hover:text-foreground" @click="expandRun(entry.run)">
        <span class="grid size-3 place-items-center text-[10px] leading-none">⋮</span> Show {{ entry.collapsed }} more changes
      </button>
      <div v-else v-for="row in [entry.row]" :key="entry.key" :class="fresh.has(`${row.kind}-${row.id}`) && 'animate-in fade-in-0 slide-in-from-bottom-1 duration-300'">
        <div v-if="row.kind === 'event'" class="flex items-center gap-2 py-0.5 text-xs text-faint">
          <History class="size-3 shrink-0" />
          <span class="truncate">{{ member(row.member_id)?.name ?? 'Someone' }} {{ row.content }}</span>
          <span class="shrink-0">· {{ timeAgo(row.created_at) }}</span>
        </div>
        <TaskComment v-else :comment="row as CommentItem" :replies="repliesOf(row.id)" :project-id="projectId" :mentionables="mentionables" :fresh="fresh"
          @change="changeComment" @remove="removeComment" />
      </div>
      </template>
    </div>

    <!-- Composer pinned to the bottom of the panel (sticky while scrolling long threads). -->
    <div class="sticky -bottom-4 z-10 -mx-4 mt-auto border-t bg-background px-4 pt-1.5 pb-4">
      <div class="flex h-5 items-center gap-1.5 text-[11px] text-muted-foreground" aria-live="polite">
        <template v-if="typers.length">
          <span class="typing-dots" aria-hidden="true"><i /><i /><i /></span>
          <span class="truncate">{{ typingText }}…</span>
        </template>
      </div>
      <div class="flex items-end gap-2">
        <RichEditor ref="composer" class="min-w-0 flex-1" preset="simple" variant="compact" label="Comment" :placeholder="placeholder"
          :model-value="draft" :mentionables="mentionables" :upload="upload" ai @update:model-value="onDraft" @submit="send" @blur="stopTyping(taskId)" />
        <Button size="sm" class="h-9 gap-1.5 px-3" :disabled="!draft || sending" title="Send comment" @click="send"><SendHorizontal class="size-3.5" /></Button>
      </div>
    </div>
  </section>
</template>

<style scoped>
.typing-dots { display: inline-flex; gap: 2px; }
.typing-dots i { width: 4px; height: 4px; border-radius: 9999px; background: currentColor; opacity: .35; animation: typing-dot 1.2s infinite ease-in-out; }
.typing-dots i:nth-child(2) { animation-delay: .15s; }
.typing-dots i:nth-child(3) { animation-delay: .3s; }
@keyframes typing-dot { 0%, 60%, 100% { opacity: .35; transform: translateY(0); } 30% { opacity: 1; transform: translateY(-2px); } }
@media (prefers-reduced-motion: reduce) { .typing-dots i { animation: none; opacity: .7; } }
</style>
