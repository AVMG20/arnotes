<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ArrowRight, FolderPlus, Home, Inbox, Moon, NotebookPen, Settings, SquarePen, Sun, Users } from '@lucide/vue'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { Command, CommandEmpty, CommandGroup, CommandInput, CommandItem, CommandList, CommandShortcut } from '@/components/ui/command'
import ProjectIcon from '@/components/ProjectIcon.vue'
import ProjectDialog from '@/components/ProjectDialog.vue'
import StatusIcon from '@/components/props/StatusIcon.vue'
import NotesCommandGroup from '@/components/notes/NotesCommandGroup.vue'
import { taskKey } from '@/lib/meta'
import { canEdit, commandOpen, dark, data, navigate, newTask, openProject, peekTaskId, project } from '@/stores/workspace'

const query = ref('')
const projectDialog = ref(false)
watch(commandOpen, v => { if (v) query.value = '' })
// Tasks are only listed once the user types, keeping the palette snappy on big workspaces.
const tasks = computed(() => {
  const q = query.value.trim().toLowerCase()
  if (!q) return []
  return data.value.tasks
    .filter(t => `${taskKey(t, project(t.project_id))} ${t.title}`.toLowerCase().includes(q))
    .slice(0, 12)
})
function run(action: () => void) { commandOpen.value = false; action() }
</script>

<template>
  <Dialog v-model:open="commandOpen">
    <DialogContent class="top-[15%] max-w-[600px] translate-y-0 overflow-hidden p-0 shadow-pop sm:max-w-[600px]" :show-close-button="false">
      <DialogTitle class="sr-only">Command menu</DialogTitle>
      <DialogDescription class="sr-only">Search tasks, jump to projects or run an action.</DialogDescription>
      <Command class="[&_[data-slot=command-input-wrapper]]:h-12">
        <CommandInput placeholder="Search tasks, notes, projects, actions…" class="text-sm" @update:model-value="query = String($event ?? '')" />
        <CommandList class="max-h-[400px] p-1.5">
          <CommandEmpty class="py-8 text-center text-sm text-muted-foreground">No results</CommandEmpty>
          <CommandGroup v-if="tasks.length" heading="Tasks">
            <CommandItem v-for="t in tasks" :key="t.id" :value="`task-${t.id} ${taskKey(t, project(t.project_id))} ${t.title}`" class="h-9" @select="run(() => (peekTaskId = t.id))">
              <StatusIcon :status="t.status" :state-id="t.state_id" />
              <span class="task-key w-16">{{ taskKey(t, project(t.project_id)) }}</span>
              <span class="flex-1 truncate">{{ t.title }}</span>
              <ArrowRight class="size-3.5 opacity-40" />
            </CommandItem>
          </CommandGroup>
          <NotesCommandGroup :query="query" @run="run" />
          <CommandGroup heading="Actions">
            <CommandItem v-if="canEdit" value="new task create" class="h-9" @select="run(() => newTask())"><SquarePen /> Create task <CommandShortcut>C</CommandShortcut></CommandItem>
            <CommandItem v-if="canEdit" value="new project create" class="h-9" @select="run(() => (projectDialog = true))"><FolderPlus /> Create project</CommandItem>
            <CommandItem value="toggle theme dark light appearance" class="h-9" @select="run(() => (dark = !dark))"><Sun v-if="dark" /><Moon v-else /> Switch to {{ dark ? 'light' : 'dark' }} theme</CommandItem>
          </CommandGroup>
          <CommandGroup heading="Go to">
            <CommandItem value="go home" class="h-9" @select="run(() => navigate({ name: 'home' }))"><Home /> Home <CommandShortcut>G H</CommandShortcut></CommandItem>
            <CommandItem value="go my tasks inbox" class="h-9" @select="run(() => navigate({ name: 'my-tasks' }))"><Inbox /> My tasks <CommandShortcut>G M</CommandShortcut></CommandItem>
            <CommandItem value="go notes knowledge base docs" class="h-9" @select="run(() => navigate({ name: 'notes' }))"><NotebookPen /> Notes <CommandShortcut>G N</CommandShortcut></CommandItem>
            <CommandItem value="go members people" class="h-9" @select="run(() => navigate({ name: 'members' }))"><Users /> Members</CommandItem>
            <CommandItem value="go settings labels" class="h-9" @select="run(() => navigate({ name: 'settings' }))"><Settings /> Settings</CommandItem>
            <CommandItem v-for="p in data.projects" :key="p.id" :value="`project ${p.name} ${p.identifier}`" class="h-9" @select="run(() => openProject(p.id))">
              <ProjectIcon :project="p" :size="16" /> {{ p.name }} <span class="task-key ml-auto">{{ p.identifier }}</span>
            </CommandItem>
          </CommandGroup>
        </CommandList>
      </Command>
    </DialogContent>
  </Dialog>
  <ProjectDialog v-model:open="projectDialog" />
</template>
