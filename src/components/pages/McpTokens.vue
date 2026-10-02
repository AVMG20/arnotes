<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { toast } from 'vue-sonner'
import { ChevronRight, KeyRound, Plus, Search } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import WorkspaceSelect from '@/components/WorkspaceSelect.vue'
import ApiKeyReveal from '@/components/pages/ApiKeyReveal.vue'
import { del, get, post } from '@/lib/api'
import { confirmDialog } from '@/lib/confirm'
import type { NoteSummary } from '@/lib/types'
import { data, isAdmin, isEmployee, navigate } from '@/stores/workspace'

/*
 * Personal API keys: for Claude Code & other MCP clients and for the REST API, acting as you
 * (backend: server/src/mcp/tokens.rs, docs/MCP.md, docs/openapi.yml). GET/POST /mcp/tokens,
 * DELETE /mcp/tokens/{id}. The key is shown once, right after creating it.
 */
interface Scopes {
  projects: 'all' | number[]
  project_access: 'read' | 'write'
  notes: 'none' | 'all' | number[]
  notes_access: 'read' | 'write'
  /** May create / edit custom properties (off unless set). */
  manage_properties?: boolean
}
interface McpToken {
  id: number; name: string; prefix: string; scopes: Scopes; group_id: number; group_name: string
  created_at: string; last_used_at: string | null; expires_at: string | null; expired: boolean
}

const tokens = ref<McpToken[]>([])
const loading = ref(true)
async function load() {
  try { tokens.value = await get<McpToken[]>('/mcp/tokens') } catch (e) { toast.error(e instanceof Error ? e.message : String(e)) } finally { loading.value = false }
}
onMounted(load)

const origin = window.location.origin
const endpoint = `${origin}/mcp`

const date = (v: string | null) => (v ? new Intl.DateTimeFormat('en', { month: 'short', day: 'numeric', year: 'numeric' }).format(new Date(`${v.replace(' ', 'T')}Z`)) : '')
function summary(s: Scopes) {
  const projects = s.projects === 'all' ? 'All projects' : `${s.projects.length} project${s.projects.length === 1 ? '' : 's'}`
  const notes = s.notes === 'none' ? 'no notes' : s.notes === 'all' ? 'all notes' : `${s.notes.length} note${s.notes.length === 1 ? '' : 's'}`
  return `${projects} (${s.project_access === 'write' ? 'edit' : 'read'}${s.manage_properties ? ', properties' : ''}) · ${notes}${s.notes !== 'none' ? ` (${s.notes_access === 'write' ? 'edit' : 'read'})` : ''}`
}

async function revoke(t: McpToken) {
  const ok = await confirmDialog({ title: `Revoke “${t.name}”?`, description: 'Clients and scripts using this key lose access immediately.', confirmLabel: 'Revoke', destructive: true })
  if (!ok) return
  try { await del(`/mcp/tokens/${t.id}`); tokens.value = tokens.value.filter(x => x.id !== t.id); toast.success('Key revoked') } catch (e) { toast.error(e instanceof Error ? e.message : String(e)) }
}

// ---------- create dialog ----------
const open = ref(false)
const created = ref<string | null>(null)
const busy = ref(false)
// The key lives only as long as the dialog shows it (cleared after the close animation).
watch(open, v => { if (!v) setTimeout(() => { if (!open.value) created.value = null }, 300) })
const form = reactive({
  name: 'Claude Code',
  projectMode: 'all' as 'all' | 'some',
  projectIds: [] as number[],
  projectWrite: true,
  manageProperties: false,
  noteMode: 'all' as 'none' | 'all' | 'some',
  noteIds: [] as number[],
  noteWrite: true,
  expiry: 'never' as 'never' | '30' | '90',
})
const notes = ref<NoteSummary[]>([])
const noteQuery = ref('')
const filteredNotes = computed(() => {
  const q = noteQuery.value.trim().toLowerCase()
  const list = q ? notes.value.filter(n => (n.title || 'Untitled').toLowerCase().includes(q) || n.tags.some(t => t.includes(q.replace(/^#/, '')))) : notes.value
  return list.slice(0, 100)
})
watch(() => form.noteMode, async mode => {
  if (mode === 'some' && !notes.value.length) {
    try { notes.value = await get<NoteSummary[]>('/notes') } catch { notes.value = [] }
  }
})
function startCreate() {
  Object.assign(form, { name: 'Claude Code', projectMode: 'all', projectIds: [], projectWrite: true, manageProperties: false, noteMode: 'all', noteIds: [], noteWrite: true, expiry: 'never' })
  created.value = null
  open.value = true
}
function toggle(list: number[], id: number) {
  const i = list.indexOf(id)
  if (i >= 0) list.splice(i, 1); else list.push(id)
}
const valid = computed(() => form.name.trim().length > 0
  && (form.projectMode === 'all' || form.projectIds.length > 0)
  && (form.noteMode !== 'some' || form.noteIds.length > 0))
async function create() {
  if (!valid.value || busy.value) return
  busy.value = true
  const scopes: Scopes = {
    projects: form.projectMode === 'all' ? 'all' : [...form.projectIds],
    project_access: form.projectWrite ? 'write' : 'read',
    manage_properties: form.projectWrite && form.manageProperties,
    notes: form.noteMode === 'some' ? [...form.noteIds] : form.noteMode,
    notes_access: form.noteWrite ? 'write' : 'read',
  }
  try {
    const res = await post<McpToken & { token: string }>('/mcp/tokens', { name: form.name.trim(), scopes, expires_in_days: form.expiry === 'never' ? null : Number(form.expiry) })
    const { token, ...info } = res
    tokens.value = [info, ...tokens.value]
    created.value = token
  } catch (e) { toast.error(e instanceof Error ? e.message : String(e)) } finally { busy.value = false }
}

const EXAMPLES = ['Show the WEB board', 'What is assigned to me and due this week?', 'Create a task in WEB: “Fix the login redirect”, high priority, assign it to me', 'Move WEB-12 to Done', 'Add a note tagged #meeting with today’s standup notes']
const EXPIRY_OPTIONS: { value: 'never' | '30' | '90'; label: string }[] = [{ value: 'never', label: 'Never' }, { value: '30', label: 'In 30 days' }, { value: '90', label: 'In 90 days' }]
const radio = 'size-3.5 accent-[var(--primary)]'
const box = 'size-3.5 rounded accent-[var(--primary)]'
</script>

<template>
  <section>
    <div class="mb-3 flex items-center gap-2">
      <h2 class="text-[13px] font-semibold">API keys &amp; MCP</h2>
      <div class="flex-1" />
      <Button size="sm" variant="outline" class="h-7 text-xs" @click="startCreate"><Plus class="size-3.5" /> Create key</Button>
    </div>
    <div class="divide-y rounded-lg border">
      <p class="p-3 text-xs text-muted-foreground">
        Personal keys act as you: connect Claude Code, Codex or any MCP client, or call the REST API from your own scripts.
        A key can never do more than you can.
        <template v-if="isAdmin">For an assistant or script with its own name in the workspace, use <button type="button" class="font-medium text-foreground underline-offset-2 hover:underline" @click="navigate({ name: 'settings' })">Workspace settings → API &amp; MCP</button> instead.</template>
      </p>
      <div v-if="loading" class="p-3 text-xs text-faint">Loading…</div>
      <div v-else-if="!tokens.length" class="p-3 text-xs text-faint">No keys yet.</div>
      <div v-for="t in tokens" :key="t.id" class="flex items-center gap-3 p-3">
        <KeyRound class="size-4 shrink-0 text-muted-foreground" />
        <div class="min-w-0 flex-1">
          <p class="flex items-center gap-2 truncate text-[13px] font-medium">
            {{ t.name }} <code class="text-[11px] font-normal text-faint">{{ t.prefix }}…</code>
            <span v-if="t.expired" class="rounded bg-destructive/15 px-1.5 text-[11px] font-normal text-destructive">Expired</span>
            <span v-if="t.group_id !== data.group.id" class="truncate rounded bg-accent px-1.5 text-[11px] font-normal text-muted-foreground" :title="`Bound to the ${t.group_name} workspace`">{{ t.group_name }}</span>
          </p>
          <p class="truncate text-xs text-muted-foreground">{{ summary(t.scopes) }}</p>
          <p class="truncate text-[11px] text-faint">
            Created {{ date(t.created_at) }} · {{ t.last_used_at ? `last used ${date(t.last_used_at)}` : 'never used' }}{{ t.expires_at && !t.expired ? ` · expires ${date(t.expires_at)}` : '' }}
          </p>
        </div>
        <Button size="sm" variant="ghost" class="h-7 text-xs text-destructive hover:text-destructive" @click="revoke(t)">Revoke</Button>
      </div>
      <details class="group p-3 text-xs">
        <summary class="flex cursor-pointer list-none items-center gap-1 font-medium text-muted-foreground hover:text-foreground">
          <ChevronRight class="size-3.5 transition-transform group-open:rotate-90" /> How to connect Claude Code, Codex or a script
        </summary>
        <div class="mt-2 space-y-2 pl-4.5 text-muted-foreground">
          <p>1. Create a key above and copy the setup it shows (Claude Code, Codex or REST API). For Claude Code, run in a terminal:</p>
          <pre class="overflow-x-auto rounded-md bg-muted p-2 text-[11px] text-foreground">claude mcp add --scope user --transport http arnotes {{ endpoint }} --header "Authorization: Bearer arnotes_mcp_…"</pre>
          <p><code>--scope user</code> makes it available in every project on this machine. Leave it out for the current directory only, or use <code>--scope project</code> to share it through <code>.mcp.json</code> (don't commit tokens — use an env var there).</p>
          <p>2. Check it: <code>claude mcp list</code> in the terminal, or <code>/mcp</code> inside Claude Code.</p>
          <p>3. Ask things like:</p>
          <ul class="list-disc space-y-0.5 pl-5">
            <li v-for="e in EXAMPLES" :key="e">“{{ e }}”</li>
          </ul>
          <p>Scripts: send <code>Authorization: Bearer arnotes_mcp_…</code> to any endpoint in <code>docs/openapi.yml</code>, e.g. <code>GET {{ origin }}/api/workspace</code>. Keys limited to specific projects or notes only work over MCP.</p>
          <p>To disconnect, revoke the key here (and <code>claude mcp remove arnotes</code>). Other clients (Claude Desktop, …): see <code>docs/MCP.md</code>.</p>
        </div>
      </details>
    </div>

    <Dialog v-model:open="open">
      <!-- A key on screen only closes via Done / × / Esc, never a stray outside click. -->
      <DialogContent @interact-outside="created && $event.preventDefault()" class="max-w-[480px] gap-3 p-4 shadow-pop sm:max-w-[480px]">
        <DialogTitle class="text-[14px] font-semibold">{{ created ? 'Key created' : 'New API key' }}</DialogTitle>
        <DialogDescription class="sr-only">Create a personal API key for MCP clients such as Claude Code, or for the REST API</DialogDescription>

        <div v-if="created" class="space-y-3">
          <ApiKeyReveal :token="created" />
          <div class="flex justify-end"><Button size="sm" class="h-7 text-xs" @click="open = false">Done</Button></div>
        </div>

        <form v-else class="space-y-4 text-xs" @submit.prevent="create">
          <label class="block space-y-1">
            <span class="text-muted-foreground">Name</span>
            <input v-model="form.name" maxlength="80" class="h-8 w-full rounded-md border bg-transparent px-2.5 text-[13px] outline-none focus:border-ring" placeholder="e.g. Claude Code on my laptop, Asana import" />
          </label>

          <fieldset class="space-y-1.5">
            <legend class="mb-1 font-medium">Projects</legend>
            <label class="flex items-center gap-2"><input v-model="form.projectMode" type="radio" value="all" :class="radio" /> All projects</label>
            <label class="flex items-center gap-2"><input v-model="form.projectMode" type="radio" value="some" :class="radio" /> Specific projects <span class="text-faint">(MCP only, not the REST API)</span></label>
            <div v-if="form.projectMode === 'some'" class="ml-5 max-h-36 space-y-1 overflow-y-auto rounded-md border p-2">
              <label v-for="p in data.projects" :key="p.id" class="flex items-center gap-2">
                <input type="checkbox" :checked="form.projectIds.includes(p.id)" :class="box" @change="toggle(form.projectIds, p.id)" />
                <span class="truncate">{{ p.name }}</span><span class="text-faint">{{ p.identifier }}</span>
              </label>
              <p v-if="!data.projects.length" class="text-faint">No projects</p>
            </div>
            <label class="flex items-center gap-2 pt-1"><input v-model="form.projectWrite" type="checkbox" :class="box" /> Allow changes (create, move and edit tasks, comment)</label>
            <label class="ml-5 flex items-center gap-2" :class="!form.projectWrite && 'opacity-50'">
              <input v-model="form.manageProperties" type="checkbox" :class="box" :disabled="!form.projectWrite" />
              <span>Allow creating custom properties <span class="text-faint">(in projects you admin; deleting stays in the app)</span></span>
            </label>
          </fieldset>

          <fieldset v-if="isEmployee" class="space-y-1.5">
            <legend class="mb-1 font-medium">Notes</legend>
            <label class="flex items-center gap-2"><input v-model="form.noteMode" type="radio" value="none" :class="radio" /> No notes</label>
            <label class="flex items-center gap-2"><input v-model="form.noteMode" type="radio" value="all" :class="radio" /> All notes</label>
            <label class="flex items-center gap-2"><input v-model="form.noteMode" type="radio" value="some" :class="radio" /> Specific notes <span class="text-faint">(MCP only)</span></label>
            <div v-if="form.noteMode === 'some'" class="ml-5 space-y-1 rounded-md border p-2">
              <div class="flex items-center gap-1.5 border-b pb-1.5">
                <Search class="size-3.5 text-faint" />
                <input v-model="noteQuery" class="h-6 flex-1 bg-transparent outline-none" placeholder="Search notes or #tags" />
              </div>
              <div class="max-h-36 space-y-1 overflow-y-auto">
                <label v-for="n in filteredNotes" :key="n.id" class="flex items-center gap-2">
                  <input type="checkbox" :checked="form.noteIds.includes(n.id)" :class="box" @change="toggle(form.noteIds, n.id)" />
                  <span class="truncate">{{ n.title || 'Untitled' }}</span>
                  <span v-if="n.tags.length" class="truncate text-faint">#{{ n.tags.slice(0, 3).join(' #') }}</span>
                </label>
                <p v-if="!filteredNotes.length" class="text-faint">No notes found</p>
              </div>
              <p v-if="form.noteIds.length" class="text-faint">{{ form.noteIds.length }} selected</p>
            </div>
            <label v-if="form.noteMode !== 'none'" class="flex items-center gap-2 pt-1"><input v-model="form.noteWrite" type="checkbox" :class="box" /> Allow editing notes{{ form.noteMode === 'all' ? ' (and creating new ones)' : '' }}</label>
          </fieldset>

          <label class="flex items-center gap-2">
            <span class="text-muted-foreground">Expires</span>
            <WorkspaceSelect v-model="form.expiry" label="Expires" :options="EXPIRY_OPTIONS" />
          </label>

          <div class="flex justify-end gap-2">
            <Button type="button" size="sm" variant="ghost" class="h-7 text-xs" @click="open = false">Cancel</Button>
            <Button type="submit" size="sm" class="h-7 text-xs" :disabled="!valid || busy">Create key</Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  </section>
</template>
