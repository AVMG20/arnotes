<script setup lang="ts">
import { confirmDialog } from '@/lib/confirm'
import { computed, onMounted, ref } from 'vue'
import { Archive, Plus, RotateCcw, Trash2 } from '@lucide/vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { Switch } from '@/components/ui/switch'
import { Button } from '@/components/ui/button'
import type { ArchivedProject, Label } from '@/lib/types'
import { PALETTE, timeAgo } from '@/lib/meta'
import HexColorInput from '@/components/HexColorInput.vue'
import WorkspaceAgents from '@/components/pages/WorkspaceAgents.vue'
import WorkspaceAiSettings from '@/components/pages/WorkspaceAiSettings.vue'
import { archivedProjects, cyclesEnabled, data, deleteLabel, deleteProject, deleteWorkspace, createLabel, doneButtonEnabled, isAdmin, leaveWorkspace, loadArchivedProjects, renameGroup, restoreProject, setCyclesEnabled, setDoneButtonEnabled, updateLabel } from '@/stores/workspace'

const nameDraft = ref(data.value.group.name)
function saveName() {
  const value = nameDraft.value.trim()
  if (value && value !== data.value.group.name) renameGroup(value)
  else nameDraft.value = data.value.group.name
}

function renameLabel(l: Label, value: string) {
  const name = value.trim()
  if (name && name !== l.name) updateLabel(l.id, name, l.color)
}
function recolorLabel(l: Label, color: string) { updateLabel(l.id, l.name, color) }
function removeLabel(l: Label) {
  void confirmDialog({ title: `Delete label "${l.name}"?`, description: 'It will be removed from every task.', confirmLabel: 'Delete label' }).then(ok => { if (ok) void deleteLabel(l.id) })
}

// Archived projects: loaded when the page opens (admins only), kept current by realtime events.
const archivedLoading = ref(isAdmin.value)
onMounted(async () => { if (isAdmin.value) { await loadArchivedProjects(); archivedLoading.value = false } })
function removeArchived(p: ArchivedProject) {
  void confirmDialog({
    title: `Delete "${p.name}" permanently?`,
    description: `The project and its ${p.task_count} task${p.task_count === 1 ? '' : 's'}, comments and attachments will be deleted for good. This can't be undone.`,
    confirmLabel: 'Delete permanently',
  }).then(ok => { if (ok) void deleteProject(p.id) })
}

// Danger zone: everyone can leave (except the last Admin); Admins can delete the workspace.
const lastAdmin = computed(() => isAdmin.value && data.value.members.filter(m => m.role === 'Admin').length <= 1)
function confirmLeave() {
  void confirmDialog({
    title: `Leave "${data.value.group.name}"?`,
    description: 'You lose access to its projects, tasks and notes. Tasks assigned to you stay assigned. You can only come back with a new invite.',
    confirmLabel: 'Leave workspace',
  }).then(ok => { if (ok) void leaveWorkspace() })
}
const deleteOpen = ref(false)
const deleteTyped = ref('')
const deleting = ref(false)
const deleteMatches = computed(() => deleteTyped.value === data.value.group.name)
function openDelete() { deleteTyped.value = ''; deleteOpen.value = true }
async function submitDelete() {
  if (!deleteMatches.value || deleting.value) return
  deleting.value = true
  const ok = await deleteWorkspace(deleteTyped.value)
  deleting.value = false
  if (ok) deleteOpen.value = false
}

const newLabelName = ref('')
const newLabelColor = ref(PALETTE[0])
async function addLabel() {
  const name = newLabelName.value.trim()
  if (!name) return
  const created = await createLabel(name, newLabelColor.value)
  if (created) { newLabelName.value = ''; newLabelColor.value = PALETTE[(data.value.labels.length + 1) % PALETTE.length] }
}
</script>

<template>
  <div class="flex-1 min-h-0 overflow-y-auto">
    <div class="mx-auto max-w-3xl space-y-8 px-6 py-6">
      <!-- General -->
      <section>
        <h2 class="mb-3 text-[13px] font-semibold">General</h2>
        <div class="rounded-lg border p-3">
          <label class="mb-1.5 block text-xs text-muted-foreground">Workspace name</label>
          <div class="flex gap-2">
            <input v-model="nameDraft" :disabled="!isAdmin" maxlength="80"
              class="h-8 flex-1 rounded-md border bg-transparent px-2.5 text-[13px] outline-none focus:border-ring disabled:opacity-60"
              @keydown.enter.prevent="saveName" @blur="saveName" />
            <Button v-if="isAdmin" size="sm" variant="outline" class="h-8 text-xs" @click="saveName">Save</Button>
          </div>
        </div>
      </section>

      <!-- Features (admins) -->
      <section v-if="isAdmin">
        <h2 class="mb-3 text-[13px] font-semibold">Features</h2>
        <label class="flex min-h-12 cursor-pointer items-center justify-between gap-3 rounded-lg border px-3 py-2">
          <span class="min-w-0 text-[13px]">Cycles <span class="text-muted-foreground">— time-boxed sprints with burndown</span></span>
          <Switch :model-value="cyclesEnabled" @update:model-value="setCyclesEnabled(!!$event)" />
        </label>
        <label class="mt-2 flex min-h-12 cursor-pointer items-center justify-between gap-3 rounded-lg border px-3 py-2">
          <span class="min-w-0 text-[13px]">Done button <span class="text-muted-foreground">— Show a Done button in the task panel header</span></span>
          <Switch :model-value="doneButtonEnabled" @update:model-value="setDoneButtonEnabled(!!$event)" />
        </label>
      </section>

      <!-- API & MCP: assistants (MCP) and scripts (API keys) with their own identity + key (admins) -->
      <WorkspaceAgents v-if="isAdmin" />

      <!-- Labels -->
      <section>
        <h2 class="mb-3 text-[13px] font-semibold">Labels</h2>
        <div class="divide-y rounded-lg border">
          <div v-for="l in data.labels" :key="l.id" class="flex h-10 items-center gap-2 px-3">
            <Popover>
              <PopoverTrigger as-child :disabled="!isAdmin">
                <button type="button" class="size-3.5 shrink-0 rounded-full" :style="{ background: l.color }" :disabled="!isAdmin" />
              </PopoverTrigger>
              <PopoverContent align="start" class="w-44 space-y-2 p-2 shadow-pop">
                <div class="grid grid-cols-6 gap-1.5">
                  <button v-for="c in PALETTE" :key="c" type="button" class="size-5 rounded-full" :style="{ background: c }" @click="recolorLabel(l, c)" />
                </div>
                <HexColorInput :model-value="l.color" @update:model-value="recolorLabel(l, $event)" />
              </PopoverContent>
            </Popover>
            <input :value="l.name" :disabled="!isAdmin" class="h-7 flex-1 rounded bg-transparent px-1 text-[13px] outline-none focus:bg-accent disabled:opacity-80"
              @keydown.enter.prevent="($event.target as HTMLInputElement).blur()" @blur="renameLabel(l, ($event.target as HTMLInputElement).value)" />
            <button v-if="isAdmin" type="button" class="grid size-6 shrink-0 place-items-center rounded text-faint hover:bg-accent hover:text-destructive" title="Delete label" @click="removeLabel(l)">
              <Trash2 class="size-3.5" />
            </button>
          </div>
          <p v-if="!data.labels.length" class="px-3 py-4 text-center text-xs text-faint">No labels yet</p>
          <div v-if="isAdmin" class="flex h-10 items-center gap-2 px-3">
            <Popover>
              <PopoverTrigger as-child>
                <button type="button" class="size-3.5 shrink-0 rounded-full border border-dashed" title="Colour" :style="{ borderColor: newLabelColor, background: `${newLabelColor}33` }" />
              </PopoverTrigger>
              <PopoverContent align="start" class="w-44 space-y-2 p-2 shadow-pop">
                <div class="grid grid-cols-6 gap-1.5">
                  <button v-for="c in PALETTE" :key="c" type="button" class="size-5 rounded-full" :style="{ background: c }" @click="newLabelColor = c" />
                </div>
                <HexColorInput v-model="newLabelColor" />
              </PopoverContent>
            </Popover>
            <input v-model="newLabelName" placeholder="New label name" class="h-7 flex-1 bg-transparent text-[13px] outline-none placeholder:text-faint" @keydown.enter.prevent="addLabel" />
            <button type="button" class="grid size-6 shrink-0 place-items-center rounded text-faint hover:bg-accent hover:text-foreground" title="Add label" @click="addLabel"><Plus class="size-3.5" /></button>
          </div>
        </div>
      </section>

      <!-- Archived projects (admins) -->
      <section v-if="isAdmin">
        <h2 class="mb-3 text-[13px] font-semibold">Archived projects</h2>
        <div class="divide-y rounded-lg border">
          <div v-if="archivedLoading" class="py-6 text-center text-xs text-faint">Loading…</div>
          <div v-else-if="!archivedProjects.length" class="flex items-center justify-center gap-2 py-8 text-xs text-faint"><Archive class="size-3.5" /> No archived projects</div>
          <div v-for="p in archivedProjects" v-else :key="p.id" class="flex h-10 items-center gap-2.5 px-3 text-[13px]">
            <ProjectIcon :project="p" :size="15" muted />
            <span class="min-w-0 flex-1 truncate">{{ p.name }}</span>
            <span class="shrink-0 text-[11px] text-faint" :title="p.archived_at">{{ p.task_count }} task{{ p.task_count === 1 ? '' : 's' }} · archived {{ timeAgo(p.archived_at) }}</span>
            <Button size="sm" variant="outline" class="h-7 gap-1 text-xs" @click="restoreProject(p.id)"><RotateCcw class="size-3" /> Restore</Button>
            <button type="button" class="grid size-7 shrink-0 place-items-center rounded text-faint hover:bg-accent hover:text-destructive" title="Delete permanently" @click="removeArchived(p)">
              <Trash2 class="size-3.5" />
            </button>
          </div>
        </div>
      </section>

      <!-- AI: OpenRouter key, model, improve prompt (admins) -->
      <WorkspaceAiSettings v-if="isAdmin" />

      <!-- Danger zone (everyone can leave; admins can delete) -->
      <section>
        <h2 class="mb-3 text-[13px] font-semibold text-destructive">Danger zone</h2>
        <div class="divide-y rounded-lg border border-destructive/40">
          <div class="flex items-center justify-between gap-4 px-3 py-3">
            <div class="min-w-0">
              <p class="text-[13px] font-medium">Leave workspace</p>
              <p class="text-xs text-muted-foreground">
                <template v-if="lastAdmin">You are the only Admin. Make another member an Admin first (Members), or delete the workspace.</template>
                <template v-else>Lose access to this workspace's projects, tasks and notes.</template>
              </p>
            </div>
            <Button size="sm" variant="outline" class="h-8 shrink-0 text-xs text-destructive hover:text-destructive" :disabled="lastAdmin" @click="confirmLeave">Leave workspace</Button>
          </div>
          <div v-if="isAdmin" class="flex items-center justify-between gap-4 px-3 py-3">
            <div class="min-w-0">
              <p class="text-[13px] font-medium">Delete workspace</p>
              <p class="text-xs text-muted-foreground">Permanently deletes every project, task, note, comment and attachment in it, for everyone. This can't be undone.</p>
            </div>
            <Button size="sm" variant="destructive" class="h-8 shrink-0 text-xs" @click="openDelete">Delete workspace</Button>
          </div>
        </div>
      </section>
    </div>
  </div>

  <Dialog v-model:open="deleteOpen">
    <DialogContent class="max-w-sm">
      <DialogTitle>Delete "{{ data.group.name }}"?</DialogTitle>
      <DialogDescription>
        All its projects, tasks, notes, comments and attachments are deleted for every member. Accounts are kept. This can't be undone.
      </DialogDescription>
      <form class="space-y-3" @submit.prevent="submitDelete">
        <div class="space-y-1.5">
          <label class="text-xs text-muted-foreground">Type <span class="font-medium text-foreground">{{ data.group.name }}</span> to confirm</label>
          <Input v-model="deleteTyped" autofocus autocomplete="off" :placeholder="data.group.name" />
        </div>
        <DialogFooter class="pt-1">
          <Button type="button" variant="ghost" size="sm" @click="deleteOpen = false">Cancel</Button>
          <Button type="submit" variant="destructive" size="sm" :disabled="!deleteMatches || deleting">Delete workspace</Button>
        </DialogFooter>
      </form>
    </DialogContent>
  </Dialog>
</template>
