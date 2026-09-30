<script setup lang="ts">
import { onMounted } from 'vue'
import { ArrowLeft, RotateCcw, Trash2 } from '@lucide/vue'
import { confirmDialog } from '@/lib/confirm'
import { timeAgo } from '@/lib/meta'
import { tagChipStyle } from '@/lib/tags'
import type { NoteSummary } from '@/lib/types'
import { isAdmin, me } from '@/stores/workspace'
import { loadTrash, purgeNote, restoreNote, trash, trashLoading } from '@/stores/notes'

/** Deleted notes: restore, or delete permanently (author, or workspace Admin for shared notes). */
const emit = defineEmits<{ back: []; restored: [id: number] }>()
onMounted(loadTrash)

const canPurge = (n: NoteSummary) => n.author_id === me.value?.id || (isAdmin.value && n.visibility !== 'private')
async function restore(n: NoteSummary) {
  if (await restoreNote(n.id)) emit('restored', n.id)
}
async function purge(n: NoteSummary) {
  const ok = await confirmDialog({
    title: 'Delete forever?',
    description: `"${n.title || 'Untitled'}" and its attachments will be deleted permanently. This can't be undone.`,
    confirmLabel: 'Delete forever',
  })
  if (ok) await purgeNote(n.id)
}
</script>

<template>
  <section class="flex h-full min-h-0 flex-col" aria-label="Deleted notes">
    <header class="flex h-11 shrink-0 items-center gap-2 border-b px-2 sm:px-3">
      <button class="grid size-7 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Back to notes" title="Back to notes" @click="emit('back')">
        <ArrowLeft class="size-4" />
      </button>
      <Trash2 class="size-4 text-muted-foreground" />
      <span class="text-[13px] font-semibold">Trash</span>
      <span class="text-[11px] text-faint">{{ trash.length || '' }}</span>
    </header>
    <div class="min-h-0 flex-1 overflow-y-auto">
      <div class="mx-auto max-w-[760px] p-3 sm:p-6">
        <div class="overflow-hidden rounded-lg border">
          <div v-if="trashLoading" class="py-6 text-center text-xs text-faint">Loading…</div>
          <div v-else-if="!trash.length" class="flex items-center justify-center gap-2 py-10 text-xs text-faint"><Trash2 class="size-3.5" /> Trash is empty</div>
          <div v-for="n in trash" v-else :key="n.id" class="group flex min-h-10 items-center gap-2.5 border-b px-3 py-1.5 text-[13px] last:border-b-0 hover:bg-hover">
            <div class="min-w-0 flex-1">
              <div class="truncate font-medium">{{ n.title || 'Untitled' }}</div>
              <div class="flex min-w-0 items-center gap-1 text-[11px] text-faint">
                <span class="shrink-0">Deleted {{ timeAgo(n.deleted_at ?? n.updated_at) }}</span>
                <span v-for="tag in n.tags.slice(0, 3)" :key="tag" class="truncate rounded px-1 font-medium" :style="tagChipStyle(tag)">#{{ tag }}</span>
              </div>
            </div>
            <button class="chip" title="Restore" @click="restore(n)"><RotateCcw class="size-3.5" /> <span class="max-sm:hidden">Restore</span></button>
            <button v-if="canPurge(n)" class="chip chip-ghost hover:!text-destructive" title="Delete forever" aria-label="Delete forever" @click="purge(n)"><Trash2 class="size-3.5" /></button>
          </div>
        </div>
      </div>
    </div>
  </section>
</template>
