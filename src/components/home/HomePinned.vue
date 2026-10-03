<script setup lang="ts">
import { computed } from 'vue'
import { Pin } from '@lucide/vue'
import HomeTaskRow from '@/components/home/HomeTaskRow.vue'
import { isClosed } from '@/lib/meta'
import { pinnedTasks } from '@/stores/pinned'

/*
 * Home "Pinned": tasks I pinned (stores/pinned.ts; "Pin" in the task menus, or `T` while hovering a
 * task row), open first, done ones struck through at the bottom until unpinned. Empty = one hint line.
 */
const openCount = computed(() => pinnedTasks.value.filter(t => !isClosed(t.status)).length)
</script>

<template>
  <section class="mb-6">
    <header class="mb-1.5 flex h-7 items-center">
      <h2 class="text-sm font-semibold">Pinned <span v-if="pinnedTasks.length" class="ml-1.5 font-normal text-faint">· {{ openCount }}<template v-if="openCount !== pinnedTasks.length"> / {{ pinnedTasks.length }}</template></span></h2>
    </header>
    <HomeTaskRow v-for="t in pinnedTasks" :key="t.id" :task="t" due :struck="isClosed(t.status)" />
    <p v-if="!pinnedTasks.length" class="flex items-center gap-2 px-1.5 text-xs text-faint">
      <Pin class="size-3.5" />Pin tasks here: hover a task and press <kbd class="font-sans">T</kbd>, or right-click → Pin
    </p>
  </section>
</template>
