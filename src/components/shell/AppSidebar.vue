<script setup lang="ts">
import { computed, ref } from 'vue'
import {
  Bell, Check, ChevronsUpDown, Home, ListTodo, Lock, NotebookPen, UserRound, LogOut, Moon, PanelLeftClose, Plus, Search, Settings, Settings2, SquarePen, Sun, Users,
} from '@lucide/vue'
import {
  DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuLabel, DropdownMenuSeparator, DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import ProjectIcon from '@/components/ProjectIcon.vue'
import ProjectDialog from '@/components/ProjectDialog.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import { isClosed } from '@/lib/meta'
import { unreadCount } from '@/stores/inbox'
import { cn } from '@/lib/utils'
import {
  canEdit, commandOpen, connected, isEmployee, projectRestricted, createGroup, dark, data, groups, isAdmin, me, navigate, newTask, openProject, route, signOut, switchGroup,
} from '@/stores/workspace'

const emit = defineEmits<{ collapse: [] }>()
const projectDialog = ref(false)
const groupDialog = ref(false)
const groupName = ref('')
const myOpen = computed(() => data.value.tasks.filter(t => t.assignee_id === me.value?.id && !isClosed(t.status)).length)
const inboxBadge = computed(() => unreadCount.value || 0)
const openCount = (projectId: number) => data.value.tasks.filter(t => t.project_id === projectId && t.parent_id === null && !isClosed(t.status)).length
const isActive = (name: string) => route.value.name === name
const isProject = (id: number) => 'projectId' in route.value && route.value.projectId === id

async function submitGroup() {
  if (!groupName.value.trim()) return
  await createGroup(groupName.value.trim())
  groupDialog.value = false; groupName.value = ''
  navigate({ name: 'home' })
}
const navItem = 'group flex h-8 w-full items-center gap-2.5 rounded-md px-2 text-[13px] text-muted-foreground transition-colors hover:bg-sidebar-accent hover:text-foreground'
const navActive = 'bg-sidebar-accent text-foreground font-medium'
</script>

<template>
  <aside class="flex h-full w-full flex-col bg-sidebar">
    <!-- Workspace switcher -->
    <div class="flex h-12 items-center gap-1 px-2">
      <DropdownMenu>
        <DropdownMenuTrigger as-child>
          <button class="flex min-w-0 flex-1 items-center gap-2 rounded-md px-1.5 py-1 hover:bg-sidebar-accent">
            <span class="grid size-6 shrink-0 place-items-center rounded-md bg-foreground text-[11px] font-bold text-background">{{ data.group.name.slice(0, 1).toUpperCase() }}</span>
            <span class="truncate text-[13px] font-semibold">{{ data.group.name }}</span>
            <ChevronsUpDown class="ml-auto size-3.5 shrink-0 text-faint" />
          </button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start" class="w-64">
          <DropdownMenuLabel class="text-xs font-normal text-muted-foreground">{{ me?.email }}</DropdownMenuLabel>
          <DropdownMenuItem v-for="g in groups" :key="g.id" @select="g.id !== data.group.id && switchGroup(g.id)">
            <span class="grid size-5 place-items-center rounded bg-foreground text-[10px] font-bold text-background">{{ g.name.slice(0, 1).toUpperCase() }}</span>
            <span class="flex-1 truncate">{{ g.name }}</span>
            <Check v-if="g.id === data.group.id" class="size-4" />
          </DropdownMenuItem>
          <DropdownMenuItem @select="groupDialog = true"><Plus /> Create workspace</DropdownMenuItem>
          <DropdownMenuSeparator />
          <DropdownMenuItem @select="navigate({ name: 'profile' })"><UserRound /> Profile & status</DropdownMenuItem>
          <DropdownMenuItem @select="navigate({ name: 'settings' })"><Settings /> Workspace settings</DropdownMenuItem>
          <DropdownMenuItem v-if="isAdmin" @select="navigate({ name: 'members' })"><Users /> Invite & manage members</DropdownMenuItem>
          <DropdownMenuSeparator />
          <DropdownMenuItem @select="signOut"><LogOut /> Sign out</DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      <button class="grid size-7 shrink-0 place-items-center rounded-md text-faint hover:bg-sidebar-accent hover:text-foreground" title="Collapse sidebar  [" @click="emit('collapse')">
        <PanelLeftClose class="size-4" />
      </button>
    </div>

    <!-- Primary actions -->
    <div class="flex gap-1.5 px-3 pb-3">
      <button v-if="isEmployee" class="flex h-8 flex-1 items-center gap-2 rounded-md border bg-background px-2.5 text-[13px] font-medium shadow-xs hover:bg-accent" @click="newTask()">
        <SquarePen class="size-4 text-primary" /> New task <span class="kbd ml-auto">C</span>
      </button>
      <button :class="cn('grid h-8 place-items-center rounded-md border bg-background shadow-xs hover:bg-accent', isEmployee ? 'w-8' : 'flex-1')" title="Search  Ctrl K" @click="commandOpen = true">
        <Search class="size-4" />
      </button>
    </div>

    <nav class="flex-1 space-y-5 overflow-y-auto px-2 pb-4">
      <div class="space-y-px">
        <button :class="cn(navItem, isActive('home') && navActive)" @click="navigate({ name: 'home' })"><Home class="size-4" /> Home</button>
        <button :class="cn(navItem, isActive('inbox') && navActive)" title="Inbox  G I" @click="navigate({ name: 'inbox' })">
          <Bell class="size-4" /> Inbox
          <span v-if="inboxBadge" class="ml-auto rounded bg-primary px-1.5 text-[11px] font-semibold tabular-nums text-primary-foreground">{{ inboxBadge > 99 ? '99+' : inboxBadge }}</span>
        </button>
        <button :class="cn(navItem, isActive('my-tasks') && navActive)" :title="`My tasks  G M · ${myOpen} open assigned to you`" @click="navigate({ name: 'my-tasks' })">
          <ListTodo class="size-4" /> My tasks
          <span v-if="myOpen" class="ml-auto text-[11px] tabular-nums text-faint">{{ myOpen }}</span>
        </button>
        <button v-if="isEmployee" :class="cn(navItem, isActive('notes') && navActive)" title="Notes  G N" @click="navigate({ name: 'notes' })"><NotebookPen class="size-4" /> Notes</button>
        <button :class="cn(navItem, isActive('members') && navActive)" @click="navigate({ name: 'members' })"><Users class="size-4" /> Members</button>
        <button :class="cn(navItem, isActive('settings') && navActive)" @click="navigate({ name: 'settings' })"><Settings class="size-4" /> Settings</button>
      </div>

      <div>
        <div class="group/h flex h-7 items-center justify-between px-2">
          <span class="section-label">Projects</span>
          <button v-if="isEmployee" class="grid size-5 place-items-center rounded text-faint hover:bg-sidebar-accent hover:text-foreground" title="New project" @click="projectDialog = true"><Plus class="size-3.5" /></button>
        </div>
        <div class="space-y-px">
          <div v-for="p in data.projects" :key="p.id" class="group/p relative">
            <button :class="cn(navItem, 'pr-8', isProject(p.id) && navActive)" @click="openProject(p.id)">
              <ProjectIcon :project="p" :size="18" />
              <span class="truncate">{{ p.name }}</span>
              <Lock v-if="projectRestricted(p.id)" class="size-3 shrink-0 text-faint" title="Only people with access can see this project" />
              <span class="ml-auto text-[11px] tabular-nums text-faint group-hover/p:opacity-0">{{ openCount(p.id) || '' }}</span>
            </button>
            <button v-if="canEdit" class="absolute top-1 right-1 grid size-6 place-items-center rounded text-faint opacity-0 group-hover/p:opacity-100 hover:bg-background hover:text-foreground"
              title="Project settings" @click="navigate({ name: 'project-settings', projectId: p.id })"><Settings2 class="size-3.5" /></button>
          </div>
          <button v-if="!data.projects.length && isEmployee" :class="navItem" @click="projectDialog = true"><Plus class="size-4" /> Create your first project</button>
        </div>
      </div>
    </nav>

    <!-- Me -->
    <div class="flex items-center gap-2 border-t px-3 py-2.5">
      <!-- Avatar + name + status: one target for Profile & status -->
      <button type="button" class="-my-1 -ml-1 flex min-w-0 flex-1 items-center gap-2 rounded-md px-1 py-1 text-left hover:bg-sidebar-accent" title="Profile & status" @click="navigate({ name: 'profile' })">
        <MemberAvatar :member="me" :size="24" show-status />
        <span class="min-w-0 flex-1 leading-tight">
          <span class="block truncate text-[13px] font-medium">{{ me?.name }}</span>
          <span class="flex items-center gap-1.5 text-[11px] text-faint">
            <span :class="cn('size-1.5 rounded-full', connected ? 'bg-emerald-500' : 'bg-amber-500 animate-pulse')" />
            {{ connected ? 'Live' : 'Connecting' }} · {{ data.group.role }}
          </span>
        </span>
      </button>
      <button class="grid size-7 place-items-center rounded-md text-faint hover:bg-sidebar-accent hover:text-foreground" :title="dark ? 'Light mode' : 'Dark mode'" @click="dark = !dark">
        <Sun v-if="dark" class="size-4" /><Moon v-else class="size-4" />
      </button>
    </div>

    <ProjectDialog v-model:open="projectDialog" />
    <Dialog v-model:open="groupDialog">
      <DialogContent class="max-w-sm">
        <DialogTitle>New workspace</DialogTitle>
        <DialogDescription class="sr-only">Create a separate workspace with its own projects and members.</DialogDescription>
        <form class="space-y-3" @submit.prevent="submitGroup">
          <Input v-model="groupName" placeholder="Workspace name" autofocus maxlength="100" />
          <Button type="submit" class="w-full" :disabled="!groupName.trim()">Create</Button>
        </form>
      </DialogContent>
    </Dialog>
  </aside>
</template>
