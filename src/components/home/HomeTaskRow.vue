<script setup lang="ts">
import { computed } from 'vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import StatusIcon from '@/components/props/StatusIcon.vue'
import TaskContextMenu from '@/components/views/TaskContextMenu.vue'
import type { Task } from '@/lib/types'
import { dateLabel, isOverdue, taskKey } from '@/lib/meta'
import { cn } from '@/lib/utils'
import { isFreshTask, peekTaskId, project } from '@/stores/workspace'

/** A flat 36px Home row (Pinned, My work, In review): project icon, key, status, title, optional due date; opens the task panel; right-click = the task context menu. `struck` = done (Pinned). */
const props = defineProps<{ task: Task; due?: boolean; struck?: boolean }>()
const taskProject = computed(() => project(props.task.project_id))
const dueText = computed(() => (props.due ? dateLabel(props.task.due_date, { relative: true }) : ''))
</script>

<template>
  <TaskContextMenu :task="task">
    <button type="button" :class="cn('flex h-9 w-full items-center gap-2.5 border-t px-1.5 text-left hover:bg-hover', peekTaskId === task.id && 'bg-selected hover:bg-selected', struck && 'text-muted-foreground opacity-70', isFreshTask(task.id) && 'row-fresh')"
      @click="peekTaskId = task.id">
      <ProjectIcon v-if="taskProject" :project="taskProject" :size="13" class="shrink-0" :title="taskProject.name" />
      <span class="task-key w-14 shrink-0 truncate">{{ taskKey(task, taskProject) }}</span>
      <StatusIcon :status="task.status" :state-id="task.state_id" :task-id="task.id" :size="13" class="shrink-0" />
      <span :class="cn('min-w-0 flex-1 truncate text-[13px]', struck && 'line-through decoration-faint')">{{ task.title }}</span>
      <span v-if="dueText" class="shrink-0 text-xs tabular-nums" :class="isOverdue(task) ? 'text-destructive' : 'text-muted-foreground'">{{ dueText }}</span>
    </button>
  </TaskContextMenu>
</template>
