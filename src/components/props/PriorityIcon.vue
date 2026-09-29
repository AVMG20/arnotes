<script setup lang="ts">
import type { Priority } from '@/lib/types'
import { priorityMeta } from '@/lib/meta'

withDefaults(defineProps<{ priority: Priority; size?: number }>(), { size: 14 })
const level = { urgent: 3, high: 3, medium: 2, low: 1, none: 0 } as const
</script>

<template>
  <svg :width="size" :height="size" viewBox="0 0 14 14" class="shrink-0" role="img" :aria-label="priorityMeta(priority).label">
    <template v-if="priority === 'urgent'">
      <rect x="1" y="1" width="12" height="12" rx="3" :fill="priorityMeta('urgent').color" />
      <path d="M7 3.8v4" stroke="#fff" stroke-width="1.7" stroke-linecap="round" /><circle cx="7" cy="10.2" r="1" fill="#fff" />
    </template>
    <template v-else-if="priority === 'none'">
      <path d="M2.5 7h2M6 7h2M9.5 7h2" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" class="text-faint" />
    </template>
    <template v-else>
      <rect v-for="i in 3" :key="i" :x="1.5 + (i - 1) * 4" :y="11 - i * 3" width="3" :height="i * 3 + 1" rx="1"
        :fill="i <= level[priority] ? priorityMeta(priority).color : 'currentColor'" :class="i <= level[priority] ? '' : 'text-faint/40'" />
    </template>
  </svg>
</template>
