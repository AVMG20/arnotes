<script setup lang="ts">
import { computed } from 'vue'
import { Sun } from '@lucide/vue'
import HomeTaskRow from '@/components/home/HomeTaskRow.vue'
import { addDays, isClosed, todayISO } from '@/lib/meta'
import { carryOver, clearPins, todayPins, todayView } from '@/stores/today'

/*
 * Home "Today": the tasks I pinned for today (stores/today.ts; "Add to Today" in the task menus or `t`
 * on a list row), done ones struck through at the bottom. Open pins from earlier days wait in a small
 * "N from yesterday — Carry over / Clear" bar. Empty = one subtle hint line.
 */
const list = computed(() => todayView.value.list)
const carry = computed(() => todayView.value.carry)
const openCount = computed(() => list.value.filter(t => !isClosed(t.status)).length)
const carryFrom = computed(() => {
  const ids = new Set(carry.value.map(t => t.id))
  const days = todayPins.value.filter(p => ids.has(p.task_id)).map(p => p.day)
  return days.every(d => d === addDays(todayISO(), -1)) ? 'from yesterday' : 'from earlier days'
})
</script>

<template>
  <section class="mb-6">
    <header class="mb-1.5 flex h-7 items-center">
      <h2 class="text-sm font-semibold">Today <span v-if="list.length" class="ml-1.5 font-normal text-faint">· {{ openCount }}<template v-if="openCount !== list.length"> / {{ list.length }}</template></span></h2>
    </header>
    <div v-if="carry.length" class="mb-1.5 flex h-8 items-center gap-2 rounded-md border border-dashed px-2.5 text-xs text-muted-foreground">
      <span class="min-w-0 flex-1 truncate">{{ carry.length }} {{ carryFrom }}</span>
      <button type="button" class="font-medium text-foreground hover:text-primary" @click="carryOver(carry.map(t => t.id))">Carry over</button>
      <span class="text-faint">·</span>
      <button type="button" class="hover:text-foreground" @click="clearPins(carry.map(t => t.id))">Clear</button>
    </div>
    <HomeTaskRow v-for="t in list" :key="t.id" :task="t" due :struck="isClosed(t.status)" />
    <p v-if="!list.length && !carry.length" class="flex items-center gap-2 px-1.5 text-xs text-faint">
      <Sun class="size-3.5" />Pin tasks for today: right-click → Add to Today, or <kbd class="font-sans">T</kbd> on a list row
    </p>
  </section>
</template>
