<script setup lang="ts">
import { computed } from 'vue'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { ESTIMATE_SCALES } from '@/lib/cycles'
import type { EstimateScale } from '@/lib/types'
import { estimateScale, setEstimateScale } from '@/stores/cycles'

/** Project settings → Estimates: off / points / linear (saves immediately; project admins). */
const props = defineProps<{ projectId: number; disabled?: boolean }>()
const scale = computed(() => estimateScale(props.projectId))
const hint = computed(() => ESTIMATE_SCALES.find(s => s.id === scale.value)?.hint)
</script>

<template>
  <div class="space-y-1.5">
    <p class="text-xs text-muted-foreground">Estimates</p>
    <ToggleGroup type="single" variant="outline" size="sm" :model-value="scale" :disabled="disabled" class="gap-1"
      @update:model-value="v => { if (v && v !== scale) void setEstimateScale(projectId, v as EstimateScale) }">
      <ToggleGroupItem v-for="s in ESTIMATE_SCALES" :key="s.id" :value="s.id" class="h-7 rounded-md! border! px-3 text-xs">{{ s.label }}</ToggleGroupItem>
    </ToggleGroup>
    <p class="text-[11px] text-faint">{{ hint }}<template v-if="scale !== 'off'"> · totals show on list groups, board columns and cycles</template></p>
    <p class="text-[11px] text-faint">Relative effort for cycle planning and burndown. To log time ("2h 30m"), add a Duration property instead.</p>
  </div>
</template>
