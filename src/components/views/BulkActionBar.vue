<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { toast } from 'vue-sonner'
import { ArrowRightLeft, CalendarDays, CircleDot, Flag, IterationCw, Tag, Trash2, Triangle, UserRound, X } from '@lucide/vue'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import StatusIcon from '@/components/props/StatusIcon.vue'
import PriorityIcon from '@/components/props/PriorityIcon.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import DatePicker from '@/components/props/DatePicker.vue'
import { PRIORITIES, STATE_CATEGORIES } from '@/lib/meta'
import { statesFor } from '@/stores/states'
import { estimateScale, openCyclesFor } from '@/stores/cycles'
import { estimateLabel, estimateValues } from '@/lib/cycles'
import type { TaskPatch } from '@/lib/types'
import { activeProjectId, allLabels, canEdit, cyclesEnabledFor, deleteTasks, editableProjects, memberHasAccess, people, taskById, updateTask } from '@/stores/workspace'
import { requestMove } from '@/stores/transfer'
import { clearSelection, selectedIds } from './selection'

// Selected tasks that still exist (someone else may have deleted some).
const ids = computed(() => [...selectedIds.value].filter(id => taskById.value.has(id)))
const count = computed(() => ids.value.length)
// Status: the shared project's states when every selected task is in one project, else categories.
const sharedProject = computed(() => { const ps = new Set(ids.value.map(id => taskById.value.get(id)?.project_id)); return ps.size === 1 ? [...ps][0] ?? null : null })
const bulkStates = computed(() => statesFor(sharedProject.value))
// Cycle / estimate need one shared project (cycles and scales are per project).
const bulkCycles = computed(() => openCyclesFor(sharedProject.value))
const bulkScale = computed(() => estimateScale(sharedProject.value))
const assignees = computed(() => people.value.filter(m => m.role !== 'Client' && memberHasAccess(m.id, activeProjectId.value)))
const canMove = computed(() => editableProjects.value.some(p => p.id !== activeProjectId.value))

/** Sums up what went through (failed edits already showed their error); the selection may be another one by now. */
function report(verb: string, results: unknown[]) {
  const n = results.filter(Boolean).length
  if (n) toast.success(`${verb} ${n} task${n === 1 ? '' : 's'}`)
}
async function applyBulk(patch: TaskPatch, verb: string) {
  report(verb, await Promise.all(ids.value.map(id => updateTask(id, patch))))
}
async function addLabel(labelId: number) {
  report('Labelled', await Promise.all(ids.value.map(id => {
    const t = taskById.value.get(id)
    return !t || t.label_ids.includes(labelId) ? t : updateTask(id, { label_ids: [...t.label_ids, labelId] })
  })))
}

const confirmDelete = ref(false)
watch(selectedIds, () => { confirmDelete.value = false })
async function handleDelete() {
  if (!confirmDelete.value) { confirmDelete.value = true; return }
  const targets = ids.value
  confirmDelete.value = false
  clearSelection()
  await deleteTasks(targets) // one toast with Undo (soft delete, see stores/workspace.ts)
}
</script>

<template>
  <Transition enter-active-class="animate-in fade-in-0 slide-in-from-bottom-3 duration-150 ease-out motion-reduce:animate-none"
    leave-active-class="animate-out fade-out-0 slide-out-to-bottom-3 duration-100 ease-in motion-reduce:animate-none">
    <div v-if="count && canEdit" class="fixed inset-x-0 bottom-5 z-40 flex justify-center px-3">
      <div class="flex max-w-full items-center gap-0.5 overflow-x-auto rounded-xl border bg-popover p-1 shadow-pop">
        <span class="shrink-0 px-2.5 text-[12.5px] font-medium tabular-nums">{{ count }} selected</span>
        <div class="mx-0.5 h-5 w-px shrink-0 bg-border" />

        <DropdownMenu>
          <DropdownMenuTrigger as-child>
            <button type="button" class="chip chip-ghost shrink-0"><CircleDot class="size-3.5" /> Status</button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="center" class="w-44">
            <template v-if="bulkStates.length">
              <DropdownMenuItem v-for="s in bulkStates" :key="s.id" @select="applyBulk({ state_id: s.id }, 'Updated')">
                <StatusIcon :state-id="s.id" /> {{ s.name }}
              </DropdownMenuItem>
            </template>
            <template v-else>
              <DropdownMenuItem v-for="c in STATE_CATEGORIES" :key="c.id" @select="applyBulk({ status: c.status }, 'Updated')">
                <StatusIcon :category="c.id" /> {{ c.label }}
              </DropdownMenuItem>
            </template>
          </DropdownMenuContent>
        </DropdownMenu>

        <DropdownMenu>
          <DropdownMenuTrigger as-child>
            <button type="button" class="chip chip-ghost shrink-0"><Flag class="size-3.5" /> Priority</button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="center" class="w-44">
            <DropdownMenuItem v-for="p in PRIORITIES" :key="p.id" @select="applyBulk({ priority: p.id }, 'Updated')">
              <PriorityIcon :priority="p.id" /> {{ p.label }}
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>

        <DropdownMenu>
          <DropdownMenuTrigger as-child>
            <button type="button" class="chip chip-ghost shrink-0"><UserRound class="size-3.5" /> Assignee</button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="center" class="w-48">
            <DropdownMenuItem @select="applyBulk({ assignee_id: null }, 'Updated')"><MemberAvatar :size="16" /> No assignee</DropdownMenuItem>
            <DropdownMenuItem v-for="m in assignees" :key="m.id" @select="applyBulk({ assignee_id: m.id }, 'Updated')">
              <MemberAvatar :member="m" :size="16" /> {{ m.name }}
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>

        <DropdownMenu>
          <DropdownMenuTrigger as-child>
            <button type="button" class="chip chip-ghost shrink-0"><Tag class="size-3.5" /> Labels</button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="center" class="w-48">
            <template v-if="allLabels.length">
              <DropdownMenuItem v-for="l in allLabels" :key="l.id" @select="addLabel(l.id)">
                <span class="size-2.5 shrink-0 rounded-full" :style="{ background: l.color }" /> {{ l.name }}
              </DropdownMenuItem>
            </template>
            <p v-else class="px-2 py-3 text-center text-xs text-faint">No labels yet</p>
          </DropdownMenuContent>
        </DropdownMenu>

        <DropdownMenu v-if="sharedProject != null && cyclesEnabledFor(sharedProject) && bulkCycles.length">
          <DropdownMenuTrigger as-child>
            <button type="button" class="chip chip-ghost shrink-0"><IterationCw class="size-3.5" /> Cycle</button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="center" class="w-48">
            <DropdownMenuItem @select="applyBulk({ cycle_id: null }, 'Updated')"><IterationCw class="size-3.5 text-faint" /> No cycle</DropdownMenuItem>
            <DropdownMenuItem v-for="c in bulkCycles" :key="c.id" @select="applyBulk({ cycle_id: c.id }, 'Updated')">
              <IterationCw class="size-3.5 text-faint" /> {{ c.name }}
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>

        <DropdownMenu v-if="sharedProject != null && bulkScale !== 'off'">
          <DropdownMenuTrigger as-child>
            <button type="button" class="chip chip-ghost shrink-0"><Triangle class="size-3.5" /> Estimate</button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="center" class="w-40">
            <DropdownMenuItem @select="applyBulk({ estimate: null }, 'Updated')">No estimate</DropdownMenuItem>
            <DropdownMenuItem v-for="n in estimateValues(bulkScale)" :key="n" @select="applyBulk({ estimate: n }, 'Updated')">{{ estimateLabel(n, bulkScale) }}</DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>

        <DatePicker :model-value="null" @update:model-value="v => applyBulk({ due_date: v }, 'Updated')">
          <button type="button" class="chip chip-ghost shrink-0"><CalendarDays class="size-3.5" /> Due date</button>
        </DatePicker>

        <button v-if="canMove" type="button" class="chip chip-ghost shrink-0" @click="requestMove(ids)"><ArrowRightLeft class="size-3.5" /> Move to project…</button>

        <div class="mx-0.5 h-5 w-px shrink-0 bg-border" />
        <button type="button" class="chip chip-ghost shrink-0" :class="confirmDelete ? 'border-destructive/50 text-destructive' : ''" @click="handleDelete">
          <Trash2 class="size-3.5" /> {{ confirmDelete ? 'Confirm delete' : 'Delete' }}
        </button>
        <button type="button" class="grid size-7 shrink-0 place-items-center rounded-md text-faint hover:bg-accent hover:text-foreground" title="Clear selection" @click="clearSelection">
          <X class="size-3.5" />
        </button>
      </div>
    </div>
  </Transition>
</template>
