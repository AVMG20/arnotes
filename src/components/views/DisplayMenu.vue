<script setup lang="ts">
import { SlidersHorizontal } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { Switch } from '@/components/ui/switch'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import type { GroupBy } from '@/lib/types'
import { computed } from 'vue'
import { cyclesEnabled, filters, groupBy, viewGroupBy } from '@/stores/workspace'

const allGroupOptions: { id: GroupBy; label: string }[] = [
  { id: 'status', label: 'Status' },
  { id: 'priority', label: 'Priority' },
  { id: 'assignee', label: 'Assignee' },
  { id: 'label', label: 'Label' },
  { id: 'cycle', label: 'Cycle' },
  { id: 'none', label: 'None' },
]
const groupOptions = computed(() => allGroupOptions.filter(g => g.id !== 'cycle' || cyclesEnabled.value))
</script>

<template>
  <Popover>
    <PopoverTrigger as-child>
      <button type="button" class="chip"><SlidersHorizontal class="size-3.5" /> Display</button>
    </PopoverTrigger>
    <PopoverContent align="end" class="w-64 p-3 shadow-pop">
      <div class="space-y-3">
        <div>
          <p class="section-label mb-1.5">Group by</p>
          <ToggleGroup type="single" variant="outline" size="sm" :model-value="viewGroupBy" class="flex-wrap gap-1"
            @update:model-value="v => { if (v) groupBy = v as GroupBy }">
            <ToggleGroupItem v-for="g in groupOptions" :key="g.id" :value="g.id" class="h-7 rounded-md! border! text-xs">
              {{ g.label }}
            </ToggleGroupItem>
          </ToggleGroup>
        </div>
        <label class="flex h-7 cursor-pointer items-center justify-between text-[13px]">
          Show completed
          <Switch :model-value="filters.showCompleted" @update:model-value="v => (filters.showCompleted = !!v)" />
        </label>
        <label class="flex h-7 cursor-pointer items-center justify-between text-[13px]">
          Show sub-tasks
          <Switch :model-value="filters.showSubtasks" @update:model-value="v => (filters.showSubtasks = !!v)" />
        </label>
      </div>
    </PopoverContent>
  </Popover>
</template>
