<script setup lang="ts">
import { confirmDialog } from '@/lib/confirm'
import { computed, nextTick, reactive, ref } from 'vue'
import {
  CalendarClock, CalendarDays, CircleDot, ChevronDown, ChevronUp, Flag, GripVertical, Hash, IterationCw, Link2 as LinkIcon, ListChecks, Lock, Plus, SquareCheck, Tag, Timer, Trash2, Triangle, Type, UserRound,
} from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import WorkspaceSelect from '@/components/WorkspaceSelect.vue'
import { useKeyReorder } from '@/components/views/dragReorder'
import { mergeVisibleOrder, moveKey } from '@/lib/propertyOrder'
import type { Field, FieldKind, FieldOption } from '@/lib/types'
import { newId } from '@/lib/id'
import { FIELD_KINDS, PALETTE } from '@/lib/meta'
import { createField, cyclesEnabledFor, data, deleteField, hiddenPropertiesFor, propertiesFor, setCyclesEnabled, setPropertyHidden, setPropertyOrder, updateField } from '@/stores/workspace'
import { estimateScale, setEstimateScale } from '@/stores/cycles'
import { ESTIMATE_SCALES, scaleForKeptEstimates } from '@/lib/cycles'

/**
 * Project settings → Properties: the built-in task properties and the project's custom fields in one
 * list. Drag the grip (or Alt+↑/↓ on it, or the arrow buttons) to change the order used by the task
 * panel and the Table view. The switch keeps a property out of list rows, board cards and Table columns
 * (it stays in the task panel), except for Estimate and Cycle: those are project features, and their
 * switch turns them on/off everywhere (values are kept). Saves immediately; only project admins can
 * change any of it.
 */
const props = defineProps<{ projectId: number; disabled?: boolean }>()

const KIND_ICON: Record<FieldKind, typeof Type> = {
  text: Type, number: Hash, duration: Timer, select: CircleDot, multi_select: ListChecks, date: CalendarDays, checkbox: SquareCheck, url: LinkIcon, person: UserRound,
}
const BUILTIN_ICON: Record<string, typeof Type> = {
  status: CircleDot, priority: Flag, assignee: UserRound, labels: Tag, start_date: CalendarDays, due_date: CalendarClock, estimate: Triangle, cycle: IterationCw,
}

const entries = computed(() => propertiesFor(props.projectId))
const hidden = computed(() => hiddenPropertiesFor(props.projectId))
const keys = computed(() => entries.value.map(e => e.key))

// ---------- features (Estimate / Cycle): the switch turns them on/off for the whole project ----------
const scale = computed(() => estimateScale(props.projectId))
const SCALES = ESTIMATE_SCALES.filter(s => s.id !== 'off')
const isFeature = (key: string) => key === 'estimate' || key === 'cycle'
const isOn = (key: string) => (key === 'estimate' ? scale.value !== 'off' : key === 'cycle' ? cyclesEnabledFor(props.projectId) : !hidden.value.has(key))
function toggle(key: string, on: boolean) {
  if (key === 'estimate') void setEstimateScale(props.projectId, on ? scaleForKeptEstimates(data.value.tasks.filter(t => t.project_id === props.projectId).map(t => t.estimate)) : 'off')
  else if (key === 'cycle') void setCyclesEnabled(props.projectId, on)
  else void setPropertyHidden(props.projectId, key, !on)
}
function switchTitle(key: string, label: string) {
  if (key === 'estimate') return scale.value === 'off' ? 'Estimates are off for this project' : 'Estimates are on; off removes them everywhere (values are kept)'
  if (key === 'cycle') return cyclesEnabledFor(props.projectId) ? 'Cycles are on; off removes them everywhere (cycles and task values are kept)' : 'Cycles are off for this project'
  return hidden.value.has(key) ? `${label} is hidden in list, board and table (still in the task panel)` : `${label} is shown in list, board and table`
}

// ---------- ordering ----------
const save = (order: string[]) => setPropertyOrder(props.projectId, mergeVisibleOrder(propertiesFor(props.projectId).map(e => e.key), order))
const { dragKey, onDragStart, onDragOver, onDrop, end, dropAbove, dropBelow } = useKeyReorder(() => keys.value, save, () => !props.disabled)
/** Keyboard / button move; focus follows the row (re-ordering re-inserts its DOM node). */
async function move(key: string, dir: -1 | 1, focus: 'grip' | 'up' | 'down') {
  const next = moveKey(keys.value, key, dir)
  if (next === keys.value) return
  void save(next)
  await nextTick()
  document.querySelector<HTMLElement>(`[data-prop="${CSS.escape(key)}"] [data-focus="${focus}"]`)?.focus()
}
function onGripKey(e: KeyboardEvent, key: string) {
  if (!e.altKey || (e.key !== 'ArrowUp' && e.key !== 'ArrowDown')) return
  e.preventDefault()
  void move(key, e.key === 'ArrowUp' ? -1 : 1, 'grip')
}

// ---------- add / edit custom properties ----------
const draft = reactive({ name: '', kind: 'text' as FieldKind })
const adding = ref(false)
async function addProperty() {
  if (!draft.name.trim() || adding.value) return
  adding.value = true
  const options = draft.kind === 'select' || draft.kind === 'multi_select'
    ? [{ id: newId(), label: 'Option 1', color: PALETTE[0] }, { id: newId(), label: 'Option 2', color: PALETTE[1] }]
    : undefined
  const created = await createField(props.projectId, { name: draft.name.trim(), kind: draft.kind, options })
  adding.value = false
  if (created) { draft.name = ''; draft.kind = 'text' }
}

function renameField(field: Field, input: HTMLInputElement) {
  const name = input.value.trim()
  if (name && name !== field.name) updateField(field.id, { name })
  else input.value = field.name
}
function removeField(field: Field) {
  void confirmDialog({ title: `Delete property "${field.name}"?`, description: 'This removes its value from every task. This cannot be undone.', confirmLabel: 'Delete property' }).then(ok => { if (ok) void deleteField(field.id) })
}

// The whole list is saved each time, so a change made while the previous one is under way (a label left by
// clicking "Add option") must build on that one, and go out after it.
const optionSaves = new Map<number, { options: FieldOption[]; done: Promise<unknown> }>()
function changeOptions(field: Field, change: (options: FieldOption[]) => FieldOption[]) {
  const before = optionSaves.get(field.id)
  const options = change(before?.options ?? field.options)
  const done = Promise.resolve(before?.done).then(() => updateField(field.id, { name: fieldName(field), options }))
  const save = { options, done }
  optionSaves.set(field.id, save)
  void done.finally(() => { if (optionSaves.get(field.id) === save) optionSaves.delete(field.id) })
}
const fieldName = (field: Field) => data.value.fields.find(f => f.id === field.id)?.name ?? field.name
const addOption = (field: Field) => changeOptions(field, list => [...list, { id: newId(), label: `Option ${list.length + 1}`, color: PALETTE[list.length % PALETTE.length] }])
function renameOption(field: Field, option: FieldOption, input: HTMLInputElement) {
  const label = input.value.trim()
  if (label && label !== option.label) changeOptions(field, list => list.map(o => (o.id === option.id ? { ...o, label } : o)))
  else input.value = option.label
}
const recolorOption = (field: Field, id: string, color: string) => changeOptions(field, list => list.map(o => (o.id === id ? { ...o, color } : o)))
const removeOption = (field: Field, id: string) => changeOptions(field, list => list.filter(o => o.id !== id))
</script>

<template>
  <fieldset :disabled="disabled" class="min-w-0 space-y-4">
    <p class="text-xs text-muted-foreground">Drag to reorder. Switch a property off to keep it out of list rows, board cards and table columns; it stays in the task panel. Estimate and Cycle switch off for the whole project, task panel included (their values are kept).</p>
    <div class="divide-y rounded-lg border">
      <div v-for="(entry, i) in entries" :key="entry.key" :data-prop="entry.key" data-reorder-row
        class="flex min-h-11 items-center gap-2 px-3 py-2" :class="[dragKey === entry.key && 'opacity-40', dropAbove(entry.key) && '!border-t-2 !border-t-primary', dropBelow(entry.key) && '!border-b-2 !border-b-primary']"
        @dragover="onDragOver($event, entry.key)" @drop.prevent="onDrop">
        <button type="button" data-focus="grip" class="-ml-1.5 grid size-6 shrink-0 place-items-center rounded text-faint hover:bg-accent hover:text-foreground disabled:cursor-default disabled:opacity-30 disabled:hover:bg-transparent"
          :class="!disabled && 'cursor-grab active:cursor-grabbing'" :draggable="!disabled" :disabled="disabled"
          :title="disabled ? undefined : 'Drag to reorder (or Alt+↑ / Alt+↓)'" :aria-label="`Reorder ${entry.label}`"
          @dragstart="onDragStart($event, entry.key)" @dragend="end" @keydown="onGripKey($event, entry.key)">
          <GripVertical class="size-3.5" />
        </button>

        <template v-if="entry.kind === 'field'">
          <component :is="KIND_ICON[entry.field.kind]" class="size-3.5 shrink-0 text-faint" />
          <input :value="entry.field.name" class="h-7 min-w-0 flex-1 rounded bg-transparent px-1 text-[13px] outline-none focus:bg-accent"
            @keydown.enter.prevent="($event.target as HTMLInputElement).blur()" @blur="renameField(entry.field, $event.target as HTMLInputElement)" />
          <span class="shrink-0 text-[11px] text-faint">{{ FIELD_KINDS.find(k => k.id === entry.field.kind)?.label }}</span>

          <Popover v-if="entry.field.kind === 'select' || entry.field.kind === 'multi_select'">
            <PopoverTrigger as-child>
              <button type="button" class="chip chip-ghost h-6 shrink-0 text-xs">Options</button>
            </PopoverTrigger>
            <PopoverContent align="end" class="w-64 space-y-1.5 p-2 shadow-pop">
              <div v-for="opt in entry.field.options" :key="opt.id" class="flex items-center gap-1.5">
                <Popover>
                  <PopoverTrigger as-child><button type="button" class="size-3 shrink-0 rounded-full" :style="{ background: opt.color }" /></PopoverTrigger>
                  <PopoverContent align="start" class="w-40 p-1.5 shadow-pop">
                    <div class="grid grid-cols-6 gap-1">
                      <button v-for="c in PALETTE" :key="c" type="button" class="size-4 rounded-full" :style="{ background: c }" @click="recolorOption(entry.field, opt.id, c)" />
                    </div>
                  </PopoverContent>
                </Popover>
                <input :value="opt.label" class="h-6 min-w-0 flex-1 rounded bg-transparent px-1 text-xs outline-none focus:bg-accent"
                  @keydown.enter.prevent="($event.target as HTMLInputElement).blur()" @blur="renameOption(entry.field, opt, $event.target as HTMLInputElement)" />
                <button type="button" class="grid size-5 shrink-0 place-items-center rounded text-faint hover:text-destructive" @click="removeOption(entry.field, opt.id)">
                  <Trash2 class="size-3" />
                </button>
              </div>
              <button type="button" class="menu-item h-7 text-xs text-muted-foreground" @click="addOption(entry.field)"><Plus class="size-3.5" /> Add option</button>
            </PopoverContent>
          </Popover>
        </template>
        <template v-else>
          <component :is="BUILTIN_ICON[entry.key]" class="size-3.5 shrink-0 text-faint" />
          <span class="min-w-0 truncate px-1 text-[13px]" :class="[!isFeature(entry.key) && 'flex-1', isFeature(entry.key) && !isOn(entry.key) && 'text-muted-foreground']">{{ entry.label }}</span>
          <span v-if="isFeature(entry.key)" class="flex min-w-0 flex-1 items-center gap-1 overflow-hidden">
            <template v-if="entry.key === 'estimate' && scale !== 'off'">
              <button v-for="s in SCALES" :key="s.id" type="button" class="h-6 shrink-0 rounded-md border px-2 text-[11px] transition-colors"
                :class="scale === s.id ? 'border-foreground/30 bg-accent font-medium text-foreground' : 'text-muted-foreground hover:text-foreground'"
                :title="s.hint" :aria-pressed="scale === s.id" @click="scale !== s.id && setEstimateScale(projectId, s.id)">{{ s.label }} <span class="text-faint">{{ s.hint }}</span></button>
            </template>
            <span v-else class="truncate text-[11px] text-faint"
              :title="entry.key === 'estimate' ? 'Relative effort for cycle planning and burndown. To log time (&quot;2h 30m&quot;), add a Duration property instead.' : undefined">
              {{ entry.key === 'estimate' ? 'Story points for planning and burndown' : 'Time-boxed sprints with burndown' }}
            </span>
          </span>
          <span class="inline-flex shrink-0 items-center gap-1 rounded border px-1.5 py-px text-[10px] font-medium text-muted-foreground" title="Built-in properties can be reordered but not renamed or deleted">
            <Lock class="size-2.5" /> Built-in
          </span>
        </template>

        <Switch :model-value="isOn(entry.key)" :disabled="disabled" class="shrink-0" :title="switchTitle(entry.key, entry.label)"
          :aria-label="isFeature(entry.key) ? `Use ${entry.label} in this project` : `Show ${entry.label} in list, board and table`" @update:model-value="toggle(entry.key, !!$event)" />
        <div class="flex shrink-0 items-center">
          <button type="button" data-focus="up" class="grid size-6 place-items-center rounded text-faint hover:bg-accent hover:text-foreground disabled:opacity-30" :disabled="i === 0" :aria-label="`Move ${entry.label} up`" @click="move(entry.key, -1, 'up')"><ChevronUp class="size-3.5" /></button>
          <button type="button" data-focus="down" class="grid size-6 place-items-center rounded text-faint hover:bg-accent hover:text-foreground disabled:opacity-30" :disabled="i === entries.length - 1" :aria-label="`Move ${entry.label} down`" @click="move(entry.key, 1, 'down')"><ChevronDown class="size-3.5" /></button>
        </div>
        <button v-if="entry.kind === 'field'" type="button" class="grid size-6 shrink-0 place-items-center rounded text-faint hover:bg-accent hover:text-destructive" title="Delete property" @click="removeField(entry.field)"><Trash2 class="size-3.5" /></button>
        <span v-else class="size-6 shrink-0" />
      </div>
    </div>

    <div v-if="!disabled" class="flex items-end gap-2 rounded-lg border border-dashed p-2.5">
      <div class="flex-1 space-y-1.5">
        <Label class="text-xs text-muted-foreground">Property name</Label>
        <Input v-model="draft.name" maxlength="40" placeholder="e.g. Sprint, Effort, Client" @keydown.enter.prevent="addProperty" />
      </div>
      <div class="w-40 space-y-1.5">
        <Label class="text-xs text-muted-foreground">Type</Label>
        <WorkspaceSelect v-model="draft.kind" size="md" label="Type" :options="FIELD_KINDS.map(k => ({ value: k.id, label: k.label }))" />
      </div>
      <Button class="h-9" :disabled="!draft.name.trim() || adding" @click="addProperty">Add property</Button>
    </div>
  </fieldset>
</template>
