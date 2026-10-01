<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { toast } from 'vue-sonner'
import { Bot, Check, KeyRound, MoreHorizontal, Plus } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Switch } from '@/components/ui/switch'
import ProjectIcon from '@/components/ProjectIcon.vue'
import WorkspaceSelect from '@/components/WorkspaceSelect.vue'
import ApiKeyReveal, { type KeyClient } from '@/components/pages/ApiKeyReveal.vue'
import { del, get, post, put } from '@/lib/api'
import { confirmDialog } from '@/lib/confirm'
import { PALETTE, timeAgo } from '@/lib/meta'
import { cn } from '@/lib/utils'
import { data, refresh } from '@/stores/workspace'

/*
 * Workspace settings → API & MCP (backend: server/src/agents.rs). Two kinds of connections, each a
 * named identity with its own key, so its changes carry its name:
 *  - MCP connection (`kind: mcp`): an assistant such as Claude Code or Codex. "Show as member" lists
 *    it in Members and the pickers so work can be assigned to it.
 *  - API key (`kind: api`): a script or integration. Never listed as a member.
 * GET/POST /agents, PUT/DELETE /agents/{id}, POST /agents/{id}/key.
 */
type Access = 'read' | 'write'
type Kind = 'mcp' | 'api'
type Client = 'claude' | 'codex' | 'other'
interface Connection {
  id: number; name: string; color: string; kind: Kind; client: Client | ''; listed: boolean
  all_projects: boolean; project_ids: number[]; access: Access; notes: 'none' | 'all'; notes_access: Access; manage_properties: boolean
  key: { prefix: string; created_at: string; last_used_at: string | null } | null
  created_at: string
}

const CLIENTS: { value: Client; label: string; name: string; color: string }[] = [
  { value: 'claude', label: 'Claude Code', name: 'Claude', color: '#d97757' },
  { value: 'codex', label: 'Codex', name: 'Codex', color: '#10a37f' },
  { value: 'other', label: 'Other MCP client', name: 'Assistant', color: PALETTE[6] },
]
const API_COLOR = '#64748b'
const clientLabel = (c: Connection) => (c.kind === 'api' ? 'API key' : `MCP · ${CLIENTS.find(x => x.value === c.client)?.label ?? 'MCP client'}`)

const connections = ref<Connection[]>([])
const loading = ref(true)
const fail = (e: unknown) => toast.error(e instanceof Error ? e.message : String(e))
async function load() {
  try { connections.value = await get<Connection[]>('/agents') } catch (e) { fail(e) } finally { loading.value = false }
}
onMounted(load)
function upsert(c: Connection) {
  const i = connections.value.findIndex(x => x.id === c.id)
  if (i >= 0) connections.value.splice(i, 1, c); else connections.value.push(c)
  void refresh() // members list / pickers
}

const projectName = (id: number) => data.value.projects.find(p => p.id === id)?.name
function summary(c: Connection) {
  const projects = c.all_projects ? 'All projects' : c.project_ids.length === 1 ? (projectName(c.project_ids[0]) ?? '1 project') : `${c.project_ids.length} projects`
  const notes = c.notes === 'none' ? 'no notes' : c.notes_access === 'write' ? 'notes (edit)' : 'notes (read)'
  return `${projects} · ${c.access === 'write' ? `can edit${c.manage_properties ? ' + properties' : ''}` : 'read only'} · ${notes}`
}

// ---------- create / edit ----------
const open = ref(false)
const editing = ref<Connection | null>(null)
const revealed = ref<{ token: string; name: string; client: KeyClient } | null>(null)
const busy = ref(false)
// The key lives only as long as the dialog shows it (cleared after the close animation).
watch(open, v => { if (!v) setTimeout(() => { if (!open.value) revealed.value = null }, 300) })
const form = reactive({
  kind: 'mcp' as Kind, client: 'claude' as Client, name: '', color: PALETTE[0], listed: true,
  projectMode: 'all' as 'all' | 'some', projectIds: [] as number[],
  write: true, manageProperties: false, notes: false, notesWrite: false,
})
// Picking a client fills in its name and colour until the name was typed by hand.
const nameTouched = ref(false)
watch(() => form.client, c => {
  if (editing.value || nameTouched.value || form.kind !== 'mcp') return
  const preset = CLIENTS.find(x => x.value === c)!
  form.name = preset.name
  form.color = preset.color
})
function startCreate(kind: Kind) {
  editing.value = null
  revealed.value = null
  nameTouched.value = false
  Object.assign(form, {
    kind, client: 'claude', name: kind === 'mcp' ? 'Claude' : '', color: kind === 'mcp' ? CLIENTS[0].color : API_COLOR, listed: kind === 'mcp',
    projectMode: 'all', projectIds: [], write: true, manageProperties: false, notes: false, notesWrite: false,
  })
  open.value = true
}
function startEdit(c: Connection) {
  editing.value = c
  revealed.value = null
  nameTouched.value = true
  Object.assign(form, {
    kind: c.kind, client: c.client || 'other', name: c.name, color: c.color, listed: c.listed,
    projectMode: c.all_projects ? 'all' : 'some', projectIds: [...c.project_ids],
    write: c.access === 'write', manageProperties: c.manage_properties, notes: c.notes === 'all', notesWrite: c.notes_access === 'write',
  })
  open.value = true
}
function toggleProject(id: number) {
  const i = form.projectIds.indexOf(id)
  if (i >= 0) form.projectIds.splice(i, 1); else form.projectIds.push(id)
}
const valid = computed(() => form.name.trim().length > 0 && (form.projectMode === 'all' || form.projectIds.length > 0))
const body = () => ({
  kind: form.kind, client: form.kind === 'mcp' ? form.client : '', name: form.name.trim(), color: form.kind === 'mcp' ? form.color : API_COLOR,
  listed: form.kind === 'mcp' && form.listed,
  projects: form.projectMode === 'all' ? 'all' : [...form.projectIds],
  access: form.write ? 'write' : 'read', manage_properties: form.write && form.manageProperties,
  notes: form.notes ? 'all' : 'none', notes_access: form.notes && form.notesWrite ? 'write' : 'read',
})
const revealFor = (c: Connection, token: string) => ({ token, name: c.name, client: (c.kind === 'api' ? 'rest' : c.client || 'other') as KeyClient })
async function save() {
  if (!valid.value || busy.value) return
  busy.value = true
  try {
    if (editing.value) {
      upsert(await put<Connection>(`/agents/${editing.value.id}`, body()))
      open.value = false
      toast.success('Saved')
    } else {
      const { token, ...created } = await post<Connection & { token: string }>('/agents', body())
      upsert(created)
      revealed.value = revealFor(created, token)
    }
  } catch (e) { fail(e) } finally { busy.value = false }
}
const dialogTitle = computed(() => {
  if (revealed.value) return revealed.value.client === 'rest' ? `API key “${revealed.value.name}” created` : `${revealed.value.name} is ready to connect`
  if (editing.value) return `Edit ${editing.value.name}`
  return form.kind === 'mcp' ? 'Connect an assistant (MCP)' : 'New API key'
})

// ---------- row actions ----------
async function setListed(c: Connection, listed: boolean) {
  try {
    upsert(await put<Connection>(`/agents/${c.id}`, {
      kind: c.kind, client: c.client, name: c.name, color: c.color, listed, projects: c.all_projects ? 'all' : c.project_ids,
      access: c.access, notes: c.notes, notes_access: c.notes_access, manage_properties: c.manage_properties,
    }))
  } catch (e) { fail(e) }
}
async function newKey(c: Connection) {
  const ok = await confirmDialog({
    title: `New key for ${c.name}?`,
    description: c.key ? 'The current key stops working immediately. Update every place that uses it.' : 'Creates a key for this connection.',
    confirmLabel: 'Create new key',
  })
  if (!ok) return
  try {
    const { token, ...updated } = await post<Connection & { token: string }>(`/agents/${c.id}/key`)
    upsert(updated)
    editing.value = updated
    revealed.value = revealFor(updated, token)
    open.value = true
  } catch (e) { fail(e) }
}
async function remove(c: Connection) {
  const ok = await confirmDialog({
    title: `Remove ${c.name}?`,
    description: `Its key stops working immediately${c.kind === 'mcp' ? ' and it leaves every project' : ''}. Tasks it made keep their author.`,
    confirmLabel: c.kind === 'api' ? 'Revoke API key' : 'Remove connection', destructive: true,
  })
  if (!ok) return
  try { await del(`/agents/${c.id}`); connections.value = connections.value.filter(x => x.id !== c.id); void refresh(); toast.success(`${c.name} removed`) } catch (e) { fail(e) }
}

const radio = 'size-3.5 accent-[var(--primary)]'
const box = 'size-3.5 rounded accent-[var(--primary)]'
</script>

<template>
  <section>
    <div class="mb-3 flex items-center gap-2">
      <h2 class="text-[13px] font-semibold">API &amp; MCP</h2>
      <div class="flex-1" />
      <template v-if="connections.length">
        <Button size="sm" variant="outline" class="h-7 text-xs" @click="startCreate('mcp')"><Bot class="size-3.5" /> Connect assistant</Button>
        <Button size="sm" variant="outline" class="h-7 text-xs" @click="startCreate('api')"><KeyRound class="size-3.5" /> New API key</Button>
      </template>
    </div>
    <div class="divide-y rounded-lg border">
      <p class="p-3 text-xs text-muted-foreground">
        Connect AI assistants such as Claude Code or Codex over MCP, or your own scripts over the REST API.
        Each connection has its own key and name, and only reaches the projects you pick.
      </p>
      <div v-if="loading" class="p-3 text-xs text-faint">Loading…</div>
      <div v-else-if="!connections.length" class="grid gap-3 p-3 sm:grid-cols-2">
        <button type="button" class="group flex flex-col items-start gap-2 rounded-lg border p-3 text-left hover:border-ring hover:bg-hover" @click="startCreate('mcp')">
          <span class="grid size-8 place-items-center rounded-full bg-accent text-muted-foreground group-hover:text-foreground"><Bot class="size-4.5" /></span>
          <span class="text-[13px] font-medium">MCP connection</span>
          <span class="text-xs text-faint">Let Claude Code, Codex or another assistant read and update your boards. It can show up as a teammate you assign work to.</span>
          <span class="mt-1 inline-flex items-center gap-1 text-xs font-medium text-primary"><Plus class="size-3.5" /> Connect an assistant</span>
        </button>
        <button type="button" class="group flex flex-col items-start gap-2 rounded-lg border p-3 text-left hover:border-ring hover:bg-hover" @click="startCreate('api')">
          <span class="grid size-8 place-items-center rounded-full bg-accent text-muted-foreground group-hover:text-foreground"><KeyRound class="size-4.5" /></span>
          <span class="text-[13px] font-medium">API key</span>
          <span class="text-xs text-faint">For your own scripts and integrations over the REST API, such as imports or automations. Works in the background.</span>
          <span class="mt-1 inline-flex items-center gap-1 text-xs font-medium text-primary"><Plus class="size-3.5" /> Create an API key</span>
        </button>
      </div>
      <div v-for="c in connections" :key="c.id" class="flex items-center gap-3 p-3">
        <span v-if="c.kind === 'mcp'" class="grid size-8 shrink-0 place-items-center rounded-full text-white" :style="{ background: c.color }"><Bot class="size-4.5" /></span>
        <span v-else class="grid size-8 shrink-0 place-items-center rounded-full bg-accent text-muted-foreground"><KeyRound class="size-4" /></span>
        <div class="min-w-0 flex-1">
          <p class="flex items-center gap-2 truncate text-[13px] font-medium">
            {{ c.name }}
            <span class="rounded bg-accent px-1.5 text-[11px] font-normal text-muted-foreground">{{ clientLabel(c) }}</span>
          </p>
          <p class="truncate text-xs text-muted-foreground">{{ summary(c) }}</p>
          <p class="flex items-center gap-1 truncate text-[11px] text-faint">
            <KeyRound class="size-3 shrink-0" />
            <template v-if="c.key"><code>{{ c.key.prefix }}…</code> · {{ c.key.last_used_at ? `used ${timeAgo(c.key.last_used_at)}` : 'never used' }}</template>
            <template v-else>No key</template>
          </p>
        </div>
        <label v-if="c.kind === 'mcp'" class="flex shrink-0 cursor-pointer items-center gap-2 text-xs text-muted-foreground" :title="c.listed ? 'Shown in Members; can be assigned and @mentioned' : 'Hidden from Members and pickers'">
          <span class="hidden sm:inline">Show as member</span>
          <Switch :model-value="c.listed" :aria-label="`Show ${c.name} as member`" @update:model-value="setListed(c, !!$event)" />
        </label>
        <DropdownMenu>
          <DropdownMenuTrigger as-child>
            <button type="button" class="grid size-7 shrink-0 place-items-center rounded-md text-faint hover:bg-accent hover:text-foreground" :aria-label="`${c.name} actions`"><MoreHorizontal class="size-4" /></button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            <DropdownMenuItem @select="startEdit(c)">Edit…</DropdownMenuItem>
            <DropdownMenuItem @select="newKey(c)">New key…</DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem class="text-destructive focus:text-destructive" @select="remove(c)">{{ c.kind === 'api' ? 'Revoke API key' : 'Remove connection' }}</DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
    </div>

    <Dialog v-model:open="open">
      <!-- A key on screen only closes via Done / × / Esc, never a stray outside click. -->
      <DialogContent @interact-outside="revealed && $event.preventDefault()" class="max-w-[500px] gap-3 p-4 shadow-pop sm:max-w-[500px]">
        <DialogTitle class="flex items-center gap-2 text-[14px] font-semibold">
          <Check v-if="revealed" class="size-4 text-emerald-500" /> {{ dialogTitle }}
        </DialogTitle>
        <DialogDescription class="sr-only">Create or edit an MCP connection or API key for this workspace</DialogDescription>

        <div v-if="revealed" class="space-y-3">
          <ApiKeyReveal :token="revealed.token" :client="revealed.client" />
          <div class="flex justify-end"><Button size="sm" class="h-7 text-xs" @click="open = false">Done</Button></div>
        </div>

        <form v-else class="space-y-4 text-xs" @submit.prevent="save">
          <template v-if="form.kind === 'mcp'">
            <label class="block space-y-1">
              <span class="text-muted-foreground">Assistant</span>
              <WorkspaceSelect v-model="form.client" size="md" label="Assistant" :options="CLIENTS.map(c => ({ value: c.value, label: c.label }))" />
            </label>
            <div class="flex items-end gap-3">
              <label class="block flex-1 space-y-1">
                <span class="text-muted-foreground">Name <span class="text-faint">(shown on its comments and changes)</span></span>
                <input v-model="form.name" maxlength="60" class="h-8 w-full rounded-md border bg-transparent px-2.5 text-[13px] outline-none focus:border-ring" placeholder="e.g. Claude" @input="nameTouched = true" />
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
          </template>
          <label v-else class="block space-y-1">
            <span class="text-muted-foreground">Name <span class="text-faint">(what it's for; shown on what it creates)</span></span>
            <input v-model="form.name" maxlength="60" autofocus class="h-8 w-full rounded-md border bg-transparent px-2.5 text-[13px] outline-none focus:border-ring" placeholder="e.g. Task import, CI pipeline" />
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
            <p class="text-faint">{{ form.write ? 'Create, move, edit and delete tasks, and comment, in its projects.' : 'Read boards, tasks and comments; no changes.' }}</p>
            <label v-if="form.write" class="flex items-center gap-2 pt-1"><input v-model="form.manageProperties" type="checkbox" :class="box" /> <span>Allow creating custom properties <span class="text-faint">(add / rename properties and options; deleting stays in the app)</span></span></label>
            <label class="flex items-center gap-2 pt-1"><input v-model="form.notes" type="checkbox" :class="box" /> Access notes <span class="text-faint">(workspace notes and notes of its projects)</span></label>
            <label v-if="form.notes" class="ml-5 flex items-center gap-2"><input v-model="form.notesWrite" type="checkbox" :class="box" /> Allow creating and editing notes</label>
          </fieldset>

          <div class="flex items-center justify-end gap-2">
            <Button type="button" size="sm" variant="ghost" class="h-7 text-xs" @click="open = false">Cancel</Button>
            <Button type="submit" size="sm" class="h-7 text-xs" :disabled="!valid || busy">{{ editing ? 'Save' : form.kind === 'mcp' ? 'Create connection' : 'Create API key' }}</Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  </section>
</template>
