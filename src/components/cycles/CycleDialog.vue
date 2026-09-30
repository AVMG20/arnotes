<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import DatePicker from '@/components/props/DatePicker.vue'
import { addDays, todayISO } from '@/lib/meta'
import type { Cycle } from '@/lib/types'
import { createCycle, cycleEditor, cyclesFor, updateCycle } from '@/stores/cycles'
import { navigate } from '@/stores/workspace'

/** Create (`cycleEditor.cycle` = null) or edit a cycle. Defaults: next free 2-week slot, "Cycle N". */
const open = computed({ get: () => cycleEditor.value !== null, set: v => { if (!v) cycleEditor.value = null } })
const cycle = computed<Cycle | null>(() => cycleEditor.value?.cycle ?? null)
const form = reactive({ name: '', start_date: todayISO(), end_date: addDays(todayISO(), 13) })
const busy = ref(false)

watch(open, v => {
  if (!v) return
  const c = cycle.value
  if (c) { Object.assign(form, { name: c.name, start_date: c.start_date, end_date: c.end_date }); return }
  const list = cyclesFor(cycleEditor.value?.projectId)
  const lastEnd = list.reduce<string | null>((m, c) => (m == null || c.end_date > m ? c.end_date : m), null)
  const start = lastEnd && lastEnd >= todayISO() ? addDays(lastEnd, 1) : todayISO()
  Object.assign(form, { name: `Cycle ${list.length + 1}`, start_date: start, end_date: addDays(start, 13) })
})
const valid = computed(() => form.name.trim().length > 0 && !!form.start_date && !!form.end_date && form.start_date <= form.end_date)
async function save() {
  const editor = cycleEditor.value
  if (!editor || !valid.value || busy.value) return
  busy.value = true
  const input = { name: form.name.trim(), start_date: form.start_date, end_date: form.end_date }
  const saved = editor.cycle ? await updateCycle(editor.cycle.id, input) : await createCycle(editor.projectId, input)
  busy.value = false
  if (!saved) return
  cycleEditor.value = null
  if (!editor.cycle) navigate({ name: 'cycles', projectId: saved.project_id, cycleId: saved.id })
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent class="max-w-[400px] gap-3 p-4 shadow-pop sm:max-w-[400px]">
      <DialogTitle class="text-[14px] font-semibold">{{ cycle ? 'Edit cycle' : 'New cycle' }}</DialogTitle>
      <DialogDescription class="sr-only">Name and dates of the cycle</DialogDescription>
      <form class="space-y-3" @submit.prevent="save">
        <Input v-model="form.name" placeholder="Cycle name" maxlength="80" autofocus />
        <div class="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
          <DatePicker :model-value="form.start_date" placeholder="Start date" @update:model-value="v => { if (v) form.start_date = v }" />
          <span>→</span>
          <DatePicker :model-value="form.end_date" placeholder="End date" @update:model-value="v => { if (v) form.end_date = v }" />
        </div>
        <p v-if="form.start_date > form.end_date" class="text-xs text-destructive">The end date must be on or after the start date.</p>
        <div class="flex justify-end gap-2">
          <Button type="button" size="sm" variant="ghost" class="h-7 text-xs" @click="open = false">Cancel</Button>
          <Button type="submit" size="sm" class="h-7 text-xs" :disabled="!valid || busy">{{ cycle ? 'Save' : 'Create cycle' }}</Button>
        </div>
      </form>
    </DialogContent>
  </Dialog>
</template>
