<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import { Check, ExternalLink, Hash, Link2, Timer, Type } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import type { Field, FieldValue } from '@/lib/types'
import { dateLabel } from '@/lib/meta'
import { formatDuration, parseDuration } from '@/lib/duration'
import { cn } from '@/lib/utils'
import OptionPicker from './OptionPicker.vue'
import AssigneePicker from './AssigneePicker.vue'
import DatePicker from './DatePicker.vue'

/**
 * Edits one custom property value. `variant="chip"` for rows/cards/panel, `variant="cell"` fills a table cell.
 * Emits `null` to clear.
 */
const props = withDefaults(defineProps<{ field: Field; modelValue: FieldValue | undefined; disabled?: boolean; variant?: 'chip' | 'cell' }>(), { variant: 'chip' })
const emit = defineEmits<{ 'update:modelValue': [value: FieldValue] }>()
const value = computed(() => props.modelValue ?? null)
const option = (id: unknown) => props.field.options.find(o => o.id === id)
const selectOptions = computed(() => props.field.options.map(o => ({ value: o.id, label: o.label, color: o.color })))
const multi = computed(() => (Array.isArray(value.value) ? value.value : []) as string[])

// Free-text kinds (text / number / duration / url) edit in a small popover input.
const editing = ref(false)
const draft = ref('')
const input = ref<HTMLInputElement>()
/** Esc: closing the popover blurs the input, which would save the draft after all. */
let discard = false
function startEdit(open: boolean) {
  editing.value = open
  if (open) {
    discard = false
    draft.value = value.value == null ? '' : props.field.kind === 'duration' ? formatDuration(Number(value.value)) : String(value.value)
    nextTick(() => input.value?.focus())
  }
}
function cancel() { discard = true; editing.value = false }
function commit() {
  if (discard) return
  const raw = draft.value.trim()
  let next: FieldValue = raw || null
  if (props.field.kind === 'number' && raw) {
    const n = Number(raw)
    if (!Number.isFinite(n)) return
    next = n
  }
  if (props.field.kind === 'duration' && raw) {
    const minutes = parseDuration(raw)
    if (minutes == null) return
    next = minutes
  }
  if (props.field.kind === 'url' && raw && !/^(https?:\/\/|mailto:)/i.test(raw)) next = `https://${raw}`
  if (next !== value.value) emit('update:modelValue', next)
  editing.value = false
}
const display = computed(() => {
  const v = value.value
  if (v == null || v === '') return ''
  if (props.field.kind === 'url') {
    // Middle-truncate long links (host + start of path … tail); the full URL is in the tooltip.
    const s = String(v).replace(/^https?:\/\/(www\.)?/, '').replace(/\/$/, '')
    return s.length > 26 ? `${s.slice(0, 16)}…${s.slice(-6)}` : s
  }
  if (props.field.kind === 'number') return Number(v).toLocaleString()
  if (props.field.kind === 'duration') return formatDuration(Number(v))
  return String(v)
})
const trigger = computed(() => cn(
  props.variant === 'cell' ? 'flex h-full w-full items-center gap-1.5 px-2 text-left text-[13px] hover:bg-accent/60 disabled:hover:bg-transparent' : 'chip',
))
// Only http(s)/mailto values become links; anything else (e.g. `javascript:`) is shown as text.
const safeHref = computed(() => {
  const v = String(value.value ?? '').trim()
  return /^(https?:\/\/|mailto:)/i.test(v) && !/[\u0000-\u001f]/.test(v) ? v : null
})
const numeric = computed(() => props.field.kind === 'number' || props.field.kind === 'duration')
const invalid = computed(() => {
  const raw = draft.value.trim()
  if (!raw) return null
  if (props.field.kind === 'number' && !Number.isFinite(Number(raw))) return 'Enter a number'
  if (props.field.kind === 'duration' && parseDuration(raw) == null) return 'Enter a duration like 2h 30m'
  return null
})
const TextIcon = computed(() =>({ number: Hash, duration: Timer, url: Link2 } as Record<string, typeof Type>)[props.field.kind] ?? Type)
</script>

<template>
  <!-- select -->
  <OptionPicker v-if="field.kind === 'select'" :model-value="(value as string | null)" :options="[{ value: null, label: 'Empty' }, ...selectOptions]"
    :placeholder="field.name" :disabled="disabled" @change="emit('update:modelValue', $event as string | null)">
    <button type="button" :class="trigger" :disabled="disabled" :title="field.name">
      <span v-if="option(value)" class="inline-flex items-center gap-1.5 rounded px-1.5 py-px text-xs font-medium" :style="{ background: `${option(value)!.color}26`, color: option(value)!.color }">{{ option(value)!.label }}</span>
      <span v-else class="text-faint">{{ variant === 'cell' ? '' : field.name }}</span>
    </button>
  </OptionPicker>

  <!-- multi select -->
  <OptionPicker v-else-if="field.kind === 'multi_select'" :model-value="multi" multiple :options="selectOptions" :placeholder="field.name" :disabled="disabled"
    @change="emit('update:modelValue', ($event as string[]).length ? $event as string[] : null)">
    <button type="button" :class="[trigger, 'overflow-hidden']" :disabled="disabled" :title="field.name">
      <template v-if="multi.length">
        <span v-for="id in multi" :key="id" class="shrink-0 rounded px-1.5 py-px text-xs font-medium" :style="{ background: `${option(id)?.color ?? '#888'}26`, color: option(id)?.color }">{{ option(id)?.label ?? '?' }}</span>
      </template>
      <span v-else class="text-faint">{{ variant === 'cell' ? '' : field.name }}</span>
    </button>
  </OptionPicker>

  <!-- person -->
  <AssigneePicker v-else-if="field.kind === 'person' && variant === 'chip'" :project-id="field.project_id" :model-value="(value as number | null)" :placeholder="field.name" :disabled="disabled" @update:model-value="emit('update:modelValue', $event)" />
  <AssigneePicker v-else-if="field.kind === 'person'" :project-id="field.project_id" :model-value="(value as number | null)" :disabled="disabled" compact @update:model-value="emit('update:modelValue', $event)" class="mx-2" />

  <!-- date -->
  <DatePicker v-else-if="field.kind === 'date'" :model-value="(value as string | null)" :placeholder="field.name" :disabled="disabled" @update:model-value="emit('update:modelValue', $event)">
    <template v-if="variant === 'cell'" #default>
      <button type="button" :class="trigger" :disabled="disabled">{{ dateLabel(value as string | null) }}</button>
    </template>
  </DatePicker>

  <!-- checkbox -->
  <button v-else-if="field.kind === 'checkbox'" type="button" :disabled="disabled" :class="variant === 'cell' ? trigger : 'chip'" :title="field.name"
    @click.stop="emit('update:modelValue', !value)">
    <span :class="cn('grid size-3.5 place-items-center rounded-[4px] border', value ? 'border-primary bg-primary text-primary-foreground' : 'border-faint')">
      <Check v-if="value" class="size-2.5" :stroke-width="3" />
    </span>
    <span v-if="variant === 'chip'">{{ field.name }}</span>
  </button>

  <!-- text / number / duration / url -->
  <Popover v-else :open="editing" @update:open="startEdit">
    <PopoverTrigger as-child :disabled="disabled" @click.stop>
      <button type="button" :class="[trigger, 'min-w-0']" :disabled="disabled" :title="!numeric && value ? String(value) : field.name">
        <TextIcon v-if="variant === 'chip'" class="size-3.5 shrink-0" />
        <span v-if="display" :class="['truncate text-foreground', numeric && variant === 'cell' && 'ml-auto tabular-nums']">{{ display }}</span>
        <span v-else-if="variant === 'chip'">{{ field.name }}</span>
        <a v-if="field.kind === 'url' && display && safeHref" :href="safeHref" target="_blank" rel="noopener noreferrer" class="shrink-0 text-faint hover:text-primary" @click.stop><ExternalLink class="size-3" /></a>
      </button>
    </PopoverTrigger>
    <PopoverContent align="start" class="w-64 p-1.5 shadow-pop" @click.stop>
      <form @submit.prevent="commit">
        <input ref="input" v-model="draft" type="text" :inputmode="field.kind === 'number' ? 'decimal' : undefined"
          :placeholder="field.kind === 'url' ? 'https://…' : field.kind === 'duration' ? '2h 30m' : field.name" class="h-8 w-full rounded-md border bg-transparent px-2 text-[13px] outline-none focus:border-ring"
          @keydown.esc.stop="cancel" @blur="commit" />
      </form>
      <p v-if="invalid" class="px-1 pt-1 text-xs text-destructive">{{ invalid }}</p>
    </PopoverContent>
  </Popover>
</template>
