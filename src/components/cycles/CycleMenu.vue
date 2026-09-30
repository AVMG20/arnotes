<script setup lang="ts">
import { CircleCheck, MoreHorizontal, Pencil, Trash2 } from '@lucide/vue'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { confirmDialog } from '@/lib/confirm'
import type { Cycle } from '@/lib/types'
import { completingCycle, cycleEditor, deleteCycle } from '@/stores/cycles'
import { canAdminProject, canEditProject, navigate, route } from '@/stores/workspace'

/** "…" menu of a cycle: edit / complete (editors), delete (project admins). */
const props = defineProps<{ cycle: Cycle }>()
// Deferred a frame so the closing menu doesn't cancel the dialog that opens next.
const later = (fn: () => void) => setTimeout(fn, 60)
function remove() {
  const c = props.cycle
  void confirmDialog({ title: `Delete cycle “${c.name}”?`, description: 'Its tasks are kept, without a cycle.', confirmLabel: 'Delete cycle' }).then(async ok => {
    if (!ok || !(await deleteCycle(c.id))) return
    if (route.value.name === 'cycles' && route.value.cycleId === c.id) navigate({ name: 'cycles', projectId: c.project_id })
  })
}
</script>

<template>
  <DropdownMenu v-if="canEditProject(cycle.project_id)">
    <DropdownMenuTrigger as-child @click.stop>
      <button type="button" class="grid size-7 place-items-center rounded-md text-faint hover:bg-accent hover:text-foreground" title="Cycle options">
        <MoreHorizontal class="size-4" />
      </button>
    </DropdownMenuTrigger>
    <DropdownMenuContent align="end" class="w-44" @click.stop @close-auto-focus.prevent>
      <DropdownMenuItem class="h-7 text-[13px]" @select="later(() => (cycleEditor = { projectId: cycle.project_id, cycle }))"><Pencil class="size-3.5" /> Edit</DropdownMenuItem>
      <DropdownMenuItem v-if="!cycle.completed_at" class="h-7 text-[13px]" @select="later(() => (completingCycle = cycle))"><CircleCheck class="size-3.5" /> Complete cycle</DropdownMenuItem>
      <template v-if="canAdminProject(cycle.project_id)">
        <DropdownMenuSeparator />
        <DropdownMenuItem class="h-7 text-[13px] text-destructive" @select="later(remove)"><Trash2 class="size-3.5" /> Delete</DropdownMenuItem>
      </template>
    </DropdownMenuContent>
  </DropdownMenu>
</template>
