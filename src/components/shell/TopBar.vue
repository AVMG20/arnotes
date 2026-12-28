<script setup lang="ts">
import { computed } from 'vue'
import {
  Bell, CalendarDays, ChevronRight, UserRound, Columns3, GanttChart, Home, IterationCw, List, NotebookPen, PanelLeftOpen, Plus, Search, Settings, Settings2, Sheet, ShieldCheck, Users,
} from '@lucide/vue'
import { Button } from '@/components/ui/button'
import ProjectIcon from '@/components/ProjectIcon.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import FilterMenu from '@/components/views/FilterMenu.vue'
import FilterSearchInput from '@/components/views/FilterSearchInput.vue'
import DisplayMenu from '@/components/views/DisplayMenu.vue'
import SavedViewsMenu from '@/components/views/SavedViewsMenu.vue'
import CyclesTopBar from '@/components/cycles/CyclesTopBar.vue'
import NewTaskButton from '@/components/shell/NewTaskButton.vue'
import { todayISO } from '@/lib/meta'
import { keepList } from '@/lib/taskSync'
import type { Member, ViewKind } from '@/lib/types'
import { cn } from '@/lib/utils'
import { activeProject, allMembers, canEdit, cyclesEnabled, data, navigate, newTask, openProject, route } from '@/stores/workspace'
import { onlineIds } from '@/stores/realtime'

defineProps<{ collapsed: boolean }>()
const emit = defineEmits<{ expand: [] }>()

const views: { id: ViewKind; label: string; icon: typeof List; key: string }[] = [
  { id: 'list', label: 'List', icon: List, key: '1' },
  { id: 'board', label: 'Board', icon: Columns3, key: '2' },
  { id: 'table', label: 'Table', icon: Sheet, key: '3' },
  { id: 'calendar', label: 'Calendar', icon: CalendarDays, key: '4' },
  { id: 'timeline', label: 'Timeline', icon: GanttChart, key: '5' },
]
const pageMeta = computed(() => ({
  home: { icon: Home, label: 'Home' },
  members: { icon: Users, label: 'Members' },
  settings: { icon: Settings, label: 'Settings' },
  inbox: { icon: Bell, label: 'Inbox' },
  profile: { icon: UserRound, label: 'Profile' },
  admin: { icon: ShieldCheck, label: 'Admin' },
  notes: { icon: NotebookPen, label: 'Notes' },
}[route.value.name as 'home']))
/** Home shows the date next to its title (no page header). */
const today = computed(() => new Intl.DateTimeFormat('en', { weekday: 'long', month: 'long', day: 'numeric' }).format(new Date(`${todayISO()}T12:00:00`)))
// People actually working in this project: online first, then busiest first.
const projectPeople = computed<Member[]>(old => {
  const counts = new Map<number, number>()
  for (const t of data.value.tasks) if (t.project_id === activeProject.value?.id && t.assignee_id) counts.set(t.assignee_id, (counts.get(t.assignee_id) ?? 0) + 1)
  const online = (id: number) => (onlineIds.value.has(id) ? 1 : 0)
  return keepList(old, allMembers.value.filter(m => counts.has(m.id)).sort((a, b) => online(b.id) - online(a.id) || counts.get(b.id)! - counts.get(a.id)!))
})
</script>

<template>
  <header class="flex h-11 min-w-0 shrink-0 items-center gap-2 border-b px-2 sm:px-3">
    <button v-if="collapsed" class="grid size-7 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground" title="Expand sidebar  [" @click="emit('expand')">
      <PanelLeftOpen class="size-4" />
    </button>

    <!-- Project: name › view switcher -->
    <template v-if="route.name === 'project' && activeProject">
      <button class="flex min-w-0 shrink items-center gap-2 rounded-md px-1.5 py-1 hover:bg-accent max-sm:max-w-[7rem]" :title="activeProject.description || activeProject.name"
        @click="canEdit && navigate({ name: 'project-settings', projectId: activeProject.id })">
        <ProjectIcon :project="activeProject" :size="18" />
        <span class="truncate text-[13px] font-semibold">{{ activeProject.name }}</span>
      </button>
      <ChevronRight class="size-3.5 shrink-0 text-faint max-sm:hidden" />
      <nav class="flex shrink-0 items-center rounded-lg bg-muted p-0.5" aria-label="Views">
        <button v-for="v in views" :key="v.id" :title="`${v.label}  ${v.key}`"
          :class="cn('flex h-6 items-center gap-1.5 rounded-md px-2 text-xs font-medium text-muted-foreground transition-colors hover:text-foreground',
            route.view === v.id && 'bg-background text-foreground shadow-sm')"
          @click="openProject(activeProject.id, v.id)">
          <component :is="v.icon" class="size-3.5" /><span class="hidden lg:inline">{{ v.label }}</span>
        </button>
        <button v-if="cyclesEnabled" title="Cycles" class="flex h-6 items-center gap-1.5 rounded-md px-2 text-xs font-medium text-muted-foreground transition-colors hover:text-foreground"
          @click="navigate({ name: 'cycles', projectId: activeProject.id })"><IterationCw class="size-3.5" /><span class="hidden lg:inline">Cycles</span></button>
      </nav>
      <div class="flex min-w-0 flex-1 items-center gap-1.5 overflow-x-auto sm:ml-2 [&>*]:shrink-0 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
        <SavedViewsMenu />
        <FilterMenu />
        <DisplayMenu />
      </div>
      <FilterSearchInput class="hidden md:block" input-class="h-7 w-44 rounded-md border bg-transparent pr-2 pl-7 text-xs outline-none transition-[width] placeholder:text-faint focus:w-56 focus:border-ring">
        <Search class="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-faint" />
      </FilterSearchInput>
      <button v-if="projectPeople.length" type="button" class="hidden items-center -space-x-1.5 rounded-full p-0.5 hover:bg-accent xl:flex"
        title="People on this project (faded = offline) · Manage access" aria-label="Manage project access"
        @click="navigate({ name: 'project-settings', projectId: activeProject.id, tab: 'access' })">
        <MemberAvatar v-for="m in projectPeople.slice(0, 4)" :key="m.id" :member="m" :size="22" presence="dim" class="ring-2 ring-background" />
      </button>
      <NewTaskButton v-if="canEdit" :project-id="activeProject.id" />
    </template>

    <template v-else-if="route.name === 'cycles' && activeProject"><CyclesTopBar /></template>

    <!-- Project settings -->
    <template v-else-if="route.name === 'project-settings' && activeProject">
      <button class="flex items-center gap-2 rounded-md px-1.5 py-1 hover:bg-accent" @click="openProject(activeProject.id)">
        <ProjectIcon :project="activeProject" :size="18" /><span class="text-[13px] font-semibold">{{ activeProject.name }}</span>
      </button>
      <ChevronRight class="size-3.5 text-faint" />
      <span class="flex items-center gap-1.5 text-[13px] text-muted-foreground"><Settings2 class="size-3.5" /> Settings</span>
    </template>

    <!-- Workspace pages -->
    <template v-else-if="pageMeta">
      <span class="flex items-center gap-2 px-1.5 text-[13px] font-semibold"><component :is="pageMeta.icon" class="size-4 text-muted-foreground" />{{ pageMeta.label }}</span>
      <span v-if="route.name === 'home'" class="truncate text-xs text-faint">{{ today }}</span>
      <div class="flex-1" />
      <Button v-if="canEdit && !['settings', 'profile', 'notes', 'admin'].includes(route.name)" size="sm" class="h-7 gap-1 px-2.5 text-xs font-semibold" @click="newTask()"><Plus class="size-3.5" /> Task</Button>
    </template>
  </header>
</template>
