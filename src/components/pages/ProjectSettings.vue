<script setup lang="ts">
import { confirmDialog } from '@/lib/confirm'
import { computed, reactive, ref, watch } from 'vue'
import {
  Archive, Check, ShieldCheck, Trash2, UserPlus, X,
} from '@lucide/vue'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import WorkspaceSelect from '@/components/WorkspaceSelect.vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import IconPicker from '@/components/IconPicker.vue'
import HexColorInput from '@/components/HexColorInput.vue'
import AssigneePicker from '@/components/props/AssigneePicker.vue'
import OptionPicker from '@/components/props/OptionPicker.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import ProjectTrash from '@/components/pages/ProjectTrash.vue'
import ProjectTemplates from '@/components/pages/ProjectTemplates.vue'
import ProjectImportExport from '@/components/pages/ProjectImportExport.vue'
import ProjectStates from '@/components/states/ProjectStates.vue'
import ProjectProperties from '@/components/pages/ProjectProperties.vue'
import EstimateScaleSetting from '@/components/cycles/EstimateScaleSetting.vue'
import { canEditProject, route } from '@/stores/workspace'
import type { Member, ProjectRole } from '@/lib/types'
import { PALETTE, PROJECT_ICONS } from '@/lib/meta'
import {
  activeProject, addProjectMember, archiveProject, canAdminProject, data, deleteProject, me, member,
  people, projectMembers, removeProjectMember, setProjectMemberRole, updateProject,
} from '@/stores/workspace'

const proj = computed(() => activeProject.value!)
const TABS = ['general', 'states', 'properties', 'access', 'templates', 'transfer', 'trash']
const tab = ref('general')
// `#/p/{id}/settings/{tab}` opens that tab (e.g. the top bar's people → Access).
watch(route, r => { if (r.name === 'project-settings' && r.tab && TABS.includes(r.tab)) tab.value = r.tab }, { immediate: true })
/** Project ACL: only project admins (or workspace Admins) change settings, properties and access. */
const canAdmin = computed(() => canAdminProject(proj.value.id))

// ---------- Access ----------
const PROJECT_ROLES: { value: ProjectRole; label: string }[] = [
  { value: 'admin', label: 'Admin' }, { value: 'editor', label: 'Editor' }, { value: 'viewer', label: 'Viewer' },
]
const ROLE_ORDER: Record<ProjectRole, number> = { admin: 0, editor: 1, viewer: 2 }
const roleOptions = (m: Member) => (m.role === 'Client' ? PROJECT_ROLES.filter(o => o.value === 'viewer') : PROJECT_ROLES)
/** Explicit project members + workspace Admins (implicit admin access, not removable here). */
const accessRows = computed(() => {
  const explicit = new Map(projectMembers(proj.value.id).map(pm => [pm.member_id, pm.role]))
  return data.value.members
    .filter(m => m.role === 'Admin' || explicit.has(m.id))
    .map(m => ({ member: m, implicit: m.role === 'Admin', role: (m.role === 'Admin' ? 'admin' : explicit.get(m.id)!) as ProjectRole }))
    .sort((a, b) => Number(b.implicit) - Number(a.implicit) || ROLE_ORDER[a.role] - ROLE_ORDER[b.role] || a.member.name.localeCompare(b.member.name))
})
const candidates = computed(() => {
  const inProject = new Set(projectMembers(proj.value.id).map(pm => pm.member_id))
  return people.value.filter(m => m.role !== 'Admin' && !inProject.has(m.id))
    .map(m => ({ value: m.id, label: m.name, hint: m.role === 'Client' ? 'Client' : undefined }))
})
const addDraft = reactive({ memberId: null as number | null, role: 'editor' as ProjectRole })
const addMemberIsClient = computed(() => member(addDraft.memberId)?.role === 'Client')
async function grantAccess() {
  if (addDraft.memberId == null) return
  const ok = await addProjectMember(proj.value.id, addDraft.memberId, addMemberIsClient.value ? 'viewer' : addDraft.role)
  if (ok) { addDraft.memberId = null; addDraft.role = 'editor' }
}
function revoke(m: Member) {
  const self = m.id === me.value?.id
  const p = proj.value
  void confirmDialog({ title: self ? `Remove your own access to "${p.name}"?` : `Remove ${m.name}'s access to "${p.name}"?`, description: 'Their task assignments are kept.', confirmLabel: 'Remove access' }).then(ok => { if (ok) void removeProjectMember(p.id, m.id) })
}

// ---------- General ----------
const form = reactive({
  name: proj.value.name, description: proj.value.description, color: proj.value.color, icon: proj.value.icon,
  identifier: proj.value.identifier, lead_id: proj.value.lead_id,
})
const identifierValid = computed(() => /^[A-Z0-9]{2,5}$/.test(form.identifier))
const valid = computed(() => form.name.trim().length > 0 && identifierValid.value)
const saving = ref(false)
function editIdentifier(value: string) { form.identifier = value.toUpperCase().replace(/[^A-Z0-9]/g, '').slice(0, 5) }
async function save() {
  if (!valid.value || saving.value) return
  saving.value = true
  await updateProject(proj.value.id, { name: form.name.trim(), description: form.description.trim(), color: form.color, icon: form.icon, identifier: form.identifier, lead_id: form.lead_id })
  saving.value = false
}

const deleteConfirm = ref(false)
async function confirmDelete() { await deleteProject(proj.value.id) }
async function confirmArchive() {
  const ok = await confirmDialog({ title: 'Archive project?', description: `"${proj.value.name}" and its tasks are hidden from everyone. You can restore it any time from Workspace settings → Archived projects.`, confirmLabel: 'Archive project', destructive: false })
  if (ok) await archiveProject(proj.value.id)
}

</script>

<template>
  <div class="flex-1 min-h-0 overflow-y-auto">
    <div class="mx-auto max-w-2xl px-6 py-6">
      <Tabs v-model="tab">
        <TabsList class="mb-5">
          <TabsTrigger value="general" class="text-xs">General</TabsTrigger>
          <TabsTrigger value="states" class="text-xs">States</TabsTrigger>
          <TabsTrigger value="properties" class="text-xs">Properties</TabsTrigger>
          <TabsTrigger value="access" class="text-xs">Access</TabsTrigger>
          <TabsTrigger v-if="canEditProject(proj.id)" value="templates" class="text-xs">Templates</TabsTrigger>
          <TabsTrigger value="transfer" class="text-xs">Import / Export</TabsTrigger>
          <TabsTrigger v-if="canEditProject(proj.id)" value="trash" class="text-xs">Trash</TabsTrigger>
        </TabsList>
        <p v-if="!canAdmin" class="-mt-2 mb-4 text-xs text-faint">Only project admins can change these settings.</p>

        <!-- General -->
        <TabsContent value="general">
          <fieldset :disabled="!canAdmin" class="min-w-0 space-y-5">
          <div class="flex gap-2">
            <div class="flex-1 space-y-1.5">
              <Label class="text-xs text-muted-foreground">Name</Label>
              <Input v-model="form.name" maxlength="80" />
            </div>
            <div class="w-24 space-y-1.5">
              <Label class="text-xs text-muted-foreground">Identifier</Label>
              <Input :model-value="form.identifier" class="font-mono uppercase" maxlength="5" @update:model-value="editIdentifier(String($event))" />
            </div>
          </div>
          <p v-if="!identifierValid" class="-mt-3 text-xs text-destructive">2–5 letters or digits.</p>

          <div class="space-y-1.5">
            <Label class="text-xs text-muted-foreground">Description</Label>
            <Textarea v-model="form.description" class="min-h-20 resize-none text-sm" maxlength="500" placeholder="What is this project for? (optional)" />
          </div>

          <div class="space-y-1.5">
            <Label class="text-xs text-muted-foreground">Color</Label>
            <div class="flex flex-wrap gap-1.5">
              <button v-for="c in PALETTE" :key="c" type="button" class="grid size-6 place-items-center rounded-full ring-offset-2 ring-offset-background" :class="form.color === c ? 'ring-2 ring-foreground' : ''" :style="{ background: c }" @click="form.color = c">
                <Check v-if="form.color === c" class="size-3.5" color="#fff" :stroke-width="3" />
              </button>
            </div>
            <HexColorInput v-model="form.color" class="w-32" />
          </div>

          <div class="space-y-1.5">
            <Label class="text-xs text-muted-foreground">Icon</Label>
            <IconPicker v-model="form.icon" :color="form.color" />
          </div>

          <div class="space-y-1.5">
            <Label class="text-xs text-muted-foreground">Project lead</Label>
            <AssigneePicker v-model="form.lead_id" placeholder="No lead" />
          </div>

          <EstimateScaleSetting :project-id="proj.id" :disabled="!canAdmin" />

          <div v-if="canAdmin" class="flex items-center justify-between border-t pt-4">
            <Button size="sm" :disabled="!valid || saving" @click="save">Save changes</Button>
            <div class="flex items-center gap-2">
              <Button size="sm" variant="outline" class="gap-1.5" @click="confirmArchive">
                <Archive class="size-3.5" /> Archive project
              </Button>
              <Button size="sm" variant="outline" class="gap-1.5 border-destructive/30 text-destructive hover:bg-destructive/10 hover:text-destructive" @click="deleteConfirm = true">
                <Trash2 class="size-3.5" /> Delete project
              </Button>
            </div>
          </div>
          </fieldset>
        </TabsContent>

        <!-- Properties -->
        <TabsContent value="states">
          <ProjectStates :project-id="proj.id" :disabled="!canAdmin" />
        </TabsContent>
        <TabsContent value="properties">
          <ProjectProperties :project-id="proj.id" :disabled="!canAdmin" />
        </TabsContent>

        <!-- Access -->
        <TabsContent value="access" class="space-y-4">
          <p class="flex items-start gap-2 rounded-lg border bg-muted/40 px-3 py-2.5 text-xs text-muted-foreground">
            <ShieldCheck class="mt-px size-3.5 shrink-0" />
            <span>Workspace admins always have access to every project. Everyone else only sees this project when they are listed here.
              <b class="font-medium text-foreground">Editors</b> create and edit tasks, <b class="font-medium text-foreground">viewers</b> can read and comment, <b class="font-medium text-foreground">admins</b> also manage settings, properties and access. Clients can only be viewers.</span>
          </p>

          <div class="divide-y rounded-lg border">
            <div v-for="row in accessRows" :key="row.member.id" class="flex min-h-12 items-center gap-2.5 px-3 py-2">
              <MemberAvatar :member="row.member" :size="24" />
              <div class="min-w-0 flex-1">
                <div class="truncate text-[13px] font-medium">{{ row.member.name }} <span v-if="row.member.id === me?.id" class="font-normal text-faint">(you)</span></div>
                <div class="truncate text-[11px] text-faint">{{ row.member.email }}</div>
              </div>
              <span class="shrink-0 rounded border px-1.5 py-px text-[10px] font-medium text-muted-foreground" title="Workspace role">{{ row.member.role }}</span>
              <span v-if="row.implicit" class="w-28 shrink-0 text-xs text-muted-foreground" title="Workspace admins always have admin access">Admin · always</span>
              <div v-else-if="canAdmin" class="w-28 shrink-0">
                <WorkspaceSelect :model-value="row.role" :options="roleOptions(row.member)" label="Project role" :disabled="row.member.role === 'Client'"
                  @update:model-value="setProjectMemberRole(proj.id, row.member.id, $event)" />
              </div>
              <span v-else class="w-28 shrink-0 text-xs capitalize text-muted-foreground">{{ row.role }}</span>
              <button v-if="canAdmin && !row.implicit" type="button" class="grid size-6 shrink-0 place-items-center rounded text-faint hover:bg-accent hover:text-destructive" title="Remove access" @click="revoke(row.member)">
                <X class="size-3.5" />
              </button>
              <span v-else-if="canAdmin" class="size-6 shrink-0" />
            </div>
          </div>

          <div v-if="canAdmin" class="flex items-end gap-2 rounded-lg border border-dashed p-2.5">
            <div class="min-w-0 flex-1 space-y-1.5">
              <Label class="text-xs text-muted-foreground">Add people</Label>
              <OptionPicker :model-value="addDraft.memberId" :options="candidates" placeholder="Search people…" width="w-72" @change="addDraft.memberId = $event as number">
                <button type="button" class="chip h-9 w-full justify-start" :disabled="!candidates.length">
                  <template v-if="member(addDraft.memberId)"><MemberAvatar :member="member(addDraft.memberId)" :size="18" /><span class="truncate text-foreground">{{ member(addDraft.memberId)!.name }}</span></template>
                  <template v-else><UserPlus class="size-3.5" />{{ candidates.length ? 'Choose a workspace member' : 'Everyone already has access' }}</template>
                </button>
                <template #icon="{ option }"><MemberAvatar :member="member(option.value as number)" :size="18" /></template>
              </OptionPicker>
            </div>
            <div class="w-32 space-y-1.5">
              <Label class="text-xs text-muted-foreground">Role</Label>
              <WorkspaceSelect v-model="addDraft.role" size="md" :options="addMemberIsClient ? PROJECT_ROLES.filter(o => o.value === 'viewer') : PROJECT_ROLES" label="Role" />
            </div>
            <Button class="h-9" :disabled="addDraft.memberId == null" @click="grantAccess">Add</Button>
          </div>
        </TabsContent>
        <TabsContent v-if="canEditProject(proj.id)" value="templates">
          <ProjectTemplates :project-id="proj.id" />
        </TabsContent>
        <TabsContent value="transfer">
          <ProjectImportExport :project-id="proj.id" />
        </TabsContent>
        <TabsContent v-if="canEditProject(proj.id)" value="trash">
          <ProjectTrash :project-id="proj.id" />
        </TabsContent>
      </Tabs>
    </div>
  </div>

  <Dialog v-model:open="deleteConfirm">
    <DialogContent class="max-w-sm">
      <DialogTitle>Delete project?</DialogTitle>
      <DialogDescription>"{{ proj.name }}" and all of its tasks will be permanently deleted. This can't be undone.</DialogDescription>
      <DialogFooter class="pt-1">
        <Button variant="ghost" size="sm" @click="deleteConfirm = false">Cancel</Button>
        <Button variant="destructive" size="sm" @click="confirmDelete">Delete</Button>
      </DialogFooter>
    </DialogContent>
  </Dialog>
</template>
