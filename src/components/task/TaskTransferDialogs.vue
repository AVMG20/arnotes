<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogTitle } from '@/components/ui/dialog'
import { Command, CommandEmpty, CommandGroup, CommandInput, CommandItem, CommandList } from '@/components/ui/command'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import ProjectIcon from '@/components/ProjectIcon.vue'
import StatusIcon from '@/components/props/StatusIcon.vue'
import { isClosed, taskKey } from '@/lib/meta'
import { nestTargets } from '@/lib/reparent'
import type { Task } from '@/lib/types'
import { data, editableProjects, project, taskById } from '@/stores/workspace'
import { makeSubtask, moveRequest, moveTasks, nestRequest, saveTemplateFromTask, templateRequest } from '@/stores/transfer'

/** "Move to project…" and "Make sub-task of…" pickers (context menu, task panel, bulk bar) and "Save as template" — mounted once in App.vue. */

// ---------- move ----------
const moveOpen = computed({ get: () => moveRequest.value !== null, set: v => { if (!v) moveRequest.value = null } })
const moving = computed(() => (moveRequest.value ?? []).map(id => taskById.value.get(id)).filter(t => !!t))
// Only projects I can edit (server: editor+ on the destination); hide the one everything is already in.
const targets = computed(() => {
  const homes = new Set(moving.value.map(t => t!.project_id))
  return editableProjects.value.filter(p => !(homes.size === 1 && homes.has(p.id)))
})
const hasSubtaskWarning = computed(() => moving.value.some(t => t!.parent_id != null))
async function pick(projectId: number) {
  const ids = moveRequest.value
  moveRequest.value = null
  if (ids) await moveTasks(ids, projectId)
}

// ---------- make sub-task of ----------
const nestOpen = computed({ get: () => nestRequest.value !== null, set: v => { if (!v) nestRequest.value = null } })
const nesting = computed(() => (nestRequest.value != null ? taskById.value.get(nestRequest.value) : undefined))
// Tasks it has a relation with first (the usual "this should have been a sub-task" case), then the rest.
const nestGroups = computed(() => {
  const t = nesting.value
  if (!t) return []
  const linked = new Set((data.value.relations ?? []).flatMap(r => (r.task_id === t.id ? [r.related_id] : r.related_id === t.id ? [r.task_id] : [])))
  const all = nestTargets(taskById.value, t.id).filter(x => !isClosed(x.status) || linked.has(x.id))
  return [
    { label: 'Linked tasks', items: all.filter(x => linked.has(x.id)) },
    { label: linked.size ? 'Other tasks' : '', items: all.filter(x => !linked.has(x.id)) },
  ].filter(g => g.items.length)
})
const keyOf = (t: Task) => taskKey(t, project(t.project_id))
async function pickParent(parentId: number) {
  const id = nestRequest.value
  nestRequest.value = null
  if (id != null) await makeSubtask(id, parentId)
}

// ---------- save as template ----------
const tplOpen = computed({ get: () => templateRequest.value !== null, set: v => { if (!v) templateRequest.value = null } })
const tplName = ref('')
const withSubtasks = ref(true)
const busy = ref(false)
const source = computed(() => (templateRequest.value != null ? taskById.value.get(templateRequest.value) : undefined))
const subCount = computed(() => (source.value ? [...taskById.value.values()].filter(t => t.parent_id === source.value!.id).length : 0))
watch(templateRequest, id => { if (id != null) { tplName.value = source.value?.title.slice(0, 80) ?? ''; withSubtasks.value = true } })
async function saveTemplate() {
  const id = templateRequest.value
  if (id == null || !tplName.value.trim() || busy.value) return
  busy.value = true
  const t = await saveTemplateFromTask(id, tplName.value.trim(), withSubtasks.value)
  busy.value = false
  if (t) templateRequest.value = null
}
</script>

<template>
  <Dialog v-model:open="moveOpen">
    <DialogContent class="top-[18%] max-w-[440px] translate-y-0 gap-0 overflow-hidden p-0 shadow-pop sm:max-w-[440px]" :show-close-button="false">
      <DialogTitle class="sr-only">Move to project</DialogTitle>
      <DialogDescription class="sr-only">Choose the project to move the selected task{{ moving.length === 1 ? '' : 's' }} to.</DialogDescription>
      <Command>
        <CommandInput :placeholder="moving.length > 1 ? `Move ${moving.length} tasks to…` : 'Move to project…'" class="text-[13px]" />
        <CommandList class="max-h-72 p-1.5">
          <CommandEmpty class="py-6 text-center text-xs text-muted-foreground">No project you can edit matches</CommandEmpty>
          <CommandGroup class="p-0">
          <CommandItem v-for="p in targets" :key="p.id" :value="`${p.name} ${p.identifier}`" class="h-8 gap-2 text-[13px]" @select="pick(p.id)">
            <ProjectIcon :project="p" :size="16" />
            <span class="flex-1 truncate">{{ p.name }}</span>
            <span class="task-key">{{ p.identifier }}</span>
          </CommandItem>
          </CommandGroup>
        </CommandList>
      </Command>
      <p class="border-t px-3 py-2 text-[11px] leading-snug text-faint">
        Sub-tasks move with their task. Status follows the destination's state of the same category; properties are matched by name; labels and attachments stay.
        <template v-if="hasSubtaskWarning"> A sub-task moved on its own is detached from its parent.</template>
      </p>
    </DialogContent>
  </Dialog>

  <Dialog v-model:open="nestOpen">
    <DialogContent class="top-[18%] max-w-[520px] translate-y-0 gap-0 overflow-hidden p-0 shadow-pop sm:max-w-[520px]" :show-close-button="false">
      <DialogTitle class="sr-only">Make sub-task of</DialogTitle>
      <DialogDescription class="sr-only">Choose the task this one becomes a sub-task of.</DialogDescription>
      <Command>
        <CommandInput :placeholder="nesting ? `Make ${keyOf(nesting)} a sub-task of…` : 'Make sub-task of…'" class="text-[13px]" />
        <CommandList class="max-h-80 p-1.5">
          <CommandEmpty class="py-6 text-center text-xs text-muted-foreground">No matching task in this project</CommandEmpty>
          <CommandGroup v-for="g in nestGroups" :key="g.label" :heading="g.label || undefined" class="p-0">
            <CommandItem v-for="t in g.items" :key="t.id" :value="`${keyOf(t)} ${t.title}`" class="h-8 gap-2 text-[13px]" @select="pickParent(t.id)">
              <StatusIcon :status="t.status" :state-id="t.state_id" />
              <span class="task-key shrink-0">{{ keyOf(t) }}</span>
              <span class="flex-1 truncate" :class="isClosed(t.status) && 'text-muted-foreground line-through'">{{ t.title }}</span>
            </CommandItem>
          </CommandGroup>
        </CommandList>
      </Command>
      <p class="border-t px-3 py-2 text-[11px] leading-snug text-faint">
        Lists open tasks of the same project. It keeps its status, assignee and dates, and its own sub-tasks come along. A relation between the two is replaced by the sub-task link.
      </p>
    </DialogContent>
  </Dialog>

  <Dialog v-model:open="tplOpen">
    <DialogContent class="max-w-sm gap-3">
      <DialogTitle>Save as template</DialogTitle>
      <DialogDescription>New tasks from this template start with this task's content: description, priority, labels and properties.</DialogDescription>
      <form class="space-y-3" @submit.prevent="saveTemplate">
        <Input v-model="tplName" maxlength="80" placeholder="Template name" autofocus />
        <label v-if="subCount" class="flex items-center justify-between gap-2 text-xs text-muted-foreground">
          Include {{ subCount }} sub-task{{ subCount === 1 ? '' : 's' }}
          <Switch v-model="withSubtasks" />
        </label>
      </form>
      <DialogFooter>
        <Button variant="ghost" size="sm" @click="tplOpen = false">Cancel</Button>
        <Button size="sm" :disabled="!tplName.trim() || busy" @click="saveTemplate">Save template</Button>
      </DialogFooter>
    </DialogContent>
  </Dialog>
</template>
