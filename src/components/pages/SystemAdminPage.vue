<script setup lang="ts">
// Instance admin page (#/admin): every workspace and user on this Arnotes instance, and the database
// backups (list, back up now, download, restore an earlier one or an uploaded file), and the recent
// log lines with level filters (in memory since the last restart). Server:
// server/src/system.rs; who may open it: ARNOTES_ADMIN_EMAILS, else the first account.
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { CloudUpload, Download, HardDrive, Loader2, RefreshCw, RotateCcw, Search, ShieldCheck, TriangleAlert, Upload } from '@lucide/vue'
import { toast } from 'vue-sonner'
import { Button } from '@/components/ui/button'
import { ApiError, get, post } from '@/lib/api'
import { formatBytes } from '@/lib/attachments'
import { confirmDialog } from '@/lib/confirm'
import { timeAgo } from '@/lib/meta'

interface Workspace { id: number; name: string; created_at: string; members: number; projects: number; tasks: number; notes: number }
interface User { id: number; name: string; email: string; last_seen: number | null; admin: boolean; workspaces: { name: string; role: string }[] }
interface Overview {
  workspaces: Workspace[]; users: User[]; database_bytes: number
  backups: { interval_hours: number; keep: number; s3: { bucket: string; endpoint: string } | null; restore_pending: boolean }
}
interface BackupFile { file: string; bytes: number; modified: number; pre_restore: boolean }
interface LogLine { id: number; time: number; level: 'error' | 'warn' | 'info' | 'debug' | 'trace'; target: string; message: string; fields: string }

const overview = ref<Overview | null>(null)
const backups = ref<BackupFile[]>([])
const loadError = ref('')
const busy = ref(false)
const restarting = ref(false)
const restartFailed = ref(false)
const fileInput = ref<HTMLInputElement>()

const ago = (unixSeconds: number) => timeAgo(new Date(unixSeconds * 1000).toISOString())
const message = (e: unknown) => (e instanceof Error ? e.message : String(e))

async function load() {
  try {
    const [o, b] = await Promise.all([get<Overview>('/system/overview'), get<BackupFile[]>('/system/backups')])
    overview.value = o
    backups.value = b
    loadError.value = ''
  } catch (e) {
    loadError.value = e instanceof ApiError && e.status === 403 ? 'Only instance admins can open this page.' : message(e)
  }
}
onMounted(() => { void load(); void loadLogs() })

// ---------- logs ----------
type LogFilter = 'all' | 'warn' | 'error'
const LOG_FILTERS: { value: LogFilter; label: string }[] = [{ value: 'all', label: 'All' }, { value: 'warn', label: 'Warnings & errors' }, { value: 'error', label: 'Errors' }]
const logFilter = ref<LogFilter>('warn')
const logQuery = ref('')
const logs = ref<LogLine[]>([])
const logCounts = ref({ errors: 0, warnings: 0 })
const logsLoading = ref(false)
const moreLogs = ref(false)
const LOG_PAGE = 200
let logSeq = 0
async function loadLogs(older = false) {
  const seq = ++logSeq // a slow answer for the previous filter must not replace this one
  logsLoading.value = true
  const params = new URLSearchParams({ limit: String(LOG_PAGE) })
  if (logFilter.value !== 'all') params.set('level', logFilter.value)
  if (logQuery.value.trim()) params.set('q', logQuery.value.trim())
  if (older && logs.value.length) params.set('before', String(logs.value[logs.value.length - 1].id))
  try {
    const r = await get<{ lines: LogLine[]; errors: number; warnings: number }>(`/system/logs?${params}`)
    if (seq !== logSeq) return
    logs.value = older ? [...logs.value, ...r.lines] : r.lines
    logCounts.value = { errors: r.errors, warnings: r.warnings }
    moreLogs.value = r.lines.length === LOG_PAGE
  } catch (e) { if (seq === logSeq && !loadError.value) toast.error(message(e)) }
  finally { if (seq === logSeq) logsLoading.value = false }
}
let logTimer: ReturnType<typeof setTimeout> | undefined
watch(logFilter, () => loadLogs())
watch(logQuery, () => { clearTimeout(logTimer); logTimer = setTimeout(() => loadLogs(), 250) })
onBeforeUnmount(() => clearTimeout(logTimer))
const clock = (ms: number) => {
  const d = new Date(ms)
  const sameDay = d.toDateString() === new Date().toDateString()
  return (sameDay ? '' : `${d.toLocaleDateString('en-CA')} `) + d.toLocaleTimeString('en-GB', { hour12: false })
}
const LEVEL_CLASS: Record<string, string> = {
  error: 'bg-destructive/15 text-destructive', warn: 'bg-amber-500/15 text-amber-500', info: 'bg-muted text-muted-foreground', debug: 'bg-muted text-faint', trace: 'bg-muted text-faint',
}

const schedule = computed(() => {
  const b = overview.value?.backups
  if (!b) return ''
  const every = b.interval_hours === 0 ? 'Scheduled backups are off' : `Every ${b.interval_hours === 1 ? 'hour' : `${b.interval_hours} hours`}`
  return `${every} · keeps the ${b.keep || 'all'} newest`
})

async function backupNow() {
  busy.value = true
  try {
    const info = await post<{ file: string; uploaded?: boolean }>('/system/backups')
    toast.success(`Backup ${info.file} created`, {
      description: info.uploaded === true ? 'Also uploaded to the S3 bucket.' : info.uploaded === false ? 'The S3 upload failed (see server log).' : undefined,
    })
    await load()
  } catch (e) { toast.error(message(e)) }
  finally { busy.value = false }
}

// ---------- restore ----------
const RESTORE_WARNING = 'Everything in Arnotes is replaced by this backup: all changes made after it are lost. '
  + 'Arnotes saves the current database as a "pre-restore" backup first and then restarts; everyone is briefly disconnected.'

async function restoreBackup(b: BackupFile) {
  const ok = await confirmDialog({ title: `Restore ${b.file}?`, description: RESTORE_WARNING, confirmLabel: 'Restore and restart' })
  if (!ok) return
  await restore(() => post('/system/backups/' + encodeURIComponent(b.file) + '/restore'))
}

function pickUpload() { fileInput.value?.click() }
async function onUploadPicked(e: Event) {
  const input = e.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file) return
  const ok = await confirmDialog({ title: `Restore from "${file.name}"?`, description: RESTORE_WARNING, confirmLabel: 'Upload, restore and restart' })
  if (!ok) return
  await restore(async () => {
    const form = new FormData()
    form.append('file', file, file.name)
    const response = await fetch('/api/system/restore', { method: 'POST', credentials: 'include', body: form })
    if (!response.ok) {
      const body = await response.json().catch(() => ({})) as { error?: string }
      throw new ApiError(body.error ?? (response.status === 413 ? 'That database is too large' : `Upload failed (${response.status})`), response.status)
    }
  })
}

/** Runs the restore request, then waits for the server to come back and reloads the app. */
async function restore(request: () => Promise<unknown>) {
  busy.value = true
  try { await request() } catch (e) { toast.error(message(e)); busy.value = false; return }
  restarting.value = true
  await new Promise(r => setTimeout(r, 2500))
  const deadline = Date.now() + 120_000
  while (Date.now() < deadline) {
    try {
      const res = await fetch('/api/health', { cache: 'no-store' })
      if (res.ok) { location.reload(); return }
    } catch { /* still restarting */ }
    await new Promise(r => setTimeout(r, 1500))
  }
  restartFailed.value = true
}
function reload() { location.reload() }
</script>

<template>
  <div class="flex-1 min-h-0 overflow-y-auto">
    <div class="mx-auto max-w-4xl space-y-8 px-6 py-6">
      <p v-if="loadError" class="rounded-lg border px-3 py-6 text-center text-sm text-muted-foreground">{{ loadError }}</p>
      <p v-else-if="!overview" class="py-6 text-center text-xs text-faint">Loading…</p>

      <template v-else>
        <p class="flex items-center gap-1.5 text-xs text-muted-foreground">
          <ShieldCheck class="size-3.5 text-primary" /> Instance admin · {{ overview.workspaces.length }} workspaces · {{ overview.users.length }} users · database {{ formatBytes(overview.database_bytes) }}
        </p>

        <!-- Backups -->
        <section>
          <div class="mb-3 flex flex-wrap items-center justify-between gap-2">
            <h2 class="text-[13px] font-semibold">Backups</h2>
            <div class="flex items-center gap-2">
              <Button size="sm" variant="outline" class="h-7 gap-1.5 text-xs" :disabled="busy" @click="pickUpload"><Upload class="size-3.5" /> Restore from file…</Button>
              <Button size="sm" class="h-7 gap-1.5 text-xs" :disabled="busy" @click="backupNow">
                <Loader2 v-if="busy && !restarting" class="size-3.5 animate-spin" /><HardDrive v-else class="size-3.5" /> Back up now
              </Button>
            </div>
            <input ref="fileInput" type="file" class="hidden" accept=".db,.sqlite,.sqlite3,application/vnd.sqlite3,application/x-sqlite3" @change="onUploadPicked" />
          </div>
          <div class="mb-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-muted-foreground">
            <span>{{ schedule }}</span>
            <span v-if="overview.backups.s3" class="flex items-center gap-1"><CloudUpload class="size-3" /> Copied to S3 bucket <span class="font-mono">{{ overview.backups.s3.bucket }}</span></span>
            <span v-else class="text-faint">No off-site copy (ARNOTES_BACKUP_S3_* not set)</span>
          </div>
          <p v-if="overview.backups.restore_pending" class="mb-2 flex items-center gap-1.5 text-xs text-amber-500"><TriangleAlert class="size-3.5" /> A restore is waiting for the next restart.</p>
          <div class="divide-y rounded-lg border">
            <div v-for="b in backups" :key="b.file" class="flex items-center gap-3 px-3 py-2">
              <div class="min-w-0 flex-1">
                <p class="truncate font-mono text-xs">{{ b.file }}</p>
                <p class="text-[11px] text-faint">
                  {{ ago(b.modified) }} · {{ formatBytes(b.bytes) }}<template v-if="b.pre_restore"> · saved before a restore (kept)</template>
                </p>
              </div>
              <a :href="`/api/system/backups/${encodeURIComponent(b.file)}`" :download="b.file"
                class="inline-flex h-7 items-center gap-1.5 rounded-md px-2 text-xs text-muted-foreground hover:bg-accent hover:text-foreground" title="Download">
                <Download class="size-3.5" /> Download
              </a>
              <Button size="sm" variant="ghost" class="h-7 gap-1.5 text-xs text-destructive hover:text-destructive" :disabled="busy" @click="restoreBackup(b)">
                <RotateCcw class="size-3.5" /> Restore
              </Button>
            </div>
            <p v-if="!backups.length" class="px-3 py-4 text-center text-xs text-faint">No backups yet — click “Back up now”.</p>
          </div>
        </section>

        <!-- Logs -->
        <section>
          <div class="mb-3 flex flex-wrap items-center justify-between gap-2">
            <h2 class="flex items-center gap-2 text-[13px] font-semibold">
              Logs
              <span v-if="logCounts.errors" class="rounded bg-destructive/15 px-1.5 text-[11px] font-medium text-destructive tabular-nums">{{ logCounts.errors }} errors</span>
              <span v-if="logCounts.warnings" class="rounded bg-amber-500/15 px-1.5 text-[11px] font-medium text-amber-500 tabular-nums">{{ logCounts.warnings }} warnings</span>
            </h2>
            <div class="flex flex-wrap items-center gap-2">
              <nav class="flex items-center rounded-lg bg-muted p-0.5" aria-label="Log level">
                <button v-for="f in LOG_FILTERS" :key="f.value" type="button" :aria-pressed="logFilter === f.value"
                  class="h-6 rounded-md px-2.5 text-xs font-medium text-muted-foreground hover:text-foreground"
                  :class="logFilter === f.value && 'bg-background text-foreground shadow-sm'" @click="logFilter = f.value">{{ f.label }}</button>
              </nav>
              <label class="relative">
                <Search class="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-faint" />
                <input v-model="logQuery" placeholder="Search logs…" aria-label="Search logs" spellcheck="false"
                  class="h-7 w-44 rounded-md border bg-transparent pr-2 pl-7 text-xs outline-none placeholder:text-faint focus:border-ring" />
              </label>
              <Button size="sm" variant="outline" class="h-7 w-7 p-0" title="Refresh" aria-label="Refresh logs" :disabled="logsLoading" @click="loadLogs()">
                <RefreshCw class="size-3.5" :class="logsLoading && 'animate-spin'" />
              </Button>
            </div>
          </div>
          <p class="mb-2 text-[11px] text-faint">The last 2000 lines since the server started, newest first. The full log is in Coolify / <span class="font-mono">docker logs</span>.</p>
          <div class="max-h-[28rem] overflow-y-auto rounded-lg border font-mono text-[11px] leading-relaxed">
            <div v-for="l in logs" :key="l.id" class="flex gap-2 border-b px-3 py-1 last:border-b-0">
              <span class="shrink-0 text-faint tabular-nums">{{ clock(l.time) }}</span>
              <span class="h-fit shrink-0 rounded px-1 text-[10px] font-semibold uppercase" :class="LEVEL_CLASS[l.level]">{{ l.level }}</span>
              <span class="min-w-0 flex-1 break-words">
                <span :class="l.level === 'error' ? 'text-destructive' : 'text-foreground'">{{ l.message }}</span>
                <span v-if="l.fields" class="ml-1.5 text-faint">{{ l.fields }}</span>
              </span>
            </div>
            <p v-if="!logs.length && !logsLoading" class="px-3 py-4 text-center font-sans text-xs text-faint">
              {{ logQuery.trim() ? 'No log lines match.' : logFilter === 'all' ? 'No log lines yet.' : 'Nothing at this level — all good.' }}
            </p>
            <button v-if="moreLogs" type="button" class="w-full px-3 py-2 text-center font-sans text-xs text-muted-foreground hover:bg-accent" :disabled="logsLoading" @click="loadLogs(true)">Load older</button>
          </div>
        </section>

        <!-- Workspaces -->
        <section>
          <h2 class="mb-3 text-[13px] font-semibold">Workspaces</h2>
          <div class="overflow-x-auto rounded-lg border">
            <table class="w-full text-left text-xs">
              <thead class="text-[11px] text-muted-foreground">
                <tr class="border-b"><th class="px-3 py-2 font-medium">Name</th><th class="px-3 py-2 text-right font-medium">Members</th><th class="px-3 py-2 text-right font-medium">Projects</th>
                  <th class="px-3 py-2 text-right font-medium">Tasks</th><th class="px-3 py-2 text-right font-medium">Notes</th><th class="px-3 py-2 font-medium">Created</th></tr>
              </thead>
              <tbody class="divide-y">
                <tr v-for="w in overview.workspaces" :key="w.id">
                  <td class="px-3 py-2 font-medium">{{ w.name }}</td>
                  <td class="px-3 py-2 text-right tabular-nums">{{ w.members }}</td>
                  <td class="px-3 py-2 text-right tabular-nums">{{ w.projects }}</td>
                  <td class="px-3 py-2 text-right tabular-nums">{{ w.tasks }}</td>
                  <td class="px-3 py-2 text-right tabular-nums">{{ w.notes }}</td>
                  <td class="px-3 py-2 text-muted-foreground">{{ timeAgo(w.created_at) }}</td>
                </tr>
              </tbody>
            </table>
          </div>
        </section>

        <!-- Users -->
        <section>
          <h2 class="mb-3 text-[13px] font-semibold">Users</h2>
          <div class="overflow-x-auto rounded-lg border">
            <table class="w-full text-left text-xs">
              <thead class="text-[11px] text-muted-foreground">
                <tr class="border-b"><th class="px-3 py-2 font-medium">Name</th><th class="px-3 py-2 font-medium">Email</th><th class="px-3 py-2 font-medium">Workspaces</th><th class="px-3 py-2 font-medium">Last active</th></tr>
              </thead>
              <tbody class="divide-y">
                <tr v-for="u in overview.users" :key="u.id">
                  <td class="px-3 py-2 font-medium">
                    {{ u.name }}<span v-if="u.admin" class="ml-1.5 rounded bg-primary/15 px-1 py-px text-[10px] font-medium text-primary">admin</span>
                  </td>
                  <td class="px-3 py-2 text-muted-foreground">{{ u.email }}</td>
                  <td class="px-3 py-2 text-muted-foreground">
                    <template v-if="u.workspaces.length">{{ u.workspaces.map(w => `${w.name} (${w.role})`).join(', ') }}</template>
                    <span v-else class="text-faint">none</span>
                  </td>
                  <td class="px-3 py-2 text-muted-foreground">{{ u.last_seen ? ago(u.last_seen) : '—' }}</td>
                </tr>
              </tbody>
            </table>
          </div>
        </section>
      </template>
    </div>

    <!-- Restarting after a restore -->
    <div v-if="restarting" class="fixed inset-0 z-50 grid place-items-center bg-background/80 backdrop-blur-sm" role="alertdialog" aria-live="assertive">
      <div class="max-w-sm rounded-xl border bg-popover p-6 text-center shadow-lg">
        <template v-if="!restartFailed">
          <Loader2 class="mx-auto size-6 animate-spin text-primary" />
          <p class="mt-3 font-medium">Restoring the backup…</p>
          <p class="mt-1 text-xs text-muted-foreground">Arnotes is restarting. This page reloads when it is back.</p>
        </template>
        <template v-else>
          <TriangleAlert class="mx-auto size-6 text-destructive" />
          <p class="mt-3 font-medium">Arnotes didn't come back yet</p>
          <p class="mt-1 text-xs text-muted-foreground">The restore is applied on the next start. Check that the server restarted (Coolify), then reload.</p>
          <Button size="sm" class="mt-4 h-8 text-xs" @click="reload">Reload</Button>
        </template>
      </div>
    </div>
  </div>
</template>
