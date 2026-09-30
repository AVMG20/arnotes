<script setup lang="ts">
import { computed } from 'vue'
import { Check, ChevronDown, FolderKanban, Lock, Users } from '@lucide/vue'
import {
  DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuLabel, DropdownMenuSeparator, DropdownMenuSub, DropdownMenuSubContent,
  DropdownMenuSubTrigger, DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import ProjectIcon from '@/components/ProjectIcon.vue'
import type { NoteVisibility } from '@/lib/types'
import { editableProjects, isEmployee, project } from '@/stores/workspace'

/**
 * Who can see a note: Private (only me, the default) · Workspace (all admins and members) ·
 * a Project (team members with access to it; Clients never see notes). Projects I can edit are offered (server rule);
 * picking the current project again unshares the note (private).
 */
const props = defineProps<{ visibility: NoteVisibility; projectId: number | null; disabled?: boolean }>()
const emit = defineEmits<{ change: [value: { visibility: NoteVisibility; project_id: number | null }] }>()

const current = computed(() => {
  if (props.visibility === 'workspace') return { icon: Users, label: 'Workspace' }
  if (props.visibility === 'project') return { icon: FolderKanban, label: project(props.projectId)?.name ?? 'Project' }
  return { icon: Lock, label: 'Private' }
})
function pick(visibility: NoteVisibility, projectId: number | null = null) {
  // Picking the project the note is already shared with unshares it (back to private).
  if (visibility === 'project' && props.visibility === 'project' && projectId === props.projectId) return emit('change', { visibility: 'private', project_id: null })
  if (visibility === props.visibility && projectId === (visibility === 'project' ? props.projectId : null)) return
  emit('change', { visibility, project_id: projectId })
}
</script>

<template>
  <DropdownMenu>
    <DropdownMenuTrigger as-child :disabled="disabled">
      <button class="chip max-w-[11rem]" :title="disabled ? `Shared: ${current.label} (only the author can change this)` : `Visibility: ${current.label}`" :disabled="disabled">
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
      <template v-if="editableProjects.length">
        <DropdownMenuSeparator />
        <DropdownMenuSub>
          <DropdownMenuSubTrigger class="h-auto items-start gap-2 py-1.5 text-[13px]">
            <FolderKanban class="mt-0.5 size-3.5 text-muted-foreground" />
            <span class="flex-1"><span class="block">Project</span><span class="block text-xs text-muted-foreground">Team members with access to it</span></span>
            <Check v-if="visibility === 'project'" class="mt-0.5 size-3.5" />
          </DropdownMenuSubTrigger>
          <DropdownMenuSubContent class="max-h-72 w-56 overflow-y-auto">
            <DropdownMenuItem v-for="p in editableProjects" :key="p.id" class="h-7 text-[13px]"
              :title="visibility === 'project' && projectId === p.id ? 'Click again to stop sharing (makes the note private)' : undefined" @select="pick('project', p.id)">
              <ProjectIcon :project="p" :size="14" /><span class="flex-1 truncate">{{ p.name }}</span>
              <Check v-if="visibility === 'project' && projectId === p.id" class="size-3.5" />
            </DropdownMenuItem>
          </DropdownMenuSubContent>
        </DropdownMenuSub>
      </template>
    </DropdownMenuContent>
  </DropdownMenu>
</template>
