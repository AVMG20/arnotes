<script setup lang="ts">
import { computed } from 'vue'
import { ChevronRight, IterationCw, Plus } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import ProjectIcon from '@/components/ProjectIcon.vue'
import FilterMenu from '@/components/views/FilterMenu.vue'
import DisplayMenu from '@/components/views/DisplayMenu.vue'
import FilterSearchInput from '@/components/views/FilterSearchInput.vue'
import { activeProject, canEditProject, navigate, openProject, route } from '@/stores/workspace'
import { cycleById, cycleEditor } from '@/stores/cycles'
import CycleMenu from './CycleMenu.vue'

/** TopBar content on the Cycles routes: Project › Cycles (› cycle) + filters on a cycle + "New cycle". */
const project = computed(() => activeProject.value!)
const cycle = computed(() => {
  const id = route.value.name === 'cycles' ? route.value.cycleId : undefined
  return id != null ? cycleById.value.get(id) ?? null : null
})
</script>

<template>
  <button class="flex min-w-0 items-center gap-2 rounded-md px-1.5 py-1 hover:bg-accent" @click="openProject(project.id)">
    <ProjectIcon :project="project" :size="18" /><span class="truncate text-[13px] font-semibold">{{ project.name }}</span>
  </button>
  <ChevronRight class="size-3.5 shrink-0 text-faint" />
  <button class="flex items-center gap-1.5 rounded-md px-1.5 py-1 text-[13px] hover:bg-accent" :class="cycle ? 'text-muted-foreground' : 'font-semibold'" @click="navigate({ name: 'cycles', projectId: project.id })">
    <IterationCw class="size-3.5" /> Cycles
  </button>
  <template v-if="cycle">
    <ChevronRight class="size-3.5 shrink-0 text-faint" />
    <span class="truncate text-[13px] font-semibold">{{ cycle.name }}</span>
    <CycleMenu :cycle="cycle" />
    <div class="ml-2 flex min-w-0 flex-1 items-center gap-1.5 overflow-hidden">
      <FilterMenu />
      <DisplayMenu />
    </div>
    <FilterSearchInput class="hidden md:block" input-class="h-7 w-44 rounded-md border bg-transparent px-2 text-xs outline-none placeholder:text-faint focus:border-ring" />
  </template>
  <div v-else class="flex-1" />
  <Button v-if="canEditProject(project.id)" size="sm" class="h-7 gap-1 px-2.5 text-xs font-semibold" @click="cycleEditor = { projectId: project.id, cycle: null }">
    <Plus class="size-3.5" /> Cycle
  </Button>
</template>
