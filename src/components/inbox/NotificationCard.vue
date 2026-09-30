<script setup lang="ts">
import { Archive, ArchiveRestore, ArrowUpRight, AtSign, Check, CircleDot, Clock, MailOpen, MessageSquare, UserPlus } from '@lucide/vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import StatusIcon from '@/components/props/StatusIcon.vue'
import type { InboxNotification, NotificationKind } from '@/lib/types'
import { timeAgo } from '@/lib/meta'
import { cn } from '@/lib/utils'
import { me, member, openTaskInProject, project } from '@/stores/workspace'
import { describe, liveTask } from '@/stores/inbox'

/** One notification card — shared by the Inbox activity tab and the Home page (`compact`). */
const props = defineProps<{ n: InboxNotification; selected?: boolean; peeking?: boolean; compact?: boolean }>()
defineEmits<{ open: []; toggleRead: []; toggleArchive: [] }>()

const KIND_ICON: Record<NotificationKind, typeof AtSign> = {
  mentioned: AtSign, assigned: UserPlus, commented: MessageSquare, status_changed: CircleDot, due_soon: Clock,
}
const task = () => liveTask(props.n)
const keyOf = () => `${project(task().project_id)?.identifier ?? props.n.task.identifier}-${task().seq}`

/** Snippet split so "@Me" can be highlighted. */
function quoteParts() {
  const n = props.n
  const handle = me.value ? `@${me.value.name}` : ''
  if (!handle || !n.snippet.includes(handle)) return [{ text: n.snippet, me: false }]
  return n.snippet.split(handle).flatMap((text, i) => (i ? [{ text: handle, me: true }, { text, me: false }] : [{ text, me: false }]))
}
const hasQuote = () => !!props.n.snippet && (props.n.kind === 'mentioned' || props.n.kind === 'commented')
</script>

<template>
  <div role="button" tabindex="-1"
    :class="cn('group relative flex cursor-pointer gap-3 overflow-hidden rounded-lg border bg-card pr-3 pl-3.5 transition-colors hover:bg-hover', compact ? 'py-2' : 'py-2.5',
      selected && 'border-ring/50 bg-selected hover:bg-selected',
      peeking && selected && 'ring-1 ring-ring/40')"
    @click="$emit('open')">
    <span v-if="!n.read_at" class="absolute inset-y-0 left-0 w-[3px] bg-primary" aria-label="Unread" />
    <!-- actor + kind badge -->
    <div class="relative mt-0.5 size-6 shrink-0 self-start">
      <span v-if="n.kind === 'due_soon' || !member(n.actor_id)" class="grid size-6 place-items-center rounded-full bg-muted text-muted-foreground"><Clock class="size-3.5" /></span>
      <MemberAvatar v-else :member="member(n.actor_id)" :size="24" show-status />
      <span v-if="n.kind !== 'due_soon'" class="absolute -right-1.5 -bottom-1 grid size-3.5 place-items-center rounded-full bg-card ring-1 ring-border">
        <component :is="KIND_ICON[n.kind]" class="size-2.5" :class="n.kind === 'mentioned' ? 'text-primary' : 'text-muted-foreground'" />
      </span>
    </div>
    <div class="min-w-0 flex-1">
      <div class="flex items-center gap-2 text-[13px] leading-5">
        <span :class="n.read_at ? 'text-muted-foreground' : 'font-semibold text-foreground'" class="truncate">{{ describe(n) }}</span>
        <span class="shrink-0 text-xs text-faint">{{ timeAgo(n.created_at) }}</span>
      </div>
      <div class="mt-0.5 flex min-w-0 items-center gap-1.5">
        <button type="button" class="-mx-1 flex shrink-0 items-center gap-1.5 rounded px-1 hover:bg-accent" :title="project(task().project_id) ? `Open in ${project(task().project_id)!.name}` : 'Open project'"
          @click.stop="openTaskInProject(task())">
          <ProjectIcon v-if="project(task().project_id)" :project="project(task().project_id)!" :size="12" />
          <span class="task-key">{{ keyOf() }}</span>
        </button>
        <StatusIcon :status="task().status" :state-id="task().state_id" :size="12" />
        <span class="truncate text-[13px]" :class="n.read_at ? 'text-muted-foreground' : ''">{{ task().title }}</span>
      </div>
      <p v-if="hasQuote()" :class="cn('border-l-2 pl-2 text-xs leading-[1.45] text-muted-foreground', compact ? 'mt-1 line-clamp-1' : 'mt-1.5 line-clamp-2')">
        <template v-for="(part, i) in quoteParts()" :key="i"><span v-if="part.me" class="rounded-sm bg-primary/15 px-0.5 font-medium text-primary">{{ part.text }}</span><template v-else>{{ part.text }}</template></template>
      </p>
      <p v-else-if="n.kind === 'status_changed' && n.snippet" class="mt-1 text-xs text-muted-foreground">{{ n.snippet }}</p>
    </div>
    <!-- hover actions -->
    <div class="absolute top-1.5 right-1.5 hidden items-center gap-0.5 rounded-md border bg-popover p-0.5 shadow-sm group-hover:flex" @click.stop>
      <button type="button" class="grid size-6 place-items-center rounded text-muted-foreground hover:bg-accent hover:text-foreground" :title="n.read_at ? 'Mark unread (r)' : 'Mark read (r)'" @click="$emit('toggleRead')">
        <MailOpen v-if="n.read_at" class="size-3.5" /><Check v-else class="size-3.5" />
      </button>
      <button type="button" class="grid size-6 place-items-center rounded text-muted-foreground hover:bg-accent hover:text-foreground" :title="n.archived_at ? 'Unarchive (e)' : 'Archive (e)'" @click="$emit('toggleArchive')">
        <ArchiveRestore v-if="n.archived_at" class="size-3.5" /><Archive v-else class="size-3.5" />
      </button>
      <button type="button" class="grid size-6 place-items-center rounded text-muted-foreground hover:bg-accent hover:text-foreground" title="Open (Enter)" @click="$emit('open')">
        <ArrowUpRight class="size-3.5" />
      </button>
    </div>
  </div>
</template>
