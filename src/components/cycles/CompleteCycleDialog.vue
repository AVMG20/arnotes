<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { IterationCw } from '@lucide/vue'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import OptionPicker from '@/components/props/OptionPicker.vue'
import { isClosed } from '@/lib/meta'
import { completeCycle, completingCycle as cycle, openCyclesFor } from '@/stores/cycles'
import { data } from '@/stores/workspace'

/** "Complete cycle": unfinished tasks move to another open cycle (default: the next one) or out of any cycle. */
const open = computed({ get: () => cycle.value !== null, set: v => { if (!v) cycle.value = null } })
const unfinished = computed(() => (cycle.value ? data.value.tasks.filter(t => t.cycle_id === cycle.value!.id && !isClosed(t.status)).length : 0))
const targets = computed(() => (cycle.value ? openCyclesFor(cycle.value.project_id).filter(c => c.id !== cycle.value!.id) : []))
const moveTo = ref<number | null>(null)
const busy = ref(false)
watch(cycle, c => {
  if (!c) return
  moveTo.value = (targets.value.find(t => t.start_date >= c.start_date) ?? null)?.id ?? null
})
const options = computed(() => [{ value: null as number | null, label: 'No cycle' }, ...targets.value.map(c => ({ value: c.id as number | null, label: c.name }))])
const target = computed(() => targets.value.find(c => c.id === moveTo.value))

async function confirm() {
  if (!cycle.value || busy.value) return
  busy.value = true
  const ok = await completeCycle(cycle.value.id, unfinished.value ? moveTo.value : null)
  busy.value = false
  if (ok) cycle.value = null
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent class="max-w-[420px] gap-3 p-4 shadow-pop sm:max-w-[420px]" @click.stop>
      <DialogTitle class="text-[14px] font-semibold">Complete “{{ cycle?.name }}”</DialogTitle>
      <DialogDescription v-if="unfinished" class="flex flex-wrap items-center gap-1.5 text-[13px] text-muted-foreground">
        Move its {{ unfinished }} unfinished task{{ unfinished === 1 ? '' : 's' }} to
        <OptionPicker :model-value="moveTo" :options="options" placeholder="Move tasks to…" @change="v => moveTo = typeof v === 'number' ? v : null">
          <button type="button" class="chip"><IterationCw class="size-3" /><span class="text-foreground">{{ target?.name ?? 'No cycle' }}</span></button>
        </OptionPicker>
      </DialogDescription>
      <DialogDescription v-else class="text-[13px] text-muted-foreground">Every task in this cycle is finished.</DialogDescription>
      <p class="text-xs text-faint">Completed cycles keep their finished tasks and take no new ones.</p>
      <div class="flex justify-end gap-2">
        <Button size="sm" variant="ghost" class="h-7 text-xs" @click="cycle = null">Cancel</Button>
        <Button size="sm" class="h-7 text-xs" :disabled="busy" @click="confirm">Complete cycle</Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
