<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { CalendarDays, ChevronLeft, ChevronRight, X } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { addDays, dateLabel, todayISO } from '@/lib/meta'
import { cn } from '@/lib/utils'

const props = withDefaults(defineProps<{
  modelValue: string | null
  placeholder?: string
  disabled?: boolean
  compact?: boolean
  overdue?: boolean
  icon?: boolean
}>(), { placeholder: 'Due date', icon: true })
const emit = defineEmits<{ 'update:modelValue': [value: string | null] }>()
const open = ref(false)
const cursor = ref(props.modelValue ?? todayISO())
watch(open, v => { if (v) cursor.value = props.modelValue ?? todayISO() })

const monthStart = computed(() => `${cursor.value.slice(0, 7)}-01`)
const monthLabel = computed(() => new Intl.DateTimeFormat('en', { month: 'long', year: 'numeric' }).format(new Date(`${monthStart.value}T12:00:00`)))
// 6-week grid starting on Monday.
const days = computed(() => {
  const first = new Date(`${monthStart.value}T12:00:00`)
  const offset = (first.getDay() + 6) % 7
  const start = addDays(monthStart.value, -offset)
  return Array.from({ length: 42 }, (_, i) => addDays(start, i))
})
function shiftMonth(n: number) {
  const d = new Date(`${monthStart.value}T12:00:00`)
  d.setMonth(d.getMonth() + n)
  cursor.value = d.toLocaleDateString('en-CA')
}
function pick(value: string | null) { emit('update:modelValue', value); open.value = false }
const quick = computed(() => {
  const t = todayISO()
  const monday = addDays(t, ((8 - new Date(`${t}T12:00:00`).getDay()) % 7) || 7)
  return [{ label: 'Today', value: t }, { label: 'Tomorrow', value: addDays(t, 1) }, { label: 'Next week', value: monday }, { label: 'In 2 weeks', value: addDays(t, 14) }]
})
</script>

<template>
  <Popover v-model:open="open">
    <PopoverTrigger as-child :disabled="disabled" @click.stop>
      <slot :label="dateLabel(modelValue, { relative: true })">
        <button type="button" :disabled="disabled" :class="cn('chip', !modelValue && compact && 'chip-ghost px-1.5', overdue && modelValue && 'border-destructive/40 text-destructive')">
          <CalendarDays v-if="icon" class="size-3.5" />
          <span v-if="modelValue" :class="overdue ? '' : 'text-foreground'">{{ dateLabel(modelValue, { relative: true }) }}</span>
          <span v-else-if="!compact">{{ placeholder }}</span>
        </button>
      </slot>
    </PopoverTrigger>
    <PopoverContent align="start" class="w-64 p-2 shadow-pop" @click.stop>
      <div class="mb-2 grid grid-cols-2 gap-1">
        <button v-for="q in quick" :key="q.label" type="button" class="menu-item h-7 justify-between text-xs" @click="pick(q.value)">
          {{ q.label }}<span class="text-faint">{{ dateLabel(q.value) }}</span>
        </button>
      </div>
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
        <button v-for="day in days" :key="day" type="button" @click="pick(day)"
          :class="cn('h-7 rounded text-xs tabular-nums hover:bg-accent',
            day.slice(0, 7) !== monthStart.slice(0, 7) && 'text-faint',
            day === todayISO() && 'font-bold text-primary',
            day === modelValue && 'bg-primary font-semibold text-primary-foreground hover:bg-primary')">
          {{ Number(day.slice(8)) }}
        </button>
      </div>
      <button v-if="modelValue" type="button" class="menu-item mt-2 h-7 border-t pt-1 text-xs text-muted-foreground" @click="pick(null)"><X class="size-3.5" /> Clear date</button>
    </PopoverContent>
  </Popover>
</template>
