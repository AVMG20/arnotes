<script setup lang="ts">
import { computed } from 'vue'
import { Skeleton } from '@/components/ui/skeleton'
import { route } from '@/stores/workspace'

/** Placeholder shown in the main surface while the workspace snapshot loads; shaped like the view about to appear. */
const kind = computed(() => (route.value.name === 'project' && route.value.view === 'board' ? 'board' : 'rows'))
const widths = ['w-2/5', 'w-1/2', 'w-1/3', 'w-3/5', 'w-2/5', 'w-1/2', 'w-1/4']
</script>

<template>
  <div class="min-h-0 flex-1 overflow-hidden" role="status" aria-label="Loading">
    <div v-if="kind === 'board'" class="flex h-full gap-3 overflow-hidden p-3">
      <div v-for="c in 4" :key="c" class="flex w-[300px] shrink-0 flex-col gap-2">
        <Skeleton class="h-9 rounded-lg" />
        <Skeleton v-for="n in 5 - c % 3" :key="n" class="h-20 rounded-md" />
      </div>
    </div>
    <div v-else class="p-3">
      <Skeleton class="mb-3 h-7 w-48" />
      <div v-for="(w, i) in [...widths, ...widths]" :key="i" class="flex h-9 items-center gap-3 border-b px-2">
        <Skeleton class="size-3.5 shrink-0 rounded-full" />
        <Skeleton class="h-3 w-12 shrink-0" />
        <Skeleton :class="['h-3', w]" />
        <Skeleton class="ml-auto hidden h-3 w-16 sm:block" />
        <Skeleton class="size-5 shrink-0 rounded-full" />
      </div>
    </div>
  </div>
</template>
