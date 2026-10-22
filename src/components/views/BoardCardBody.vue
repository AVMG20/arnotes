<script setup lang="ts">
import { Paperclip } from '@lucide/vue'
import StatusIcon from '@/components/props/StatusIcon.vue'
import { isClosed, taskKey } from '@/lib/meta'
import type { Task } from '@/lib/types'
import { activeProject, hiddenPropertiesFor } from '@/stores/workspace'
import { subtaskLabel } from './taskHelpers'
import TaskRowProps from './TaskRowProps.vue'

/** A Board card's content: the card itself and the drop preview while one is dragged (BoardView.vue). */
defineProps<{ task: Task }>()
</script>

<template>
  <div class="mb-1.5 flex items-center justify-between gap-2">
    <span class="task-key">{{ taskKey(task, activeProject ?? undefined) }}</span>
    <StatusIcon v-if="!hiddenPropertiesFor(task.project_id).has('status')" :status="task.status" :state-id="task.state_id" :task-id="task.id" />
  </div>
  <p class="mb-2 line-clamp-2 font-medium" :class="isClosed(task.status) && 'text-muted-foreground line-through decoration-faint'">{{ task.title }}</p>
  <p v-if="subtaskLabel(task.id) || task.attachments" class="mb-1.5 flex items-center gap-2 text-[11px] tabular-nums text-faint">
    <span v-if="subtaskLabel(task.id)">{{ subtaskLabel(task.id) }}</span>
    <span v-if="task.attachments" class="inline-flex items-center gap-0.5"><Paperclip class="size-3" />{{ task.attachments }}</span>
  </p>
  <TaskRowProps :task="task" dense />
</template>
