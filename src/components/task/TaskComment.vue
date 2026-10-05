<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import { Lock, MessageSquareReply, Pencil, SmilePlus, Trash2 } from '@lucide/vue'
import { toast } from 'vue-sonner'
import { Button } from '@/components/ui/button'
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import RichEditor from '@/components/editor/RichEditor.vue'
import RichView from '@/components/editor/RichView.vue'
import EmojiPicker from '@/components/task/EmojiPicker.vue'
import { patch, post } from '@/lib/api'
import { taskUploader } from '@/lib/attachments'
import { confirmDialog } from '@/lib/confirm'
import { timeAgo } from '@/lib/meta'
import type { CommentItem, Member, Reaction } from '@/lib/types'
import { canAdminProject, me, member } from '@/stores/workspace'
import { notifyTyping, stopTyping } from '@/stores/realtime'

/**
 * One comment (top-level or reply): header, inline edit (author only), emoji reactions, reply
 * thread (one level) with its own composer. State lives in TaskActivity: changes are emitted as
 * `change` (upsert a server/optimistic comment) and `remove` (delete by id).
 */
const props = withDefaults(defineProps<{
  comment: CommentItem; replies?: CommentItem[]; projectId?: number; mentionables?: Member[]; fresh?: Set<string>
}>(), { replies: () => [], mentionables: () => [], fresh: () => new Set() })
const emit = defineEmits<{ change: [comment: CommentItem]; remove: [comment: CommentItem] }>()

const isReply = computed(() => props.comment.parent_id != null)
const mine = computed(() => props.comment.member_id != null && props.comment.member_id === me.value?.id)
const canDelete = computed(() => mine.value || canAdminProject(props.projectId))
/** Clients never see private threads, so they aren't offered as @mentions there. */
const editorMentionables = computed(() => (props.comment.private ? props.mentionables.filter(m => m.role !== 'Client') : props.mentionables))
const fail = (e: unknown) => toast.error(e instanceof Error ? e.message : String(e))

// ---------- edit ----------
const editing = ref(false)
const editDraft = ref('')
const saving = ref(false)
const editor = ref<InstanceType<typeof RichEditor>>()
const upload = computed(() => taskUploader(props.comment.task_id))
function startEdit() {
  editDraft.value = props.comment.content
  editing.value = true
  nextTick(() => editor.value?.focus())
}
async function saveEdit() {
  const content = editDraft.value
  if (!content || saving.value) return
  if (content === props.comment.content) { editing.value = false; return }
  saving.value = true
  try {
    emit('change', await patch<CommentItem>(`/comments/${props.comment.id}`, { content }))
    editing.value = false
  } catch (e) { fail(e) } finally { saving.value = false }
}

// ---------- reactions (optimistic toggle) ----------
function toggled(reactions: Reaction[], emoji: string, memberId: number): Reaction[] {
  const existing = reactions.find(r => r.emoji === emoji)
  if (!existing) return [...reactions, { emoji, member_ids: [memberId] }]
  const has = existing.member_ids.includes(memberId)
  const ids = has ? existing.member_ids.filter(id => id !== memberId) : [...existing.member_ids, memberId]
  return ids.length ? reactions.map(r => (r.emoji === emoji ? { ...r, member_ids: ids } : r)) : reactions.filter(r => r.emoji !== emoji)
}
async function react(emoji: string) {
  const myId = me.value?.id
  if (myId == null) return
  const before = props.comment
  emit('change', { ...before, reactions: toggled(before.reactions ?? [], emoji, myId) })
  try { emit('change', await post<CommentItem>(`/comments/${before.id}/reactions`, { emoji })) }
  catch (e) { emit('change', before); fail(e) }
}
const reactedByMe = (r: Reaction) => me.value != null && r.member_ids.includes(me.value.id)
function reactors(r: Reaction) {
  const names = r.member_ids.map(id => (id === me.value?.id ? 'You' : member(id)?.name.split(' ')[0] ?? 'Someone'))
  return names.length > 6 ? `${names.slice(0, 6).join(', ')} and ${names.length - 6} more` : names.join(', ')
}

// ---------- delete ----------
async function remove() {
  if (props.replies.length) {
    const n = props.replies.length
    const ok = await confirmDialog({ title: 'Delete comment?', description: `Its ${n} ${n === 1 ? 'reply' : 'replies'} will be deleted too.`, confirmLabel: 'Delete' })
    if (!ok) return
  }
  emit('remove', props.comment)
}

// ---------- thread ----------
const collapsed = ref(props.replies.length > 3)
const repliers = computed(() => [...new Set(props.replies.map(r => r.member_id))].map(id => member(id)).filter((m): m is Member => !!m).slice(0, 3))
const replying = ref(false)
const replyDraft = ref('')
const sendingReply = ref(false)
const replyEditor = ref<InstanceType<typeof RichEditor>>()
function startReply() {
  replying.value = true
  collapsed.value = false
  nextTick(() => replyEditor.value?.focus())
}
function onReplyDraft(value: string) {
  replyDraft.value = value
  if (value && !props.comment.private) notifyTyping(props.comment.task_id) // Clients never see private threads
  else stopTyping(props.comment.task_id)
}
async function sendReply() {
  const content = replyDraft.value
  if (!content || sendingReply.value) return
  sendingReply.value = true
  try {
    const created = await post<CommentItem>(`/tasks/${props.comment.task_id}/comments`, { content, parent_id: props.comment.id })
    emit('change', created)
    replyDraft.value = ''
    replying.value = false
    stopTyping(props.comment.task_id)
  } catch (e) { fail(e) } finally { sendingReply.value = false }
}
function cancelReply() { replying.value = false; replyDraft.value = ''; stopTyping(props.comment.task_id) }
defineExpose({ startReply })
</script>

<template>
  <div :data-comment-id="comment.id">
    <div class="group/comment flex gap-2">
      <MemberAvatar :member="member(comment.member_id)" :size="isReply ? 18 : 22" class="mt-0.5" />
      <div class="min-w-0 flex-1">
        <div class="rounded-lg px-2.5 py-1.5"
          :class="editing ? 'bg-transparent px-0 py-0' : comment.private ? 'bg-amber-500/10 ring-1 ring-inset ring-amber-500/25' : 'bg-accent/60'">
          <div v-if="!editing" class="flex items-center gap-1.5">
            <span class="text-xs font-medium">{{ member(comment.member_id)?.name ?? 'Unknown' }}</span>
            <span v-if="comment.private && !isReply" class="flex items-center gap-0.5 text-[11px] font-medium text-amber-600 dark:text-amber-400" title="Only Admins and Members can see this">
              <Lock class="size-2.5" /> Private
            </span>
            <span class="text-[11px] text-faint" :title="comment.created_at">{{ timeAgo(comment.created_at) }}</span>
            <span v-if="comment.edited_at" class="text-[11px] text-faint" :title="`Edited ${timeAgo(comment.edited_at)}`">· edited</span>
            <div class="ml-auto flex shrink-0 items-center gap-0.5 opacity-0 transition-opacity group-hover/comment:opacity-100 focus-within:opacity-100">
              <EmojiPicker align="end" @pick="react">
                <button type="button" class="grid size-5 place-items-center rounded text-faint hover:bg-background hover:text-foreground" title="Add reaction"><SmilePlus class="size-3.5" /></button>
              </EmojiPicker>
              <button v-if="!isReply" type="button" class="grid size-5 place-items-center rounded text-faint hover:bg-background hover:text-foreground" title="Reply" @click="startReply"><MessageSquareReply class="size-3.5" /></button>
              <button v-if="mine" type="button" class="grid size-5 place-items-center rounded text-faint hover:bg-background hover:text-foreground" title="Edit comment" @click="startEdit"><Pencil class="size-3" /></button>
              <button v-if="canDelete" type="button" class="grid size-5 place-items-center rounded text-faint hover:bg-background hover:text-destructive" title="Delete comment" @click="remove"><Trash2 class="size-3" /></button>
            </div>
          </div>
          <RichView v-if="!editing" :content="comment.content" small empty="" />
          <div v-else @keydown.esc.stop.prevent="editing = false">
            <RichEditor ref="editor" preset="simple" variant="compact" label="Edit comment" placeholder="Edit comment…" :model-value="editDraft" :mentionables="editorMentionables" :upload="upload" ai
              @update:model-value="v => (editDraft = v)" @submit="saveEdit" />
            <div class="mt-1 flex items-center justify-end gap-1">
              <span class="mr-auto text-[11px] text-faint">Esc to cancel</span>
              <Button variant="ghost" size="sm" class="h-6 px-2 text-xs" @click="editing = false">Cancel</Button>
              <Button size="sm" class="h-6 px-2 text-xs" :disabled="!editDraft || saving" @click="saveEdit">Save</Button>
            </div>
          </div>
        </div>

        <!-- Reactions -->
        <div v-if="comment.reactions?.length && !editing" class="mt-1 flex flex-wrap items-center gap-1">
          <Tooltip v-for="r in comment.reactions" :key="r.emoji">
            <TooltipTrigger as-child>
              <button type="button" class="flex h-6 items-center gap-1 rounded-full border px-1.5 text-xs tabular-nums transition-colors"
                :class="reactedByMe(r) ? 'border-primary/50 bg-primary/10 text-foreground' : 'text-muted-foreground hover:bg-accent'"
                :aria-pressed="reactedByMe(r)" @click="react(r.emoji)">
                <span class="text-[13px] leading-none">{{ r.emoji }}</span>{{ r.member_ids.length }}
              </button>
            </TooltipTrigger>
            <TooltipContent side="bottom">{{ reactors(r) }} reacted with {{ r.emoji }}</TooltipContent>
          </Tooltip>
          <EmojiPicker @pick="react">
            <button type="button" class="grid size-6 place-items-center rounded-full border text-faint hover:bg-accent hover:text-foreground" title="Add reaction"><SmilePlus class="size-3" /></button>
          </EmojiPicker>
        </div>

        <!-- Thread -->
        <template v-if="!isReply && (replies.length || replying)">
          <button v-if="collapsed && replies.length" type="button" class="mt-1 flex h-6 items-center gap-1.5 rounded-md px-1 text-xs font-medium text-muted-foreground hover:bg-accent hover:text-foreground" @click="collapsed = false">
            <span class="flex -space-x-1"><MemberAvatar v-for="m in repliers" :key="m.id" :member="m" :size="14" class="ring-1 ring-background" /></span>
            {{ replies.length }} {{ replies.length === 1 ? 'reply' : 'replies' }}
            <span class="font-normal text-faint">· last {{ timeAgo(replies[replies.length - 1].created_at) }}</span>
          </button>
          <div v-else class="mt-2 space-y-2 border-l pl-2.5">
            <TaskComment v-for="r in replies" :key="r.id" :comment="r" :project-id="projectId" :mentionables="mentionables" :fresh="fresh"
              :class="fresh.has(`comment-${r.id}`) && 'animate-in fade-in-0 slide-in-from-bottom-1 duration-300'"
              @change="c => emit('change', c)" @remove="c => emit('remove', c)" />
            <button v-if="replies.length > 3" type="button" class="text-[11px] text-faint hover:text-foreground" @click="collapsed = true">Hide replies</button>
            <div v-if="replying" class="flex items-end gap-1.5" @keydown.esc.stop.prevent="cancelReply">
              <RichEditor ref="replyEditor" class="min-w-0 flex-1" preset="simple" variant="compact" label="Reply" :placeholder="comment.private ? 'Private reply…' : 'Reply…'"
                :model-value="replyDraft" :mentionables="editorMentionables" :upload="upload" ai @update:model-value="onReplyDraft" @submit="sendReply" @blur="stopTyping(comment.task_id)" />
              <Button size="sm" class="h-8 px-2.5 text-xs" :disabled="!replyDraft || sendingReply" @click="sendReply">Reply</Button>
            </div>
            <button v-else-if="replies.length" type="button" class="flex items-center gap-1 text-[11px] text-faint hover:text-foreground" @click="startReply">
              <MessageSquareReply class="size-3" /> Reply
            </button>
          </div>
        </template>
      </div>
    </div>
  </div>
</template>
