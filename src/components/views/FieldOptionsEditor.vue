<script setup lang="ts">
import { Plus, X } from '@lucide/vue'
import type { FieldOption } from '@/lib/types'
import { newId } from '@/lib/id'
import { PALETTE } from '@/lib/meta'

/** Add/remove/rename options for a select or multi-select property. Shared by AddFieldPopover and the table's field header menu. */
const options = defineModel<FieldOption[]>({ required: true })

function add() {
  options.value = [...options.value, { id: newId(), label: '', color: PALETTE[options.value.length % PALETTE.length] }]
}
function remove(i: number) { options.value = options.value.filter((_, idx) => idx !== i) }
function rename(i: number, label: string) { options.value = options.value.map((o, idx) => (idx === i ? { ...o, label } : o)) }
</script>

<template>
  <div class="space-y-1">
    <div v-for="(o, i) in options" :key="o.id" class="flex items-center gap-1.5">
      <span class="size-3 shrink-0 rounded-full" :style="{ background: o.color }" />
      <input :value="o.label" class="h-7 flex-1 rounded border bg-transparent px-2 text-xs outline-none focus:border-ring" placeholder="Option name"
        @input="rename(i, ($event.target as HTMLInputElement).value)" />
      <button type="button" class="grid size-6 shrink-0 place-items-center rounded text-faint hover:bg-accent hover:text-foreground" @click="remove(i)">
        <X class="size-3.5" />
      </button>
    </div>
    <button type="button" class="menu-item h-7 text-xs text-muted-foreground" @click="add"><Plus class="size-3.5" /> Add option</button>
  </div>
</template>
