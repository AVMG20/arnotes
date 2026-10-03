<script setup lang="ts">
import { computed } from 'vue'
import { AlarmClock, AlarmClockOff, Archive, ArchiveRestore, Check, Clock, MailOpen, NotebookPen } from '@lucide/vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import type { InboxNotification } from '@/lib/types'
import type { TaskGroup } from '@/lib/inboxGroups'
import { eventLine, sortTime } from '@/lib/inboxGroups'
import { fromServer, snoozeLabel } from '@/lib/snooze'
import { timeAgo, todayISO } from '@/lib/meta'
import { cn } from '@/lib/utils'
import { member, project } from '@/stores/workspace'
import { liveTask } from '@/stores/inbox'
import { noteById } from '@/stores/notes'

/**
 * One Inbox row = one task: unread dot, actor avatar, key + title + time, and the latest event on a
 * second muted line ("+N" when the task has more notifications; in the Inbox it toggles the event list
 * under the row). `compact` = Home "Needs you" (no hover actions, static pill).
 * In the Inbox (not compact) a small line above the title names where it lives: coloured project icon + project name (or Notes).
 * A note row (note comment mentions / replies, grouped by note) shows a note icon + the note's title instead.
 * Snoozed view: the time column says when it comes back; hover adds Snooze (tomorrow) / Unsnooze.
 */
const props = defineProps<{ group: TaskGroup<InboxNotification>; selected?: boolean; compact?: boolean; expanded?: boolean }>()
defineEmits<{ open: []; toggleRead: []; toggleArchive: []; toggleEvents: []; snooze: [] }>()

const n = computed(() => props.group.latest)
const task = computed(() => liveTask(n.value))
const noteTitle = computed(() => (props.group.noteId == null ? null : (noteById.value.get(props.group.noteId)?.title ?? n.value.note?.title) || 'Untitled'))
const title = computed(() => noteTitle.value ?? task.value?.title ?? '')
const noun = computed(() => (noteTitle.value != null ? 'note' : 'task'))
const taskProject = computed(() => (task.value ? project(task.value.project_id) : undefined))
const key = computed(() => (task.value ? `${project(task.value.project_id)?.identifier ?? n.value.task?.identifier}-${task.value.seq}` : ''))
const actor = computed(() => (n.value.kind === 'due_soon' ? null : member(n.value.actor_id)))
const line = computed(() => eventLine(n.value, actor.value?.name.split(' ')[0] ?? 'Someone', todayISO()))
const archived = computed(() => !!n.value.archived_at)
/** Snoozed view: when it comes back, instead of when it happened (an ended snooze counts from its end). */
const snoozedUntil = computed(() => n.value.snoozed_until ?? null)
const when = computed(() => (snoozedUntil.value ? snoozeLabel(fromServer(snoozedUntil.value)) : timeAgo(sortTime(n.value))))
</script>

<template>
  <div role="button" tabindex="-1"
    :class="cn('group relative flex cursor-pointer items-start gap-2.5 rounded-md px-2 py-2 hover:bg-hover',
      selected && 'bg-selected ring-1 ring-inset ring-primary/25 hover:bg-selected')"
    @click="$emit('open')">
    <span :class="cn('size-1.5 shrink-0 rounded-full', compact ? 'mt-[7px]' : 'mt-[23px]', group.unread ? 'bg-primary' : 'bg-transparent')" :aria-label="group.unread ? 'Unread' : undefined" />
    <span v-if="!actor" :class="compact ? 'mt-px' : 'mt-[17px]'" class="grid size-5 shrink-0 place-items-center rounded-full bg-muted text-muted-foreground"><Clock class="size-3" /></span>
    <MemberAvatar v-else :member="actor" :size="20" :class="compact ? 'mt-px' : 'mt-[17px]'" class="shrink-0" />
    <div class="min-w-0 flex-1">
      <!-- Inbox: where it lives (coloured project icon + name, or Notes) above the title -->
      <div v-if="!compact" class="flex h-4 items-center gap-1.5 text-[11px] text-muted-foreground">
        <template v-if="taskProject"><ProjectIcon :project="taskProject" :size="12" class="shrink-0" /><span class="truncate">{{ taskProject.name }}</span></template>
        <template v-else-if="noteTitle != null"><NotebookPen class="size-3 shrink-0" /><span>Notes</span></template>
      </div>
      <div class="flex h-5 items-center gap-1.5 text-[13px]">
        <span v-if="task" class="task-key shrink-0">{{ key }}</span>
        <NotebookPen v-else-if="compact" class="size-3.5 shrink-0 text-muted-foreground" aria-label="Note" />
        <span :class="cn('min-w-0 flex-1 truncate', group.unread ? 'font-semibold text-foreground' : 'text-muted-foreground')">{{ title }}</span>
        <span class="shrink-0 text-[11px] tabular-nums text-faint" :class="!compact && 'group-hover:invisible'">{{ when }}</span>
      </div>
      <div class="flex h-[18px] items-center gap-1.5 text-xs text-muted-foreground">
        <span class="min-w-0 truncate">{{ line }}</span>
        <span v-if="group.items.length > 1 && compact" class="shrink-0 rounded bg-muted px-1 text-[10px] font-medium tabular-nums leading-4 text-muted-foreground"
          :title="`${group.items.length - 1} more notification${group.items.length > 2 ? 's' : ''} on this ${noun}`">+{{ group.items.length - 1 }}</span>
        <button v-else-if="group.items.length > 1" type="button" :aria-expanded="!!expanded"
          :class="cn('shrink-0 rounded px-1 text-[10px] font-medium tabular-nums leading-4 hover:bg-accent hover:text-foreground', expanded ? 'bg-accent text-foreground' : 'bg-muted text-muted-foreground')"
          :title="expanded ? 'Hide the events' : `Show all ${group.items.length} events on this ${noun}`" @click.stop="$emit('toggleEvents')">+{{ group.items.length - 1 }}</button>
      </div>
    </div>
    <!-- hover actions -->
    <div v-if="!compact" class="absolute top-1 right-1 hidden items-center gap-0.5 rounded-md border bg-popover p-0.5 shadow-sm group-hover:flex" @click.stop>
      <button type="button" class="grid size-6 place-items-center rounded text-muted-foreground hover:bg-accent hover:text-foreground" :title="group.unread ? 'Mark read (r)' : 'Mark unread (r)'" @click="$emit('toggleRead')">
        <Check v-if="group.unread" class="size-3.5" /><MailOpen v-else class="size-3.5" />
      </button>
      <button type="button" class="grid size-6 place-items-center rounded text-muted-foreground hover:bg-accent hover:text-foreground" :title="snoozedUntil ? 'Unsnooze' : 'Snooze until tomorrow (h)'" @click="$emit('snooze')">
        <AlarmClockOff v-if="snoozedUntil" class="size-3.5" /><AlarmClock v-else class="size-3.5" />
      </button>
      <button type="button" class="grid size-6 place-items-center rounded text-muted-foreground hover:bg-accent hover:text-foreground" :title="archived ? 'Unarchive (e)' : 'Archive (e)'" @click="$emit('toggleArchive')">
        <ArchiveRestore v-if="archived" class="size-3.5" /><Archive v-else class="size-3.5" />
      </button>
    </div>
  </div>
</template>
