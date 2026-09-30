<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { Check, ChevronRight, MessageSquarePlus, Pencil, RotateCcw, Trash2, X } from '@lucide/vue'
import CommentForm from '@/components/editor/CommentForm.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import { isAnchored } from '@/lib/editor/comments'
import { timeAgo } from '@/lib/meta'
import type { NoteComment } from '@/lib/types'
import { cn } from '@/lib/utils'
import { isAdmin, me, member } from '@/stores/workspace'
import { editComment, setResolved } from '@/stores/noteComments'

/*
 * Comments of the open note (right rail on xl, a sheet below). Cards come in reading order (see
 * `orderComments`); open ones first, resolved ones grayed out under a collapsible "Resolved (n)".
 * Resolve / edit go straight to the store; selecting and deleting are the editor's business
 * (scroll to the anchor, remove the mark), so they are emitted.
 */
const props = defineProps<{
  comments: NoteComment[]
  /** Anchor ids present in the document, in order. */
  anchors: string[]
  activeId: number | null
  canEditNote: boolean
  noteAuthorId: number | null
  privateNote: boolean
  closable?: boolean
}>()
const emit = defineEmits<{ select: [comment: NoteComment]; remove: [comment: NoteComment]; close: [] }>()

const open = computed(() => props.comments.filter(c => !c.resolved_at))
const resolved = computed(() => props.comments.filter(c => c.resolved_at))
const showResolved = ref(false)
const editingId = ref<number | null>(null)
const list = ref<HTMLElement>()

const own = (c: NoteComment) => c.author_id != null && c.author_id === me.value?.id
const canResolve = (c: NoteComment) => props.canEditNote || own(c)
const canDelete = (c: NoteComment) => own(c) || (props.noteAuthorId != null && props.noteAuthorId === me.value?.id) || (isAdmin.value && !props.privateNote)
const anchored = (c: NoteComment) => isAnchored(c, props.anchors)
const quoteTitle = (c: NoteComment) => (anchored(c) ? c.quote : c.anchor ? 'The commented text was removed from the note' : 'Comment on this text (not highlighted in the note)')

// The active card (e.g. clicked in the note) is revealed: expand "Resolved" when needed, scroll to it.
watch(() => props.activeId, id => {
  if (id == null) return
  if (resolved.value.some(c => c.id === id)) showResolved.value = true
  nextTick(() => list.value?.querySelector<HTMLElement>(`[data-comment="${id}"]`)?.scrollIntoView({ block: 'nearest', behavior: 'smooth' }))
}, { immediate: true })

async function saveEdit(c: NoteComment, body: string) {
  editingId.value = null
  if (body !== c.body) await editComment(c, body)
}
function onCardKey(e: KeyboardEvent, c: NoteComment) {
  if (e.target !== e.currentTarget) return
  if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); emit('select', c) }
}
</script>

<template>
  <section class="flex h-full min-h-0 flex-col" aria-label="Comments">
    <header class="flex h-11 shrink-0 items-center gap-2 border-b px-3">
      <h2 class="text-[13px] font-medium">Comments</h2>
      <span v-if="open.length" class="rounded bg-accent px-1.5 text-[11px] font-medium text-muted-foreground tabular-nums" :aria-label="`${open.length} open`">{{ open.length }}</span>
      <button v-if="closable" class="ml-auto grid size-7 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Close comments" @click="emit('close')">
        <X class="size-4" />
      </button>
    </header>

    <div ref="list" class="min-h-0 flex-1 space-y-2 overflow-y-auto p-2.5">
      <div v-if="!comments.length" class="flex flex-col items-center gap-2 px-4 py-10 text-center text-xs text-faint">
        <MessageSquarePlus class="size-5" />
        Select text in the note and choose Comment to start a discussion.
      </div>

      <template v-for="group in [{ key: 'open', items: open }, { key: 'resolved', items: showResolved ? resolved : [] }]" :key="group.key">
        <button v-if="group.key === 'resolved' && resolved.length" type="button"
          class="flex h-7 w-full items-center gap-1 rounded-md px-1.5 text-xs font-medium text-muted-foreground hover:bg-accent hover:text-foreground"
          :aria-expanded="showResolved" @click="showResolved = !showResolved">
          <ChevronRight class="size-3.5 transition-transform" :class="showResolved && 'rotate-90'" /> Resolved ({{ resolved.length }})
        </button>
        <article v-for="c in group.items" :key="c.id" :data-comment="c.id" tabindex="0"
          :aria-label="`Comment by ${member(c.author_id)?.name ?? 'someone'}${c.resolved_at ? ', resolved' : ''}`" :aria-current="c.id === activeId ? 'true' : undefined"
          :class="cn('group relative cursor-pointer rounded-lg border bg-card px-2.5 py-2 outline-none transition-[opacity,box-shadow,border-color] focus-visible:ring-2 focus-visible:ring-ring',
                     c.id === activeId ? 'border-[var(--comment-line)] shadow-pop' : 'hover:border-input',
                     c.resolved_at && 'opacity-60 hover:opacity-90 focus-within:opacity-90')"
          @click="emit('select', c)" @keydown="onCardKey($event, c)">
          <div class="flex items-center gap-1.5">
            <MemberAvatar :member="member(c.author_id)" :size="18" />
            <span class="min-w-0 truncate text-xs font-medium">{{ member(c.author_id)?.name ?? 'Former member' }}</span>
            <span class="shrink-0 text-[11px] text-faint" :title="c.created_at">{{ timeAgo(c.created_at) }}</span>
            <div class="ml-auto flex shrink-0 items-center opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100"
              :class="c.id === activeId && 'opacity-100'" @click.stop>
              <button v-if="canResolve(c) && !c.resolved_at" type="button" class="grid size-6 place-items-center rounded text-muted-foreground hover:bg-accent hover:text-foreground" title="Resolve" aria-label="Resolve comment" @click="setResolved(c, true)"><Check class="size-3.5" /></button>
              <button v-if="canResolve(c) && c.resolved_at" type="button" class="grid size-6 place-items-center rounded text-muted-foreground hover:bg-accent hover:text-foreground" title="Reopen" aria-label="Reopen comment" @click="setResolved(c, false)"><RotateCcw class="size-3.5" /></button>
              <button v-if="own(c)" type="button" class="grid size-6 place-items-center rounded text-muted-foreground hover:bg-accent hover:text-foreground" title="Edit" aria-label="Edit comment" @click="editingId = c.id"><Pencil class="size-3.5" /></button>
              <button v-if="canDelete(c)" type="button" class="grid size-6 place-items-center rounded text-muted-foreground hover:bg-accent hover:text-destructive" title="Delete" aria-label="Delete comment" @click="emit('remove', c)"><Trash2 class="size-3.5" /></button>
            </div>
          </div>
          <p v-if="c.quote" :class="cn('mt-1.5 line-clamp-2 border-l-2 pl-2 text-xs text-muted-foreground', anchored(c) ? 'border-[var(--comment-line)]' : 'border-dashed border-border italic')" :title="quoteTitle(c)">{{ c.quote }}</p>
          <div v-if="editingId === c.id" class="mt-1.5" @click.stop>
            <CommentForm :initial="c.body" submit-label="Save" @submit="saveEdit(c, $event)" @cancel="editingId = null" />
          </div>
          <p v-else class="mt-1.5 text-[13px] leading-snug break-words whitespace-pre-wrap">{{ c.body }}</p>
          <p v-if="c.resolved_at" class="mt-1 flex items-center gap-1 text-[11px] text-faint">
            <Check class="size-3" /> Resolved<template v-if="member(c.resolved_by)"> by {{ member(c.resolved_by)?.name.split(' ')[0] }}</template> · {{ timeAgo(c.resolved_at) }}
          </p>
        </article>
      </template>
    </div>
  </section>
</template>
