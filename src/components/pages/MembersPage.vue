<script setup lang="ts">
import { confirmDialog } from '@/lib/confirm'
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { Bot, Check, Copy, Link2, MoreHorizontal, UserPlus, X } from '@lucide/vue'
import { toast } from 'vue-sonner'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogTitle } from '@/components/ui/dialog'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import WorkspaceSelect from '@/components/WorkspaceSelect.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import type { Member, PendingInvite, ProjectRole, Role } from '@/lib/types'
import { PALETTE, isClosed, taskKey, timeAgo, timeUntil } from '@/lib/meta'
import { presenceOf } from '@/stores/realtime'
import {
  addMember, addProjectMember, canAdminProject, createInvite, data, isAdmin, listInvites, me, navigate, people, removeMember, removeProjectMember, revokeInvite, setMemberRole, setProjectMemberRole,
} from '@/stores/workspace'
import { project as projectOf, taskById } from '@/stores/workspace'

/** Realtime presence line: "Online", "Viewing WR-4" or "In Website". */
function presenceLabel(memberId: number) {
  const p = presenceOf(memberId)
  if (!p) return ''
  const task = p.task_id != null ? taskById.value.get(p.task_id) : undefined
  if (task) return `Viewing ${taskKey(task, projectOf(task.project_id))}`
  const proj = projectOf(p.project_id)
  return proj ? `In ${proj.name}` : 'Online'
}

const ROLE_OPTIONS: { value: Role; label: string }[] = [{ value: 'Admin', label: 'Admin' }, { value: 'Member', label: 'Member' }, { value: 'Client', label: 'Client' }]
const hiddenAgents = computed(() => data.value.members.filter(m => m.hidden).length)
// Counted once per change, not per row: presence updates render this table all the time.
const openTasks = computed(() => {
  const counts = new Map<number, number>()
  for (const t of data.value.tasks) if (t.assignee_id != null && !isClosed(t.status)) counts.set(t.assignee_id, (counts.get(t.assignee_id) ?? 0) + 1)
  return counts
})

// ---------- project access (counts only projects visible to me) ----------
type Access = ProjectRole | 'none'
const roles = computed(() => new Map(data.value.project_members.map(pm => [`${pm.project_id}:${pm.member_id}`, pm.role])))
const accessOf = (m: Member, projectId: number): Access => (m.role === 'Admin' ? 'admin' : roles.value.get(`${projectId}:${m.id}`) ?? 'none')
const projectCount = (m: Member) => data.value.projects.filter(p => accessOf(m, p.id) !== 'none').length
const ACCESS_OPTIONS: { value: Access; label: string }[] = [
  { value: 'none', label: 'No access' }, { value: 'viewer', label: 'Viewer' }, { value: 'editor', label: 'Editor' }, { value: 'admin', label: 'Admin' },
]
const accessOptions = (m: Member) => (m.role === 'Client' ? ACCESS_OPTIONS.filter(o => o.value === 'none' || o.value === 'viewer') : ACCESS_OPTIONS)
function setAccess(m: Member, projectId: number, next: Access) {
  const current = accessOf(m, projectId)
  if (next === current) return
  if (next === 'none') removeProjectMember(projectId, m.id)
  else if (current === 'none') addProjectMember(projectId, m.id, next)
  else setProjectMemberRole(projectId, m.id, next)
}

// ---------- invite ----------
const inviteOpen = ref(false)
const inviteEmail = ref('')
const inviteResult = ref<{ url: string } | null>(null)
const invitingLoading = ref(false)
async function generateInvite() {
  if (invitingLoading.value) return
  invitingLoading.value = true
  try {
    const r = await createInvite(inviteEmail.value.trim() || undefined)
    inviteResult.value = { url: `${location.origin}${r.invite_url}` }
    void loadInvites()
  } catch (e) { toast.error(e instanceof Error ? e.message : String(e)) }
  finally { invitingLoading.value = false }
}
function copyInvite() {
  if (!inviteResult.value) return
  navigator.clipboard.writeText(inviteResult.value.url).then(() => toast.success('Invite link copied')).catch(() => {})
}
function resetInvite() { inviteEmail.value = ''; inviteResult.value = null }

// ---------- pending invites (admins; the server cannot show a link again, only revoke it) ----------
const invites = ref<PendingInvite[]>([])
const invitesLoading = ref(isAdmin.value)
async function loadInvites() {
  if (!isAdmin.value) { invites.value = []; invitesLoading.value = false; return }
  try { invites.value = await listInvites() } catch (e) { toast.error(e instanceof Error ? e.message : String(e)) }
  finally { invitesLoading.value = false }
}
onMounted(loadInvites)
watch([() => data.value.group.id, isAdmin], loadInvites)
function confirmRevoke(invite: PendingInvite) {
  void confirmDialog({
    title: invite.email ? `Revoke the invite for ${invite.email}?` : 'Revoke this invite link?',
    description: 'The link stops working immediately. You can create a new one at any time.',
    confirmLabel: 'Revoke invite',
  }).then(async ok => {
    if (!ok) return
    try { await revokeInvite(invite.id); toast.success('Invite revoked') } catch (e) { toast.error(e instanceof Error ? e.message : String(e)) }
    await loadInvites()
  })
}

// ---------- add member ----------
const addOpen = ref(false)
const addForm = reactive({ name: '', email: '', role: 'Member' as Role, password: '', color: PALETTE[0] })
const adding = ref(false)
const addValid = computed(() => addForm.name.trim() && addForm.email.trim() && addForm.password.length >= 8) // server: security.rs MIN_PASSWORD
async function submitAdd() {
  if (!addValid.value || adding.value) return
  adding.value = true
  const ok = await addMember({ name: addForm.name.trim(), email: addForm.email.trim(), color: addForm.color, role: addForm.role, password: addForm.password })
  adding.value = false
  if (ok) { addOpen.value = false; Object.assign(addForm, { name: '', email: '', role: 'Member', password: '', color: PALETTE[Math.floor(Math.random() * PALETTE.length)] }) }
}

function confirmRemove(name: string, id: number) {
  void confirmDialog({ title: `Remove ${name} from this workspace?`, description: 'They lose access to every project in this workspace. Their tasks stay assigned.', confirmLabel: 'Remove member' }).then(ok => { if (ok) void removeMember(id) })
}
</script>

<template>
  <div class="flex-1 min-h-0 overflow-y-auto p-4">
    <div v-if="isAdmin" class="mb-3 flex items-center justify-end gap-2">
      <Popover v-model:open="inviteOpen" @update:open="v => !v && resetInvite()">
        <PopoverTrigger as-child>
          <Button size="sm" variant="outline" class="h-7 gap-1.5 text-xs"><Link2 class="size-3.5" /> Invite</Button>
        </PopoverTrigger>
        <PopoverContent align="end" class="w-80 space-y-2.5 p-3 shadow-pop">
          <p class="text-xs font-medium">Invite by link</p>
          <template v-if="!inviteResult">
            <Input v-model="inviteEmail" placeholder="Email (optional)" type="email" class="h-8 text-xs" @keydown.enter.prevent="generateInvite" />
            <Button size="sm" class="h-7 w-full text-xs" :disabled="invitingLoading" @click="generateInvite">Generate link</Button>
          </template>
          <template v-else>
            <div class="flex items-center gap-1.5 rounded-md border bg-muted px-2 py-1.5">
              <span class="min-w-0 flex-1 truncate font-mono text-[11px]">{{ inviteResult.url }}</span>
              <button type="button" class="grid size-6 shrink-0 place-items-center rounded text-faint hover:bg-accent hover:text-foreground" title="Copy" @click="copyInvite"><Copy class="size-3.5" /></button>
            </div>
            <button type="button" class="text-xs text-faint hover:text-foreground" @click="resetInvite">Generate another</button>
          </template>
        </PopoverContent>
      </Popover>
      <Button size="sm" class="h-7 gap-1.5 text-xs" @click="addOpen = true"><UserPlus class="size-3.5" /> Add member</Button>
    </div>

    <div class="overflow-hidden rounded-lg border">
      <table class="w-full text-left text-[13px]">
        <thead>
          <tr class="border-b bg-muted/40 text-[11px] text-faint">
            <th class="px-3 py-2 font-medium">Member</th>
            <th class="px-3 py-2 font-medium">Role</th>
            <th class="px-3 py-2 font-medium">Projects</th>
            <th class="px-3 py-2 font-medium">Open tasks</th>
            <th class="w-10"></th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="m in people" :key="m.id" class="border-b last:border-0 hover:bg-hover">
            <td class="px-3 py-2">
              <div class="flex items-center gap-2">
                <MemberAvatar :member="m" :size="24" presence />
                <div class="min-w-0">
                  <div class="truncate font-medium">{{ m.name }} <span v-if="m.id === me?.id" class="text-faint">(you)</span></div>
                  <div v-if="m.agent" class="truncate text-[11px] text-faint">Assistant · connected over MCP</div>
                  <div v-else class="truncate text-[11px] text-faint">{{ m.email }}<template v-if="m.id !== me?.id && presenceLabel(m.id)"> · <span class="text-emerald-600 dark:text-emerald-400">{{ presenceLabel(m.id) }}</span></template></div>
                </div>
              </div>
            </td>
            <td class="px-3 py-2">
              <span v-if="m.agent" class="inline-flex h-5 items-center gap-1 rounded bg-accent px-1.5 text-[11px] font-medium text-muted-foreground"><Bot class="size-3" /> Agent</span>
              <WorkspaceSelect v-else-if="isAdmin && m.id !== me?.id" :model-value="m.role" :options="ROLE_OPTIONS" label="Role" @update:model-value="setMemberRole(m.id, $event)" />
              <span v-else class="text-xs text-muted-foreground">{{ m.role }}</span>
            </td>
            <td class="px-3 py-2">
              <Popover>
                <PopoverTrigger as-child>
                  <button type="button" class="chip chip-ghost h-6 tabular-nums text-xs" :title="m.role === 'Admin' ? 'Workspace admins can access every project' : 'Project access'">
                    {{ m.role === 'Admin' ? 'All' : projectCount(m) }} <span class="text-faint">/ {{ data.projects.length }}</span>
                  </button>
                </PopoverTrigger>
                <PopoverContent align="start" class="w-72 p-1.5 shadow-pop">
                  <p class="px-1.5 pt-1 pb-2 text-[11px] text-faint">{{ m.role === 'Admin' ? 'Workspace admins always have access to every project.' : `Projects ${m.name} can access` }}</p>
                  <div class="max-h-72 overflow-y-auto">
                    <div v-for="p in data.projects" :key="p.id" class="flex h-9 items-center gap-2 rounded px-1.5 hover:bg-hover">
                      <ProjectIcon :project="p" :size="16" />
                      <span class="min-w-0 flex-1 truncate text-[13px]">{{ p.name }}</span>
                      <div v-if="m.role !== 'Admin' && canAdminProject(p.id)" class="w-28 shrink-0">
                        <WorkspaceSelect :model-value="accessOf(m, p.id)" :options="accessOptions(m)" label="Project access" @update:model-value="setAccess(m, p.id, $event)" />
                      </div>
                      <span v-else class="shrink-0 text-xs capitalize" :class="accessOf(m, p.id) === 'none' ? 'text-faint' : 'text-muted-foreground'">{{ accessOf(m, p.id) === 'none' ? 'No access' : accessOf(m, p.id) }}</span>
                    </div>
                    <p v-if="!data.projects.length" class="px-1.5 py-3 text-center text-xs text-faint">No projects</p>
                  </div>
                </PopoverContent>
              </Popover>
            </td>
            <td class="px-3 py-2 tabular-nums text-muted-foreground">{{ openTasks.get(m.id) ?? 0 }}</td>
            <td class="px-3 py-2 text-right">
              <DropdownMenu v-if="isAdmin && m.id !== me?.id">
                <DropdownMenuTrigger as-child>
                  <button type="button" class="grid size-7 place-items-center rounded-md text-faint hover:bg-accent hover:text-foreground"><MoreHorizontal class="size-4" /></button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuItem v-if="m.agent" @select="navigate({ name: 'settings' })">Manage connection…</DropdownMenuItem>
                  <DropdownMenuItem v-else class="text-destructive focus:text-destructive" @select="confirmRemove(m.name, m.id)">Remove from workspace</DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            </td>
          </tr>
        </tbody>
      </table>
      <p v-if="!people.length" class="py-8 text-center text-xs text-faint">No members yet</p>
    </div>
    <p v-if="isAdmin && hiddenAgents" class="mt-1.5 flex items-center gap-1 text-[11px] text-faint">
      <Bot class="size-3" /> {{ hiddenAgents }} background connection{{ hiddenAgents === 1 ? '' : 's' }} (API keys, hidden assistants) not listed here.
      <button type="button" class="underline-offset-2 hover:text-foreground hover:underline" @click="navigate({ name: 'settings' })">Manage in API &amp; MCP</button>
    </p>

    <!-- Pending invites (admins) -->
    <section v-if="isAdmin" class="mt-6">
      <h2 class="mb-2 text-[13px] font-semibold">Pending invites</h2>
      <div class="divide-y overflow-hidden rounded-lg border">
        <p v-if="invitesLoading" class="py-5 text-center text-xs text-faint">Loading…</p>
        <p v-else-if="!invites.length" class="py-5 text-center text-xs text-faint">No pending invites</p>
        <div v-for="i in invites" v-else :key="i.id" class="flex min-h-10 items-center gap-2.5 px-3 py-1.5 text-[13px]">
          <Link2 class="size-3.5 shrink-0 text-faint" />
          <span class="min-w-0 flex-1 truncate">{{ i.email ?? 'Anyone with the link' }}</span>
          <span class="shrink-0 text-[11px] text-faint" :title="`Expires ${i.expires_at} UTC`">
            <template v-if="i.created_by_name">by {{ i.created_by_name }} · </template>{{ timeAgo(i.created_at) }} · expires {{ timeUntil(i.expires_at) }}
          </span>
          <Button size="sm" variant="outline" class="h-7 gap-1 text-xs" @click="confirmRevoke(i)"><X class="size-3" /> Revoke</Button>
        </div>
      </div>
      <p class="mt-1.5 text-[11px] text-faint">Invite links are shown once, when you create them. Revoke a lost link and create a new one.</p>
    </section>
  </div>

  <Dialog v-model:open="addOpen">
    <DialogContent class="max-w-sm">
      <DialogTitle>Add member</DialogTitle>
      <DialogDescription class="sr-only">Create a member account directly, with a temporary password.</DialogDescription>
      <form class="space-y-3" @submit.prevent="submitAdd">
        <div class="space-y-1.5">
          <Label class="text-xs text-muted-foreground">Name</Label>
          <Input v-model="addForm.name" autofocus maxlength="80" />
        </div>
        <div class="space-y-1.5">
          <Label class="text-xs text-muted-foreground">Email</Label>
          <Input v-model="addForm.email" type="email" />
        </div>
        <div class="flex gap-2">
          <div class="flex-1 space-y-1.5">
            <Label class="text-xs text-muted-foreground">Role</Label>
            <WorkspaceSelect v-model="addForm.role" size="md" :options="ROLE_OPTIONS" label="Role" />
          </div>
          <div class="flex-1 space-y-1.5">
            <Label class="text-xs text-muted-foreground">Temporary password</Label>
            <Input v-model="addForm.password" type="text" placeholder="min. 8 characters" />
          </div>
        </div>
        <div class="space-y-1.5">
          <Label class="text-xs text-muted-foreground">Color</Label>
          <div class="flex flex-wrap gap-1.5">
            <button v-for="c in PALETTE" :key="c" type="button" class="grid size-6 place-items-center rounded-full ring-offset-2 ring-offset-background"
              :class="addForm.color === c ? 'ring-2 ring-foreground' : ''" :style="{ background: c }" @click="addForm.color = c">
              <Check v-if="addForm.color === c" class="size-3.5" color="#fff" :stroke-width="3" />
            </button>
          </div>
        </div>
        <DialogFooter class="pt-1">
          <Button type="button" variant="ghost" size="sm" @click="addOpen = false">Cancel</Button>
          <Button type="submit" size="sm" :disabled="!addValid || adding">Add member</Button>
        </DialogFooter>
      </form>
    </DialogContent>
  </Dialog>
</template>
