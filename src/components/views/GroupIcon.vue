<script setup lang="ts">
import { Circle, IterationCw } from '@lucide/vue'
import StatusIcon from '@/components/props/StatusIcon.vue'
import PriorityIcon from '@/components/props/PriorityIcon.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import { member } from '@/stores/workspace'
import type { TaskGroup } from './grouping'

withDefaults(defineProps<{ group: TaskGroup; size?: number }>(), { size: 14 })
</script>

<template>
  <StatusIcon v-if="group.statusId" :status="group.statusId" :state-id="group.state?.id" :size="size" />
  <PriorityIcon v-else-if="group.priorityId" :priority="group.priorityId" :size="size" />
  <MemberAvatar v-else-if="group.memberId !== undefined" :member="member(group.memberId)" :size="size + 4" />
  <IterationCw v-else-if="group.cycleId !== undefined" class="shrink-0 text-muted-foreground" :size="size - 2" />
  <span v-else-if="group.labelId" class="inline-block shrink-0 rounded-full" :style="{ background: group.color, width: `${size - 4}px`, height: `${size - 4}px` }" />
  <Circle v-else class="shrink-0 text-faint" :size="size - 2" />
</template>
