<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import OptionPicker from '@/components/props/OptionPicker.vue'
import StatusIcon from '@/components/props/StatusIcon.vue'
import { isClosedCategory } from '@/lib/meta'
import type { ProjectState } from '@/lib/types'
import { deleteState, stateById, statesFor, taskCountInState } from '@/stores/states'

/** Delete a workflow state; when tasks use it, they must move to another state first. */
const state = defineModel<ProjectState | null>('state', { default: null })
const open = computed({ get: () => state.value !== null, set: v => { if (!v) state.value = null } })
const others = computed(() => (state.value ? statesFor(state.value.project_id).filter(s => s.id !== state.value!.id) : []))
const count = computed(() => (state.value ? taskCountInState(state.value.id) : 0))
const moveTo = ref<number | null>(null)
const busy = ref(false)
// Same guards as the server: keep ≥1 state, ≥1 open and ≥1 completed state.
const blocker = computed(() => {
  if (!state.value) return ''
  if (!others.value.length) return 'A project needs at least one state.'
  if (!others.value.some(s => !isClosedCategory(s.category))) return 'A project needs at least one open state.'
  if (!others.value.some(s => s.category === 'completed')) return 'A project needs at least one completed state.'
  return ''
})
watch(state, s => {
  if (!s) return
  // Default target: another state of the same category, else the first remaining one.
  moveTo.value = (others.value.find(o => o.category === s.category) ?? others.value[0])?.id ?? null
})
const options = computed(() => others.value.map(s => ({ value: s.id, label: s.name })))
const target = computed(() => (moveTo.value != null ? stateById.value.get(moveTo.value) : undefined))

async function confirm() {
  if (!state.value || busy.value || blocker.value || (count.value && moveTo.value == null)) return
  busy.value = true
  const ok = await deleteState(state.value.id, count.value ? moveTo.value : null)
  busy.value = false
  if (ok) state.value = null
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent class="max-w-[400px] gap-3 p-4 shadow-pop sm:max-w-[400px]" @click.stop>
      <DialogTitle class="text-[14px] font-semibold">Delete “{{ state?.name }}”</DialogTitle>
      <DialogDescription v-if="blocker" class="text-[13px] text-destructive">{{ blocker }}</DialogDescription>
      <DialogDescription v-else-if="count" class="flex flex-wrap items-center gap-1.5 text-[13px] text-muted-foreground">
        Move its {{ count }} task{{ count === 1 ? '' : 's' }} to
        <OptionPicker :model-value="moveTo" :options="options" placeholder="Move tasks to…" @change="v => moveTo = typeof v === 'number' ? v : null">
          <button type="button" class="chip">
            <StatusIcon v-if="target" :state-id="target.id" />
            <span class="text-foreground">{{ target?.name ?? 'Pick a state' }}</span>
          </button>
          <template #icon="{ option }"><StatusIcon :state-id="option.value" /></template>
        </OptionPicker>
      </DialogDescription>
      <DialogDescription v-else class="text-[13px] text-muted-foreground">No tasks use this state.</DialogDescription>
      <div class="flex justify-end gap-2">
        <Button size="sm" variant="ghost" class="h-7 text-xs" @click="state = null">Cancel</Button>
        <Button size="sm" variant="destructive" class="h-7 text-xs" :disabled="busy || !!blocker || (!!count && moveTo == null)" @click="confirm">Delete state</Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
