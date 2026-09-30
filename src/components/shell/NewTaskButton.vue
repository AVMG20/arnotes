<script setup lang="ts">
import { watch } from 'vue'
import { ChevronDown, LayoutTemplate, Plus } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuLabel, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { newTask } from '@/stores/workspace'
import { loadTemplates, templatesFor, useTemplate } from '@/stores/transfer'

/** Top bar "+ Task": click = quick create; the chevron lists the project's task templates ("New task from template"). */
const props = defineProps<{ projectId: number }>()
watch(() => props.projectId, id => loadTemplates(id), { immediate: true })
</script>

<template>
  <div class="flex shrink-0 items-center">
    <Button size="sm" class="h-7 gap-1 px-2.5 text-xs font-semibold max-sm:w-7 max-sm:px-0" :class="templatesFor(projectId).length > 0 && 'rounded-r-none'" aria-label="New task" @click="newTask()"><Plus class="size-3.5" /><span class="max-sm:hidden">Task</span></Button>
    <DropdownMenu v-if="templatesFor(projectId).length">
      <DropdownMenuTrigger as-child>
        <Button size="sm" class="h-7 rounded-l-none border-l border-primary-foreground/25 px-1.5" title="New task from template" aria-label="New task from template"><ChevronDown class="size-3.5" /></Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" class="w-56">
        <DropdownMenuLabel class="text-[11px] font-medium text-faint">New task from template</DropdownMenuLabel>
        <DropdownMenuItem v-for="t in templatesFor(projectId)" :key="t.id" @select="useTemplate(t)">
          <LayoutTemplate class="size-3.5" /> <span class="truncate">{{ t.name }}</span>
          <span v-if="t.payload.subtasks?.length" class="ml-auto text-[11px] text-faint">+{{ t.payload.subtasks.length }}</span>
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuItem @select="newTask()"><Plus class="size-3.5" /> Blank task</DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  </div>
</template>
