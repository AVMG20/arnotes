<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import { Bookmark, BookmarkPlus, Check, MoreHorizontal, Pencil, RotateCcw, Trash2, Users } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Switch } from '@/components/ui/switch'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import { confirmDialog } from '@/lib/confirm'
import type { SavedView } from '@/lib/types'
import { me, member } from '@/stores/workspace'
import {
  activeView, applyView, canManage, canShare, deleteView, modified, myViews, resetView, saveChanges, saveCurrentAs, sharedViews, updateView,
} from '@/stores/views'

const open = ref(false)
const sections = computed(() => [
  { key: 'mine', label: 'My views', views: myViews.value },
  { key: 'shared', label: 'Shared with project', views: sharedViews.value },
].filter(s => s.views.length))

// ---------- save as ----------
const creating = ref(false)
const newName = ref('')
const newShared = ref(false)
const nameInput = ref<HTMLInputElement>()
function startCreate() {
  creating.value = true
  newName.value = ''
  newShared.value = false
  nextTick(() => nameInput.value?.focus())
}
async function create() {
  const name = newName.value.trim()
  if (!name) return
  if (await saveCurrentAs(name, newShared.value && canShare.value)) { creating.value = false; open.value = false }
}

// ---------- rename inline ----------
const renamingId = ref<number | null>(null)
const renameValue = ref('')
function startRename(v: SavedView) {
  renamingId.value = v.id
  renameValue.value = v.name
  nextTick(() => (document.getElementById(`view-rename-${v.id}`) as HTMLInputElement | null)?.select())
}
/** Enter and blur both land here; removing the input (Enter, Esc) blurs it too, so only the first one counts. */
async function commitRename(v: SavedView) {
  if (renamingId.value !== v.id) return
  const name = renameValue.value.trim()
  renamingId.value = null
  if (name && name !== v.name) await updateView(v.id, { name })
}
async function remove(v: SavedView) {
  const ok = await confirmDialog({ title: `Delete view "${v.name}"?`, description: v.shared ? 'It is shared, so it disappears for everyone in this project.' : undefined, confirmLabel: 'Delete' })
  if (ok) deleteView(v.id)
}
function pick(v: SavedView) {
  if (renamingId.value === v.id) return
  applyView(v)
  open.value = false
}
</script>

<template>
  <Popover v-model:open="open" @update:open="v => { if (!v) { creating = false; renamingId = null } }">
    <PopoverTrigger as-child>
      <button type="button" class="chip relative max-w-44" :class="activeView ? 'text-foreground' : ''" :title="activeView ? `View: ${activeView.name}${modified ? ' (modified)' : ''}` : 'Saved views'">
        <Bookmark class="size-3.5 shrink-0" :class="activeView && 'fill-current'" />
        <span class="truncate">{{ activeView?.name ?? 'Views' }}</span>
        <span v-if="modified" class="size-1.5 shrink-0 rounded-full bg-primary" aria-label="Modified" />
      </button>
    </PopoverTrigger>
    <PopoverContent align="start" class="w-72 p-0 shadow-pop">
      <!-- Loaded view with unsaved changes -->
      <div v-if="activeView && modified" class="flex items-center gap-1 border-b px-2.5 py-1.5">
        <span class="size-1.5 shrink-0 rounded-full bg-primary" />
        <span class="min-w-0 flex-1 truncate text-xs text-muted-foreground">Changed from <span class="text-foreground">{{ activeView.name }}</span></span>
        <button type="button" class="chip chip-ghost h-6 px-1.5" title="Discard changes" @click="resetView"><RotateCcw class="size-3" /></button>
        <button v-if="canManage(activeView)" type="button" class="chip h-6 border-primary/50 px-2 text-foreground" @click="saveChanges(); open = false">Save changes</button>
      </div>

      <div class="max-h-80 overflow-y-auto p-1.5">
        <template v-for="s in sections" :key="s.key">
          <p class="section-label px-1.5 pt-1.5 pb-0.5">{{ s.label }}</p>
          <div v-for="v in s.views" :key="v.id" class="group relative">
            <input v-if="renamingId === v.id" :id="`view-rename-${v.id}`" v-model="renameValue" maxlength="100"
              class="h-[30px] w-full rounded-[5px] border border-ring bg-transparent px-2 text-[13px] outline-none"
              @keydown.enter.prevent="commitRename(v)" @keydown.esc.stop.prevent="renamingId = null" @blur="commitRename(v)" />
            <button v-else type="button" class="menu-item pr-8" @click="pick(v)">
              <Check class="size-3.5 shrink-0" :class="activeView?.id === v.id ? 'text-primary' : 'invisible'" />
              <span class="min-w-0 flex-1 truncate">{{ v.name }}</span>
              <Users v-if="v.shared && s.key === 'mine'" class="size-3 shrink-0 text-faint" aria-label="Shared" />
              <MemberAvatar v-if="s.key === 'shared'" :member="member(v.owner_id)" :size="16" />
            </button>
            <DropdownMenu v-if="canManage(v) && renamingId !== v.id">
              <DropdownMenuTrigger as-child>
                <button type="button" class="absolute top-1/2 right-1 grid size-6 -translate-y-1/2 place-items-center rounded text-faint opacity-0 hover:bg-background hover:text-foreground group-hover:opacity-100 data-[state=open]:opacity-100" title="View options">
                  <MoreHorizontal class="size-3.5" />
                </button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end" class="w-48">
                <DropdownMenuItem @select="startRename(v)"><Pencil class="size-3.5" /> Rename</DropdownMenuItem>
                <DropdownMenuItem v-if="activeView?.id === v.id && modified" @select="saveChanges()"><Check class="size-3.5" /> Save changes</DropdownMenuItem>
                <DropdownMenuItem v-if="v.owner_id === me?.id && (v.shared || canShare)" :disabled="!v.shared && !canShare" @select="updateView(v.id, { shared: !v.shared })">
                  <Users class="size-3.5" /> {{ v.shared ? 'Stop sharing' : 'Share with project' }}
                </DropdownMenuItem>
                <DropdownMenuSeparator />
                <DropdownMenuItem class="text-destructive focus:text-destructive" @select="remove(v)"><Trash2 class="size-3.5" /> Delete</DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
        </template>
        <p v-if="!sections.length && !creating" class="px-2 py-4 text-center text-xs text-faint">No saved views yet</p>
      </div>

      <!-- Save current -->
      <form v-if="creating" class="space-y-2 border-t p-2.5" @submit.prevent="create">
        <input ref="nameInput" v-model="newName" maxlength="100" placeholder="View name"
          class="h-7 w-full rounded-md border bg-transparent px-2 text-[13px] outline-none placeholder:text-faint focus:border-ring" @keydown.esc.stop.prevent="creating = false" />
        <label class="flex h-6 items-center justify-between text-xs" :class="canShare ? 'cursor-pointer' : 'opacity-50'" :title="canShare ? '' : 'Editors can share views'">
          Share with project
          <Switch :model-value="newShared" :disabled="!canShare" @update:model-value="v => (newShared = !!v)" />
        </label>
        <div class="flex justify-end gap-1">
          <button type="button" class="chip chip-ghost" @click="creating = false">Cancel</button>
          <button type="submit" class="chip border-primary/50 text-foreground" :disabled="!newName.trim()">Save view</button>
        </div>
      </form>
      <button v-else type="button" class="menu-item h-9 rounded-none border-t text-xs text-muted-foreground" @click="startCreate">
        <BookmarkPlus class="size-3.5" /> Save current view…
      </button>
    </PopoverContent>
  </Popover>
</template>
