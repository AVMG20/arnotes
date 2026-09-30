<script setup lang="ts">
// Sidebar project lists: "Favorites" (hidden when empty) above "Projects". Per-user order and
// favourites (server project_prefs.rs). Rows are dragged with native HTML5 drag: inside a list to
// reorder, between the lists to (un)favourite at the drop position. The star on a row toggles it.
import { computed, ref } from 'vue'
import { Lock, Plus, Settings2, Star } from '@lucide/vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import { moveProject, type SidebarList } from '@/lib/sidebarOrder'
import { isClosed } from '@/lib/meta'
import { cn } from '@/lib/utils'
import {
  canEdit, data, isEmployee, navigate, openProject, projectById, projectRestricted, route, setSidebarLayout, sidebarProjects, toggleFavoriteProject,
} from '@/stores/workspace'

defineEmits<{ 'new-project': [] }>()

const lists = computed(() => ({
  favorites: sidebarProjects.value.favorites.flatMap(id => projectById.value.get(id) ?? []),
  others: sidebarProjects.value.others.flatMap(id => projectById.value.get(id) ?? []),
}))
const openCounts = computed(() => {
  const counts = new Map<number, number>()
  for (const t of data.value.tasks) if (t.parent_id === null && !isClosed(t.status)) counts.set(t.project_id, (counts.get(t.project_id) ?? 0) + 1)
  return counts
})
const isProject = (id: number) => 'projectId' in route.value && route.value.projectId === id

const navItem = 'group flex h-8 w-full items-center gap-2.5 rounded-md px-2 text-[13px] text-muted-foreground transition-colors hover:bg-sidebar-accent hover:text-foreground'
const navActive = 'bg-sidebar-accent text-foreground font-medium'

// ---- drag and drop ----
const dragId = ref<number | null>(null)
/** Where the dragged row would land: in `list`, in front of `beforeId` (null = at the end). */
const hint = ref<{ list: SidebarList; beforeId: number | null } | null>(null)

let starting: number | null = null
/** The row being dragged, also in the moment before `dragId` is set (a quick drag can dragover/drop then). */
const dragged = () => dragId.value ?? starting
function onDragStart(e: DragEvent, id: number) {
  if (e.dataTransfer) { e.dataTransfer.effectAllowed = 'move'; e.dataTransfer.setData('text/plain', String(id)) }
  // Not in this event: changing the layout (the Favorites drop zone appears) while the browser is still
  // starting the drag can cancel it.
  starting = id
  setTimeout(() => { if (starting === id) dragId.value = id }, 0)
}
function onRowDragOver(e: DragEvent, list: SidebarList, id: number) {
  if (dragged() == null) return
  e.preventDefault()
  e.stopPropagation()
  const rows = sidebarProjects.value[list]
  const rect = (e.currentTarget as HTMLElement).getBoundingClientRect()
  hint.value = { list, beforeId: e.clientY - rect.top < rect.height / 2 ? id : (rows[rows.indexOf(id) + 1] ?? null) }
}
/** Over a list's gaps / its empty drop zone: the end of that list. */
function onListDragOver(e: DragEvent, list: SidebarList) {
  if (dragged() == null) return
  e.preventDefault()
  hint.value = { list, beforeId: null }
}
function onDrop() {
  const id = dragged()
  const target = hint.value
  end()
  if (id == null || !target) return
  setSidebarLayout(moveProject(sidebarProjects.value, id, target.list, target.beforeId))
}
function end() { starting = null; dragId.value = null; hint.value = null }
const lineAbove = (list: SidebarList, id: number) => hint.value?.list === list && hint.value.beforeId === id && dragId.value !== id
const lineBelow = (list: SidebarList, id: number) => hint.value?.list === list && hint.value.beforeId === null && sidebarProjects.value[list].at(-1) === id && dragId.value !== id
</script>

<template>
  <!-- Favorites: only when there are some (or while dragging, so a project can be dropped in) -->
  <div v-if="lists.favorites.length || dragId != null" @dragover="onListDragOver($event, 'favorites')" @drop.prevent="onDrop">
    <div class="flex h-7 items-center px-2"><span class="section-label">Favorites</span></div>
    <div class="space-y-px">
      <template v-for="p in lists.favorites" :key="p.id">
        <div :class="cn('group/p relative', dragId === p.id && 'opacity-40')" draggable="true" data-sidebar-project
          @dragstart="onDragStart($event, p.id)" @dragend="end" @dragover="onRowDragOver($event, 'favorites', p.id)">
          <div v-if="lineAbove('favorites', p.id)" class="pointer-events-none absolute inset-x-1 -top-px z-10 h-0.5 rounded bg-primary" />
          <div v-if="lineBelow('favorites', p.id)" class="pointer-events-none absolute inset-x-1 -bottom-px z-10 h-0.5 rounded bg-primary" />
          <button :class="cn(navItem, canEdit ? 'group-hover/p:pr-14 group-focus-within/p:pr-14' : 'group-hover/p:pr-8 group-focus-within/p:pr-8', isProject(p.id) && navActive)" @click="openProject(p.id)">
            <ProjectIcon :project="p" :size="18" />
            <span class="truncate">{{ p.name }}</span>
            <Lock v-if="projectRestricted(p.id)" class="size-3 shrink-0 text-faint" title="Only people with access can see this project" />
            <span class="ml-auto text-[11px] tabular-nums text-faint group-hover/p:opacity-0 group-focus-within/p:opacity-0">{{ openCounts.get(p.id) || '' }}</span>
          </button>
          <button :class="cn('absolute top-1 grid size-6 place-items-center rounded text-primary opacity-0 group-hover/p:opacity-100 focus-visible:opacity-100 hover:bg-background', canEdit ? 'right-7' : 'right-1')"
            title="Remove from favorites" @click="toggleFavoriteProject(p.id)"><Star class="size-3.5 fill-current" /></button>
          <button v-if="canEdit" class="absolute top-1 right-1 grid size-6 place-items-center rounded text-faint opacity-0 group-hover/p:opacity-100 focus-visible:opacity-100 hover:bg-background hover:text-foreground"
            title="Project settings" @click="navigate({ name: 'project-settings', projectId: p.id })"><Settings2 class="size-3.5" /></button>
        </div>
      </template>
      <div v-if="!lists.favorites.length" :class="cn('flex h-8 items-center justify-center rounded-md border border-dashed text-[12px] text-faint', hint?.list === 'favorites' && 'border-primary text-foreground')">Drop here to favorite</div>
    </div>
  </div>

  <div @dragover="onListDragOver($event, 'others')" @drop.prevent="onDrop">
    <div class="flex h-7 items-center justify-between px-2">
      <span class="section-label">Projects</span>
      <button v-if="isEmployee" class="grid size-5 place-items-center rounded text-faint hover:bg-sidebar-accent hover:text-foreground" title="New project" @click="$emit('new-project')"><Plus class="size-3.5" /></button>
    </div>
    <div class="space-y-px">
      <template v-for="p in lists.others" :key="p.id">
        <div :class="cn('group/p relative', dragId === p.id && 'opacity-40')" draggable="true" data-sidebar-project
          @dragstart="onDragStart($event, p.id)" @dragend="end" @dragover="onRowDragOver($event, 'others', p.id)">
          <div v-if="lineAbove('others', p.id)" class="pointer-events-none absolute inset-x-1 -top-px z-10 h-0.5 rounded bg-primary" />
          <div v-if="lineBelow('others', p.id)" class="pointer-events-none absolute inset-x-1 -bottom-px z-10 h-0.5 rounded bg-primary" />
          <button :class="cn(navItem, canEdit ? 'group-hover/p:pr-14 group-focus-within/p:pr-14' : 'group-hover/p:pr-8 group-focus-within/p:pr-8', isProject(p.id) && navActive)" @click="openProject(p.id)">
            <ProjectIcon :project="p" :size="18" />
            <span class="truncate">{{ p.name }}</span>
            <Lock v-if="projectRestricted(p.id)" class="size-3 shrink-0 text-faint" title="Only people with access can see this project" />
            <span class="ml-auto text-[11px] tabular-nums text-faint group-hover/p:opacity-0 group-focus-within/p:opacity-0">{{ openCounts.get(p.id) || '' }}</span>
          </button>
          <button :class="cn('absolute top-1 grid size-6 place-items-center rounded text-faint opacity-0 group-hover/p:opacity-100 focus-visible:opacity-100 hover:bg-background hover:text-foreground', canEdit ? 'right-7' : 'right-1')"
            title="Add to favorites" @click="toggleFavoriteProject(p.id)"><Star class="size-3.5" /></button>
          <button v-if="canEdit" class="absolute top-1 right-1 grid size-6 place-items-center rounded text-faint opacity-0 group-hover/p:opacity-100 focus-visible:opacity-100 hover:bg-background hover:text-foreground"
            title="Project settings" @click="navigate({ name: 'project-settings', projectId: p.id })"><Settings2 class="size-3.5" /></button>
        </div>
      </template>
      <button v-if="!data.projects.length && isEmployee" :class="navItem" @click="$emit('new-project')"><Plus class="size-4" /> Create your first project</button>
    </div>
  </div>
</template>
