<script setup lang="ts">
import { computed } from 'vue'
import HomeTaskRow from '@/components/home/HomeTaskRow.vue'
import { isClosed } from '@/lib/meta'
import { pinMotion, pinnedTasks } from '@/stores/pinned'

/*
 * Home "Pinned": tasks I pinned (stores/pinned.ts; "Pin" in the task menus, or `T` while hovering a
 * task row), open first, done ones struck through at the bottom until unpinned. Hidden while nothing is pinned.
 */
const openCount = computed(() => pinnedTasks.value.filter(t => !isClosed(t.status)).length)
</script>

<template>
  <Transition :css="false" @enter="pinMotion.onEnter" @leave="pinMotion.onLeave">
    <section v-if="pinnedTasks.length" class="mb-6">
      <header class="mb-1.5 flex h-7 items-center">
        <h2 class="text-sm font-semibold">Pinned <span class="ml-1.5 font-normal text-faint">· {{ openCount }}<template v-if="openCount !== pinnedTasks.length"> / {{ pinnedTasks.length }}</template></span></h2>
      </header>
      <TransitionGroup tag="div" :css="false" @enter="pinMotion.onEnter" @leave="pinMotion.onLeave">
        <div v-for="t in pinnedTasks" :key="t.id"><HomeTaskRow :task="t" due :struck="isClosed(t.status)" /></div>
      </TransitionGroup>
    </section>
  </Transition>
</template>
