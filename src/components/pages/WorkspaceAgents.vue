<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { toast } from 'vue-sonner'
import { Bot, Check, KeyRound, MoreHorizontal, Plus } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Switch } from '@/components/ui/switch'
import ProjectIcon from '@/components/ProjectIcon.vue'
import ApiKeyReveal from '@/components/pages/ApiKeyReveal.vue'
import { del, get, post, put } from '@/lib/api'
import { confirmDialog } from '@/lib/confirm'
import { PALETTE, timeAgo } from '@/lib/meta'
import { cn } from '@/lib/utils'
import { data, refresh } from '@/stores/workspace'

/*
 * Workspace agents (backend: server/src/agents.rs): named identities such as Claude or Codex, each
 * with its own API / MCP key. An agent acts as itself, so its changes carry its name. "Show as
 * member" lists it in Members and the pickers (assign it tasks, @mention it); hidden agents work in
 * the background. GET/POST /agents, PUT/DELETE /agents/{id}, POST /agents/{id}/key.
 */
type Access = 'read' | 'write'
interface Agent {
  id: number; name: string; color: string; listed: boolean
  all_projects: boolean; project_ids: number[]; access: Access; notes: 'none' | 'all'; notes_access: Access
  key: { prefix: string; created_at: string; last_used_at: string | null } | null
  created_at: string
}

const agents = ref<Agent[]>([])
const loading = ref(true)
const fail = (e: unknown) => toast.error(e instanceof Error ? e.message : String(e))
async function load() {
  try { agents.value = await get<Agent[]>('/agents') } catch (e) { fail(e) } finally { loading.value = false }
}
onMounted(load)
function upsert(a: Agent) {
  const i = agents.value.findIndex(x => x.id === a.id)
  if (i >= 0) agents.value.splice(i, 1, a); else agents.value.push(a)
  void refresh() // members list / pickers
}

const projectName = (id: number) => data.value.projects.find(p => p.id === id)?.name
function summary(a: Agent) {
  const projects = a.all_projects ? 'All projects' : a.project_ids.length === 1 ? (projectName(a.project_ids[0]) ?? '1 project') : `${a.project_ids.length} projects`
  const notes = a.notes === 'none' ? 'no notes' : a.notes_access === 'write' ? 'notes (edit)' : 'notes (read)'
  return `${projects} · ${a.access === 'write' ? 'can edit' : 'read only'} · ${notes}`
}

// ---------- create / edit ----------
const PRESETS = [
  { name: 'Claude', color: '#d97757', listed: true },
  { name: 'Codex', color: '#10a37f', listed: true },
  { name: 'Import script', color: '#64748b', listed: false },
]
const open = ref(false)
const editing = ref<Agent | null>(null)
const revealed = ref<{ token: string; name: string } | null>(null)
const busy = ref(false)
// The key lives only as long as the dialog shows it (cleared after the close animation).
watch(open, v => { if (!v) setTimeout(() => { if (!open.value) revealed.value = null }, 300) })
const form = reactive({
  name: '', color: PALETTE[0], listed: true,
  projectMode: 'all' as 'all' | 'some', projectIds: [] as number[],
  write: true, notes: false, notesWrite: false,
})
function startCreate(preset?: { name: string; color: string; listed: boolean }) {
  editing.value = null
  revealed.value = null
  Object.assign(form, { name: preset?.name ?? '', color: preset?.color ?? PALETTE[agents.value.length % PALETTE.length], listed: preset?.listed ?? true, projectMode: 'all', projectIds: [], write: true, notes: false, notesWrite: false })
  open.value = true
}
function startEdit(a: Agent) {
  editing.value = a
  revealed.value = null
  Object.assign(form, {
    name: a.name, color: a.color, listed: a.listed, projectMode: a.all_projects ? 'all' : 'some', projectIds: [...a.project_ids],
    write: a.access === 'write', notes: a.notes === 'all', notesWrite: a.notes_access === 'write',
  })
  open.value = true
}
function toggleProject(id: number) {
  const i = form.projectIds.indexOf(id)
  if (i >= 0) form.projectIds.splice(i, 1); else form.projectIds.push(id)
}
const valid = computed(() => form.name.trim().length > 0 && (form.projectMode === 'all' || form.projectIds.length > 0))
const body = () => ({
  name: form.name.trim(), color: form.color, listed: form.listed,
  projects: form.projectMode === 'all' ? 'all' : [...form.projectIds],
  access: form.write ? 'write' : 'read', notes: form.notes ? 'all' : 'none', notes_access: form.notes && form.notesWrite ? 'write' : 'read',
})
async function save() {
  if (!valid.value || busy.value) return
  busy.value = true
  try {
    if (editing.value) {
      upsert(await put<Agent>(`/agents/${editing.value.id}`, body()))
      open.value = false
      toast.success('Agent saved')
    } else {
      const { token, ...agent } = await post<Agent & { token: string }>('/agents', body())
      upsert(agent)
      revealed.value = { token, name: agent.name }
    }
  } catch (e) { fail(e) } finally { busy.value = false }
}

// ---------- row actions ----------
async function setListed(a: Agent, listed: boolean) {
  try {
    upsert(await put<Agent>(`/agents/${a.id}`, {
      name: a.name, color: a.color, listed, projects: a.all_projects ? 'all' : a.project_ids,
      access: a.access, notes: a.notes, notes_access: a.notes_access,
    }))
  } catch (e) { fail(e) }
}
async function newKey(a: Agent) {
  const ok = await confirmDialog({
    title: `New key for ${a.name}?`,
    description: a.key ? 'The current key stops working immediately. Update every place that uses it.' : 'Creates a key for this agent.',
    confirmLabel: 'Create new key',
  })
  if (!ok) return
  try {
    const { token, ...agent } = await post<Agent & { token: string }>(`/agents/${a.id}/key`)
    upsert(agent)
    editing.value = agent
    revealed.value = { token, name: agent.name }
    open.value = true
  } catch (e) { fail(e) }
}
async function remove(a: Agent) {
  const ok = await confirmDialog({
    title: `Remove ${a.name}?`,
    description: 'Its key stops working and it leaves every project. Tasks stay assigned and its comments keep its name.',
    confirmLabel: 'Remove agent', destructive: true,
  })
  if (!ok) return
  try { await del(`/agents/${a.id}`); agents.value = agents.value.filter(x => x.id !== a.id); void refresh(); toast.success(`${a.name} removed`) } catch (e) { fail(e) }
}

const radio = 'size-3.5 accent-[var(--primary)]'
const box = 'size-3.5 rounded accent-[var(--primary)]'
</script>

<template>
  <section>
    <div class="mb-3 flex items-center gap-2">
      <h2 class="text-[13px] font-semibold">Agents</h2>
      <div class="flex-1" />
      <Button v-if="agents.length" size="sm" variant="outline" class="h-7 text-xs" @click="startCreate()"><Plus class="size-3.5" /> New agent</Button>
    </div>
    <div class="divide-y rounded-lg border">
      <p class="p-3 text-xs text-muted-foreground">
        Give Claude, Codex or your own scripts an identity in this workspace, with its own API and MCP key.
        Everything an agent does shows its name, and it only reaches the projects you pick.
      </p>
      <div v-if="loading" class="p-3 text-xs text-faint">Loading…</div>
      <div v-else-if="!agents.length" class="flex flex-col items-center gap-3 px-3 py-6 text-center">
        <div class="grid size-9 place-items-center rounded-full bg-accent text-muted-foreground"><Bot class="size-4.5" /></div>
        <div>
          <p class="text-[13px] font-medium">No agents yet</p>
          <p class="text-xs text-faint">Start from a preset or create your own.</p>
        </div>
        <div class="flex flex-wrap justify-center gap-2">
          <Button v-for="p in PRESETS" :key="p.name" size="sm" variant="outline" class="h-7 gap-1.5 text-xs" @click="startCreate(p)">
            <span class="size-2.5 rounded-full" :style="{ background: p.color }" /> {{ p.name }}
          </Button>
          <Button size="sm" variant="ghost" class="h-7 text-xs" @click="startCreate()"><Plus class="size-3.5" /> Custom</Button>
        </div>
      </div>
      <div v-for="a in agents" :key="a.id" class="flex items-center gap-3 p-3">
        <span class="grid size-8 shrink-0 place-items-center rounded-full text-white" :style="{ background: a.color }"><Bot class="size-4.5" /></span>
        <div class="min-w-0 flex-1">
          <p class="flex items-center gap-2 truncate text-[13px] font-medium">
            {{ a.name }}
            <span v-if="!a.listed" class="rounded bg-accent px-1.5 text-[11px] font-normal text-muted-foreground" title="Not shown in Members and pickers">Hidden</span>
          </p>
          <p class="truncate text-xs text-muted-foreground">{{ summary(a) }}</p>
          <p class="flex items-center gap-1 truncate text-[11px] text-faint">
            <KeyRound class="size-3 shrink-0" />
            <template v-if="a.key"><code>{{ a.key.prefix }}…</code> · {{ a.key.last_used_at ? `used ${timeAgo(a.key.last_used_at)}` : 'never used' }}</template>
            <template v-else>No key</template>
          </p>
        </div>
        <label class="flex shrink-0 cursor-pointer items-center gap-2 text-xs text-muted-foreground" :title="a.listed ? 'Shown in Members; can be assigned and @mentioned' : 'Hidden from Members and pickers'">
          <span class="hidden sm:inline">Show as member</span>
          <Switch :model-value="a.listed" :aria-label="`Show ${a.name} as member`" @update:model-value="setListed(a, !!$event)" />
        </label>
        <DropdownMenu>
          <DropdownMenuTrigger as-child>
            <button type="button" class="grid size-7 shrink-0 place-items-center rounded-md text-faint hover:bg-accent hover:text-foreground" :aria-label="`${a.name} actions`"><MoreHorizontal class="size-4" /></button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            <DropdownMenuItem @select="startEdit(a)">Edit…</DropdownMenuItem>
            <DropdownMenuItem @select="newKey(a)">New key…</DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem class="text-destructive focus:text-destructive" @select="remove(a)">Remove agent</DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
    </div>

    <Dialog v-model:open="open">
      <!-- A key on screen only closes via Done / × / Esc, never a stray outside click. -->
      <DialogContent @interact-outside="revealed && $event.preventDefault()" class="max-w-[500px] gap-3 p-4 shadow-pop sm:max-w-[500px]">
        <DialogTitle class="flex items-center gap-2 text-[14px] font-semibold">
          <template v-if="revealed"><Check class="size-4 text-emerald-500" /> {{ revealed.name }} is ready</template>
          <template v-else>{{ editing ? `Edit ${editing.name}` : 'New agent' }}</template>
        </DialogTitle>
        <DialogDescription class="sr-only">Create or edit a workspace agent with its own API and MCP key</DialogDescription>

        <div v-if="revealed" class="space-y-3">
          <ApiKeyReveal :token="revealed.token" :name="revealed.name" />
          <div class="flex justify-end"><Button size="sm" class="h-7 text-xs" @click="open = false">Done</Button></div>
        </div>

        <form v-else class="space-y-4 text-xs" @submit.prevent="save">
          <div class="flex items-end gap-3">
            <label class="block flex-1 space-y-1">
              <span class="text-muted-foreground">Name</span>
              <input v-model="form.name" maxlength="60" autofocus class="h-8 w-full rounded-md border bg-transparent px-2.5 text-[13px] outline-none focus:border-ring" placeholder="e.g. Claude" />
            </label>
            <span class="grid size-8 shrink-0 place-items-center rounded-full text-white" :style="{ background: form.color }"><Bot class="size-4.5" /></span>
          </div>
          <div class="flex flex-wrap gap-1.5" role="radiogroup" aria-label="Colour">
            <button v-for="c in PALETTE" :key="c" type="button" role="radio" :aria-checked="form.color === c" :aria-label="`Colour ${c}`" class="grid size-5 place-items-center rounded-full ring-offset-2 ring-offset-background"
              :class="form.color === c && 'ring-2 ring-foreground'" :style="{ background: c }" @click="form.color = c">
              <Check v-if="form.color === c" class="size-3" color="#fff" :stroke-width="3" />
            </button>
          </div>

          <label class="flex cursor-pointer items-start justify-between gap-3 rounded-md border p-2.5">
            <span class="min-w-0">
              <span class="block text-[13px] font-medium">Show as member</span>
              <span class="block text-faint">{{ form.listed ? 'Listed in Members; you can assign it tasks and @mention it, like a teammate.' : 'Works in the background: not in Members or pickers. Its changes still show its name.' }}</span>
            </span>
            <Switch v-model="form.listed" class="mt-0.5" />
          </label>

          <fieldset class="space-y-1.5">
            <legend class="mb-1 font-medium">Projects</legend>
            <label class="flex items-center gap-2"><input v-model="form.projectMode" type="radio" value="all" :class="radio" /> All projects <span class="text-faint">(including new ones)</span></label>
            <label class="flex items-center gap-2"><input v-model="form.projectMode" type="radio" value="some" :class="radio" /> Specific projects</label>
            <div v-if="form.projectMode === 'some'" class="ml-5 max-h-40 space-y-0.5 overflow-y-auto rounded-md border p-1.5">
              <label v-for="p in data.projects" :key="p.id" class="flex h-7 cursor-pointer items-center gap-2 rounded px-1 hover:bg-hover">
                <input type="checkbox" :checked="form.projectIds.includes(p.id)" :class="box" @change="toggleProject(p.id)" />
                <ProjectIcon :project="p" :size="14" />
                <span class="truncate">{{ p.name }}</span><span class="text-faint">{{ p.identifier }}</span>
              </label>
              <p v-if="!data.projects.length" class="p-1 text-faint">No projects</p>
            </div>
          </fieldset>

          <fieldset class="space-y-1.5">
            <legend class="mb-1 font-medium">Permissions</legend>
            <div class="inline-flex rounded-md border p-0.5">
              <button v-for="o in [{ v: true, l: 'Can edit' }, { v: false, l: 'Read only' }]" :key="o.l" type="button" :aria-pressed="form.write === o.v"
                :class="cn('h-6 rounded px-2.5 text-[11px] font-medium text-muted-foreground hover:text-foreground', form.write === o.v && 'bg-accent text-foreground')"
                @click="form.write = o.v">{{ o.l }}</button>
            </div>
            <p class="text-faint">{{ form.write ? 'Create, move and edit tasks, and comment, in its projects.' : 'Read boards, tasks and comments; no changes.' }}</p>
            <label class="flex items-center gap-2 pt-1"><input v-model="form.notes" type="checkbox" :class="box" /> Access notes <span class="text-faint">(workspace notes and notes of its projects)</span></label>
            <label v-if="form.notes" class="ml-5 flex items-center gap-2"><input v-model="form.notesWrite" type="checkbox" :class="box" /> Allow creating and editing notes</label>
          </fieldset>

          <div class="flex items-center justify-end gap-2">
            <Button type="button" size="sm" variant="ghost" class="h-7 text-xs" @click="open = false">Cancel</Button>
            <Button type="submit" size="sm" class="h-7 text-xs" :disabled="!valid || busy">{{ editing ? 'Save' : 'Create agent' }}</Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  </section>
</template>
