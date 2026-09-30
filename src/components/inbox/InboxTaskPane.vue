<script setup lang="ts">
import { computed } from 'vue'
import { Archive, ArchiveRestore, ArrowUpRight, Check, ChevronRight, Clock, MailOpen } from '@lucide/vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import TaskDetail from '@/components/task/TaskDetail.vue'
import TaskWatchers from '@/components/task/TaskWatchers.vue'
import type { InboxNotification } from '@/lib/types'
import { eventQuote, eventVerb } from '@/lib/inboxGroups'
import { taskKey, timeAgo, todayISO } from '@/lib/meta'
import { me, member, openTaskInProject, project, taskById } from '@/stores/workspace'

/**
 * Inbox right pane: the selected task inline — breadcrumb + actions, a "New since you last looked"
 * box with the task's notifications, then the task itself (TaskDetail, the same body as the task panel).
 */
const props = defineProps<{
  taskId: number
  /** The task's notifications in the current list, newest first. */
  items: InboxNotification[]
  /** Which of them were unread when the task was opened. */
  newIds: number[]
  unread: boolean
  archived: boolean
}>()
defineEmits<{ toggleRead: []; toggleArchive: [] }>()

const task = computed(() => taskById.value.get(props.taskId))
const taskProject = computed(() => project(task.value?.project_id ?? props.items[0]?.project_id))
const fresh = computed(() => props.items.filter(n => props.newIds.includes(n.id)))
const shown = computed(() => (fresh.value.length ? fresh.value : props.items))
const today = todayISO()

/** Snippet split so "@Me" can be highlighted. */
function quoteParts(text: string) {
  const handle = me.value ? `@${me.value.name}` : ''
  if (!handle || !text.includes(handle)) return [{ text, me: false }]
  return text.split(handle).flatMap((part, i) => (i ? [{ text: handle, me: true }, { text: part, me: false }] : [{ text: part, me: false }]))
}
</script>

<template>
  <div class="flex min-h-0 min-w-0 flex-1 flex-col">
    <!-- Breadcrumb + actions -->
    <div class="flex h-11 shrink-0 items-center gap-1 border-b px-3">
      <template v-if="taskProject">
        <ProjectIcon :project="taskProject" :size="14" />
        <span class="truncate text-xs text-muted-foreground">{{ taskProject.name }}</span>
        <ChevronRight class="size-3 shrink-0 text-faint" />
      </template>
      <span v-if="task" class="task-key text-foreground">{{ taskKey(task, taskProject) }}</span>
      <div class="ml-auto flex shrink-0 items-center gap-1">
        <TaskWatchers v-if="task" :task="task" class="mr-0.5" />
        <button type="button" class="chip" :title="unread ? 'Mark read (r)' : 'Mark unread (r)'" @click="$emit('toggleRead')">
          <Check v-if="unread" class="size-3.5" /><MailOpen v-else class="size-3.5" />{{ unread ? 'Mark read' : 'Mark unread' }}
        </button>
        <button type="button" class="chip" :title="archived ? 'Unarchive (e)' : 'Archive (e)'" @click="$emit('toggleArchive')">
          <ArchiveRestore v-if="archived" class="size-3.5" /><Archive v-else class="size-3.5" />{{ archived ? 'Unarchive' : 'Archive' }}
        </button>
        <button v-if="task" type="button" class="chip" :title="`Open in ${taskProject?.name ?? 'its project'}`" @click="openTaskInProject(task)">
          Open task <ArrowUpRight class="size-3.5" />
        </button>
      </div>
    </div>

    <TaskDetail v-if="task" :task-id="taskId">
      <template #top>
        <section v-if="shown.length" class="mb-4 rounded-lg border bg-card">
          <p class="section-label px-3 pt-2.5 pb-1">{{ fresh.length ? 'New since you last looked' : 'Notifications' }}</p>
          <ul class="max-h-64 overflow-y-auto px-3 pb-2">
            <li v-for="n in shown" :key="n.id" class="flex gap-2 py-1.5">
              <span v-if="n.kind === 'due_soon' || !member(n.actor_id)" class="grid size-5 shrink-0 place-items-center rounded-full bg-muted text-muted-foreground"><Clock class="size-3" /></span>
              <MemberAvatar v-else :member="member(n.actor_id)" :size="20" class="shrink-0" />
              <div class="min-w-0 flex-1">
                <p class="flex items-baseline gap-1.5 text-[13px] leading-5">
                  <span class="min-w-0 truncate">
                    <span v-if="n.kind !== 'due_soon'" class="font-medium">{{ member(n.actor_id)?.name ?? 'Someone' }} </span>
                    <span class="text-muted-foreground">{{ eventVerb(n, today) }}</span>
                  </span>
                  <span class="ml-auto shrink-0 text-[11px] tabular-nums text-faint">{{ timeAgo(n.created_at) }}</span>
                </p>
                <p v-if="eventQuote(n)" class="mt-0.5 line-clamp-3 border-l-2 pl-2 text-xs leading-[1.45] text-muted-foreground">
                  <template v-for="(part, i) in quoteParts(eventQuote(n))" :key="i"><span v-if="part.me" class="rounded-sm bg-primary/15 px-0.5 font-medium text-primary">{{ part.text }}</span><template v-else>{{ part.text }}</template></template>
                </p>
                <p v-else-if="n.kind === 'status_changed' && n.snippet" class="mt-0.5 text-xs text-faint">{{ n.snippet }}</p>
              </div>
            </li>
          </ul>
        </section>
      </template>
    </TaskDetail>
    <div v-else class="grid flex-1 place-items-center text-xs text-muted-foreground">This task is no longer available</div>
  </div>
</template>
