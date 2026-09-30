<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { toast } from 'vue-sonner'
import { Check, ChevronRight, Copy, KeyRound, Plus, Search } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import WorkspaceSelect from '@/components/WorkspaceSelect.vue'
import { del, get, post } from '@/lib/api'
import { confirmDialog } from '@/lib/confirm'
import type { NoteSummary } from '@/lib/types'
import { data, isEmployee } from '@/stores/workspace'

/*
 * Personal MCP tokens for Claude Code & other MCP clients (backend: server/src/mcp/, docs/MCP.md).
 * GET/POST /mcp/tokens, DELETE /mcp/tokens/{id}. The token is shown once, right after creating it.
 */
interface Scopes {
  projects: 'all' | number[]
  project_access: 'read' | 'write'
  notes: 'none' | 'all' | number[]
  notes_access: 'read' | 'write'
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
const command = (token: string) => `claude mcp add --transport http arnotes ${endpoint} --header "Authorization: Bearer ${token}"`

const date = (v: string | null) => (v ? new Intl.DateTimeFormat('en', { month: 'short', day: 'numeric', year: 'numeric' }).format(new Date(`${v.replace(' ', 'T')}Z`)) : '')
function summary(s: Scopes) {
  const projects = s.projects === 'all' ? 'All projects' : `${s.projects.length} project${s.projects.length === 1 ? '' : 's'}`
  const notes = s.notes === 'none' ? 'no notes' : s.notes === 'all' ? 'all notes' : `${s.notes.length} note${s.notes.length === 1 ? '' : 's'}`
  return `${projects} (${s.project_access === 'write' ? 'edit' : 'read'}) · ${notes}${s.notes !== 'none' ? ` (${s.notes_access === 'write' ? 'edit' : 'read'})` : ''}`
}

async function revoke(t: McpToken) {
  const ok = await confirmDialog({ title: `Revoke “${t.name}”?`, description: 'Clients using this token lose access immediately.', confirmLabel: 'Revoke', destructive: true })
  if (!ok) return
  try { await del(`/mcp/tokens/${t.id}`); tokens.value = tokens.value.filter(x => x.id !== t.id); toast.success('Token revoked') } catch (e) { toast.error(e instanceof Error ? e.message : String(e)) }
}

// ---------- create dialog ----------
const open = ref(false)
const created = ref<string | null>(null)
const busy = ref(false)
const form = reactive({
  name: 'Claude Code',
  projectMode: 'all' as 'all' | 'some',
  projectIds: [] as number[],
  projectWrite: true,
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
  Object.assign(form, { name: 'Claude Code', projectMode: 'all', projectIds: [], projectWrite: true, noteMode: 'all', noteIds: [], noteWrite: true, expiry: 'never' })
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

const copied = ref<string | null>(null)
async function copy(text: string, what: string) {
  try {
    await navigator.clipboard.writeText(text)
    copied.value = what
    setTimeout(() => { if (copied.value === what) copied.value = null }, 1500)
  } catch { toast.error('Copy failed — select the text and copy it manually') }
}

const EXAMPLES = ['Show the WEB board', 'What is assigned to me and due this week?', 'Create a task in WEB: “Fix the login redirect”, high priority, assign it to me', 'Move WEB-12 to Done', 'Add a note tagged #meeting with today’s standup notes']
const EXPIRY_OPTIONS: { value: 'never' | '30' | '90'; label: string }[] = [{ value: 'never', label: 'Never' }, { value: '30', label: 'In 30 days' }, { value: '90', label: 'In 90 days' }]
const radio = 'size-3.5 accent-[var(--primary)]'
const box = 'size-3.5 rounded accent-[var(--primary)]'
</script>

<template>
  <section>
    <div class="mb-3 flex items-center gap-2">
      <h2 class="text-[13px] font-semibold">MCP / Claude Code</h2>
      <div class="flex-1" />
      <Button size="sm" variant="outline" class="h-7 text-xs" @click="startCreate"><Plus class="size-3.5" /> Create token</Button>
    </div>
    <div class="divide-y rounded-lg border">
      <p class="p-3 text-xs text-muted-foreground">
        Let Claude Code (or any MCP client) read your boards and notes and create, move or edit tasks as you.
        A token can never do more than you can.
      </p>
      <div v-if="loading" class="p-3 text-xs text-faint">Loading…</div>
      <div v-else-if="!tokens.length" class="p-3 text-xs text-faint">No tokens yet.</div>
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
          <ChevronRight class="size-3.5 transition-transform group-open:rotate-90" /> How to connect Claude Code
        </summary>
        <div class="mt-2 space-y-2 pl-4.5 text-muted-foreground">
          <p>1. Create a token above and copy the command it shows, then run it in a terminal:</p>
          <pre class="overflow-x-auto rounded-md bg-muted p-2 text-[11px] text-foreground">claude mcp add --transport http arnotes {{ endpoint }} --header "Authorization: Bearer arnotes_mcp_…"</pre>
          <p>Add <code>--scope user</code> to use it in every project, or <code>--scope project</code> to share it through <code>.mcp.json</code> (don't commit tokens — use an env var there).</p>
          <p>2. Check it: <code>claude mcp list</code> in the terminal, or <code>/mcp</code> inside Claude Code.</p>
          <p>3. Ask things like:</p>
          <ul class="list-disc space-y-0.5 pl-5">
            <li v-for="e in EXAMPLES" :key="e">“{{ e }}”</li>
          </ul>
          <p>To disconnect, revoke the token here (and <code>claude mcp remove arnotes</code>). Other clients (Claude Desktop, …): see <code>docs/MCP.md</code>.</p>
        </div>
      </details>
    </div>

    <Dialog v-model:open="open">
      <DialogContent class="max-w-[480px] gap-3 p-4 shadow-pop sm:max-w-[480px]">
        <DialogTitle class="text-[14px] font-semibold">{{ created ? 'Token created' : 'New MCP token' }}</DialogTitle>
        <DialogDescription class="sr-only">Create a personal access token for MCP clients such as Claude Code</DialogDescription>

        <div v-if="created" class="space-y-3 text-xs">
          <p class="text-muted-foreground">Copy it now — it won't be shown again.</p>
          <div class="flex items-center gap-2">
            <code class="min-w-0 flex-1 truncate rounded-md bg-muted px-2 py-1.5 text-[11px]">{{ created }}</code>
            <Button size="sm" variant="outline" class="h-7 text-xs" @click="copy(created, 'token')">
              <component :is="copied === 'token' ? Check : Copy" class="size-3.5" /> Copy
            </Button>
          </div>
          <p class="text-muted-foreground">Connect Claude Code (run in a terminal):</p>
          <div class="relative">
            <pre class="overflow-x-auto whitespace-pre-wrap break-all rounded-md bg-muted p-2 pr-16 text-[11px]">{{ command(created) }}</pre>
            <Button size="sm" variant="outline" class="absolute top-1.5 right-1.5 h-6 px-2 text-[11px]" @click="copy(command(created), 'cmd')">
              <component :is="copied === 'cmd' ? Check : Copy" class="size-3" /> Copy
            </Button>
          </div>
          <p class="text-faint">Then run <code>claude mcp list</code> or <code>/mcp</code> in Claude Code to check the connection, and try “Show the board”.</p>
          <div class="flex justify-end"><Button size="sm" class="h-7 text-xs" @click="open = false">Done</Button></div>
        </div>

        <form v-else class="space-y-4 text-xs" @submit.prevent="create">
          <label class="block space-y-1">
            <span class="text-muted-foreground">Name</span>
            <input v-model="form.name" maxlength="80" class="h-8 w-full rounded-md border bg-transparent px-2.5 text-[13px] outline-none focus:border-ring" placeholder="e.g. Claude Code on my laptop" />
          </label>

          <fieldset class="space-y-1.5">
            <legend class="mb-1 font-medium">Projects</legend>
            <label class="flex items-center gap-2"><input v-model="form.projectMode" type="radio" value="all" :class="radio" /> All projects</label>
            <label class="flex items-center gap-2"><input v-model="form.projectMode" type="radio" value="some" :class="radio" /> Specific projects</label>
            <div v-if="form.projectMode === 'some'" class="ml-5 max-h-36 space-y-1 overflow-y-auto rounded-md border p-2">
              <label v-for="p in data.projects" :key="p.id" class="flex items-center gap-2">
                <input type="checkbox" :checked="form.projectIds.includes(p.id)" :class="box" @change="toggle(form.projectIds, p.id)" />
                <span class="truncate">{{ p.name }}</span><span class="text-faint">{{ p.identifier }}</span>
              </label>
              <p v-if="!data.projects.length" class="text-faint">No projects</p>
            </div>
            <label class="flex items-center gap-2 pt-1"><input v-model="form.projectWrite" type="checkbox" :class="box" /> Allow changes (create, move and edit tasks, comment)</label>
          </fieldset>

          <fieldset v-if="isEmployee" class="space-y-1.5">
            <legend class="mb-1 font-medium">Notes</legend>
            <label class="flex items-center gap-2"><input v-model="form.noteMode" type="radio" value="none" :class="radio" /> No notes</label>
            <label class="flex items-center gap-2"><input v-model="form.noteMode" type="radio" value="all" :class="radio" /> All notes</label>
            <label class="flex items-center gap-2"><input v-model="form.noteMode" type="radio" value="some" :class="radio" /> Specific notes</label>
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
            <Button type="submit" size="sm" class="h-7 text-xs" :disabled="!valid || busy">Create token</Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  </section>
</template>
