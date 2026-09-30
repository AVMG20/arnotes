<script setup lang="ts">
import { computed } from 'vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import StatusIcon from '@/components/props/StatusIcon.vue'
import type { Task } from '@/lib/types'
import { taskKey } from '@/lib/meta'
import { cn } from '@/lib/utils'
import { member, peekTaskId, project } from '@/stores/workspace'

/** A one-line task link for Home's side sections (In review, Jump back in): status, key, title, optional assignee. */
const props = defineProps<{ task: Task; showAssignee?: boolean }>()
const assignee = computed(() => (props.showAssignee ? member(props.task.assignee_id) : undefined))
</script>

<template>
  <button type="button" :class="cn('flex h-8 w-full items-center gap-2 rounded-md px-2 text-left hover:bg-hover', peekTaskId === task.id && 'bg-selected hover:bg-selected')"
    @click="peekTaskId = task.id">
    <StatusIcon :status="task.status" :state-id="task.state_id" :size="13" class="shrink-0" />
    <span class="task-key shrink-0">{{ taskKey(task, project(task.project_id)) }}</span>
    <span class="min-w-0 flex-1 truncate text-[13px]">{{ task.title }}</span>
    <MemberAvatar v-if="assignee" :member="assignee" :size="18" class="shrink-0" />
  </button>
</template>
