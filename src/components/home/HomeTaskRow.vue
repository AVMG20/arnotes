<script setup lang="ts">
import { computed } from 'vue'
import StatusIcon from '@/components/props/StatusIcon.vue'
import type { Task } from '@/lib/types'
import { dateLabel, isOverdue, taskKey } from '@/lib/meta'
import { cn } from '@/lib/utils'
import { peekTaskId, project } from '@/stores/workspace'

/** A flat 36px Home row (My work, In review): key, status, title, optional due date; opens the task panel. */
const props = defineProps<{ task: Task; due?: boolean }>()
const dueText = computed(() => (props.due ? dateLabel(props.task.due_date, { relative: true }) : ''))
</script>

<template>
  <button type="button" :class="cn('flex h-9 w-full items-center gap-2.5 border-t px-1.5 text-left hover:bg-hover', peekTaskId === task.id && 'bg-selected hover:bg-selected')"
    @click="peekTaskId = task.id">
    <span class="task-key w-14 shrink-0 truncate">{{ taskKey(task, project(task.project_id)) }}</span>
    <StatusIcon :status="task.status" :state-id="task.state_id" :size="13" class="shrink-0" />
    <span class="min-w-0 flex-1 truncate text-[13px]">{{ task.title }}</span>
    <span v-if="dueText" class="shrink-0 text-xs tabular-nums" :class="isOverdue(task) ? 'text-destructive' : 'text-muted-foreground'">{{ dueText }}</span>
  </button>
</template>
