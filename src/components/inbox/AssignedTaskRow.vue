<script setup lang="ts">
import ProjectIcon from '@/components/ProjectIcon.vue'
import StatusPicker from '@/components/props/StatusPicker.vue'
import PriorityPicker from '@/components/props/PriorityPicker.vue'
import DatePicker from '@/components/props/DatePicker.vue'
import AssigneePicker from '@/components/props/AssigneePicker.vue'
import type { Task } from '@/lib/types'
import { isClosed, isOverdue, taskKey } from '@/lib/meta'
import { cn } from '@/lib/utils'
import { canEditTask, openTaskInProject, project, updateTask } from '@/stores/workspace'

/** One cross-project task row (project key, state, title, priority, due, optional assignee) — Inbox task tabs and Home. */
defineProps<{ task: Task; selected?: boolean; showAssignee?: boolean }>()
defineEmits<{ open: [] }>()
</script>

<template>
  <div :class="cn('flex h-9 items-center gap-2 px-2 hover:bg-hover', selected && 'bg-selected hover:bg-selected')">
    <button v-if="project(task.project_id)" type="button" class="chip chip-ghost h-6 shrink-0 gap-1 px-1.5 hover:bg-accent" :title="`Open in ${project(task.project_id)!.name}`"
      @click.stop="openTaskInProject(task)">
      <ProjectIcon :project="project(task.project_id)!" :size="12" />{{ taskKey(task, project(task.project_id)) }}
    </button>
    <StatusPicker :model-value="task.state_id" :project-id="task.project_id" :status="task.status" compact :disabled="!canEditTask(task)" @update:model-value="updateTask(task.id, { state_id: $event })" />
    <button type="button" class="min-w-0 flex-1 truncate text-left text-[13px]" :class="isClosed(task.status) ? 'text-muted-foreground line-through' : ''" @click="$emit('open')">{{ task.title }}</button>
    <PriorityPicker :model-value="task.priority" compact :disabled="!canEditTask(task)" @update:model-value="updateTask(task.id, { priority: $event })" />
    <DatePicker :model-value="task.due_date" compact :overdue="isOverdue(task)" :disabled="!canEditTask(task)" @update:model-value="updateTask(task.id, { due_date: $event })" />
    <AssigneePicker v-if="showAssignee" :model-value="task.assignee_id" compact :project-id="task.project_id" :disabled="!canEditTask(task)" @update:model-value="updateTask(task.id, { assignee_id: $event })" />
  </div>
</template>
