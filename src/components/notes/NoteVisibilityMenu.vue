<script setup lang="ts">
import { computed } from 'vue'
import { Check, ChevronDown, FolderKanban, Lock, Users } from '@lucide/vue'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuLabel, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import ProjectIcon from '@/components/ProjectIcon.vue'
import type { NoteVisibility } from '@/lib/types'
import { isEmployee, project } from '@/stores/workspace'

/**
 * Who can see a note: Private (only me, the default) or Workspace (all admins and members).
 * Older notes shared with a project keep showing that project; switching away is one way.
 */
const props = defineProps<{ visibility: NoteVisibility; projectId: number | null; disabled?: boolean }>()
const emit = defineEmits<{ change: [value: { visibility: NoteVisibility; project_id: number | null }] }>()

const current = computed(() => {
  if (props.visibility === 'workspace') return { icon: Users, label: 'Workspace' }
  if (props.visibility === 'project') return { icon: FolderKanban, label: project(props.projectId)?.name ?? 'Project' }
  return { icon: Lock, label: 'Private' }
})
function pick(visibility: NoteVisibility, projectId: number | null = null) {
  if (visibility === props.visibility) return
  emit('change', { visibility, project_id: projectId })
}
</script>

<template>
  <DropdownMenu>
    <DropdownMenuTrigger as-child :disabled="disabled">
      <button class="chip max-w-[11rem]" :title="`Visibility: ${current.label}`" :disabled="disabled">
        <ProjectIcon v-if="visibility === 'project' && project(projectId)" :project="project(projectId)!" :size="13" />
        <component :is="current.icon" v-else class="size-3.5" />
        <span class="truncate">{{ current.label }}</span>
        <ChevronDown v-if="!disabled" class="size-3 shrink-0 opacity-60" />
      </button>
    </DropdownMenuTrigger>
    <DropdownMenuContent align="end" class="w-64">
      <DropdownMenuLabel class="text-xs font-normal text-muted-foreground">Who can see this note</DropdownMenuLabel>
      <DropdownMenuItem class="h-auto items-start py-1.5 text-[13px]" @select="pick('private')">
        <Lock class="mt-0.5 size-3.5" />
        <span class="flex-1"><span class="block">Private</span><span class="block text-xs text-muted-foreground">Only you (default)</span></span>
        <Check v-if="visibility === 'private'" class="size-3.5" />
      </DropdownMenuItem>
      <DropdownMenuItem v-if="isEmployee" class="h-auto items-start py-1.5 text-[13px]" @select="pick('workspace')">
        <Users class="mt-0.5 size-3.5" />
        <span class="flex-1"><span class="block">Workspace</span><span class="block text-xs text-muted-foreground">All admins and members (not clients)</span></span>
        <Check v-if="visibility === 'workspace'" class="size-3.5" />
      </DropdownMenuItem>
      <DropdownMenuItem v-if="visibility === 'project'" disabled class="h-auto items-start py-1.5 text-[13px]">
        <FolderKanban class="mt-0.5 size-3.5" />
        <span class="flex-1"><span class="block">{{ current.label }}</span><span class="block text-xs text-muted-foreground">Shared with this project</span></span>
        <Check class="size-3.5" />
      </DropdownMenuItem>
    </DropdownMenuContent>
  </DropdownMenu>
</template>
