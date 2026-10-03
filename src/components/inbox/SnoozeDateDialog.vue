<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ChevronLeft, ChevronRight } from '@lucide/vue'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { addDays, todayISO } from '@/lib/meta'
import { snoozeLabel, snoozeOnDay } from '@/lib/snooze'
import { cn } from '@/lib/utils'

/** Inbox "Snooze → Pick a date…": a month grid + time (default 09:00); clicking a day snoozes until then. */
const open = defineModel<boolean>('open', { default: false })
const emit = defineEmits<{ pick: [until: Date] }>()

const time = ref('09:00')
const cursor = ref(todayISO())
watch(open, v => { if (v) { cursor.value = todayISO(); time.value = '09:00' } })

const monthStart = computed(() => `${cursor.value.slice(0, 7)}-01`)
const monthLabel = computed(() => new Intl.DateTimeFormat('en', { month: 'long', year: 'numeric' }).format(new Date(`${monthStart.value}T12:00:00`)))
const days = computed(() => {
  const first = new Date(`${monthStart.value}T12:00:00`)
  const start = addDays(monthStart.value, -((first.getDay() + 6) % 7))
  return Array.from({ length: 42 }, (_, i) => addDays(start, i))
})
function shiftMonth(n: number) {
  const d = new Date(`${monthStart.value}T12:00:00`)
  d.setMonth(d.getMonth() + n)
  cursor.value = d.toLocaleDateString('en-CA')
}
const at = (day: string) => snoozeOnDay(day, new Date(), time.value)
function pick(day: string) {
  const until = at(day)
  if (!until) return
  emit('pick', until)
  open.value = false
}
</script>

<template>
  <Dialog v-model:open="open">
    <!-- Opened from a context menu: ignore the focus bounce back to the row (see ConfirmDialog.vue). -->
    <DialogContent class="max-w-[288px] gap-0 p-3 shadow-pop sm:max-w-[288px]" :show-close-button="false" @interact-outside.prevent @focus-outside.prevent>
      <DialogTitle class="px-1 pb-2 text-[13px] font-semibold">Snooze until…</DialogTitle>
      <DialogDescription class="sr-only">Pick the day the notification comes back.</DialogDescription>
      <div class="flex items-center justify-between px-1 pb-1">
        <span class="text-xs font-semibold">{{ monthLabel }}</span>
        <div class="flex gap-0.5">
          <button type="button" class="grid size-6 place-items-center rounded hover:bg-accent" aria-label="Previous month" @click="shiftMonth(-1)"><ChevronLeft class="size-3.5" /></button>
          <button type="button" class="grid size-6 place-items-center rounded hover:bg-accent" aria-label="Next month" @click="shiftMonth(1)"><ChevronRight class="size-3.5" /></button>
        </div>
      </div>
      <div class="grid grid-cols-7 text-center text-[10px] text-faint">
        <span v-for="(d, i) in ['M', 'T', 'W', 'T', 'F', 'S', 'S']" :key="i" class="py-1">{{ d }}</span>
      </div>
      <div class="grid grid-cols-7 gap-0.5">
        <button v-for="day in days" :key="day" type="button" :disabled="!at(day)" :title="at(day) ? snoozeLabel(at(day)!) : undefined" @click="pick(day)"
          :class="cn('h-7 rounded text-xs tabular-nums hover:bg-accent disabled:pointer-events-none disabled:opacity-30',
            day.slice(0, 7) !== monthStart.slice(0, 7) && 'text-faint', day === todayISO() && 'font-bold text-primary')">
          {{ Number(day.slice(8)) }}
        </button>
      </div>
      <label class="mt-2 flex h-8 items-center gap-2 border-t px-1 pt-2 text-xs text-muted-foreground">
        At <input v-model="time" type="time" required class="h-6 rounded border bg-transparent px-1.5 text-xs text-foreground tabular-nums outline-none focus:border-primary" />
        <button type="button" class="ml-auto hover:text-foreground" @click="open = false">Cancel</button>
      </label>
    </DialogContent>
  </Dialog>
</template>
