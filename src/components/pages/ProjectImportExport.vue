<script setup lang="ts">
import { computed, onUnmounted, reactive, ref, watch } from 'vue'
import { toast } from 'vue-sonner'
import { AlertCircle, Braces, CheckCircle2, FileDown, FileSpreadsheet, FileUp } from '@lucide/vue'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import WorkspaceSelect from '@/components/WorkspaceSelect.vue'
import { exportProject, importCsv } from '@/stores/transfer'
import type { ImportMapping, ImportReport } from '@/stores/transfer'
import { canEditProject, fieldsFor, refresh } from '@/stores/workspace'

/** Project settings → Import / Export. Export downloads CSV/JSON; import parses on the server (preview + mapping + dry run). */
const props = defineProps<{ projectId: number }>()
const canImport = computed(() => canEditProject(props.projectId))
const MAX_BYTES = 900_000 // JSON body limit is 1 MB

const fileInput = ref<HTMLInputElement>()
const dialog = ref(false)
const fileName = ref('')
const csv = ref('')
const parsed = ref<ImportReport | null>(null)
const check = ref<ImportReport | null>(null)
const result = ref<ImportReport | null>(null)
const checking = ref(false)
const busy = ref(false)
const createLabels = ref(true)

const TARGETS = [
  { key: 'title', label: 'Title', required: true },
  { key: 'description', label: 'Description' },
  { key: 'status', label: 'Status (state name)' },
  { key: 'priority', label: 'Priority' },
  { key: 'assignee', label: 'Assignee (email)' },
  { key: 'start_date', label: 'Start date (YYYY-MM-DD)' },
  { key: 'due_date', label: 'Due date (YYYY-MM-DD)' },
  { key: 'labels', label: 'Labels (comma separated)' },
] as const
type TargetKey = (typeof TARGETS)[number]['key']
const map = reactive<Record<TargetKey, number | null>>({ title: null, description: null, status: null, priority: null, assignee: null, start_date: null, due_date: null, labels: null })
const fieldMap = reactive<Record<string, number | null>>({})
const projectFields = computed(() => fieldsFor(props.projectId))
const columnOptions = computed(() => [
  { value: null as number | null, label: "Don't import" },
  ...(parsed.value?.columns ?? []).map((c, i) => ({ value: i as number | null, label: c || `Column ${i + 1}` })),
])

function reset() { parsed.value = check.value = result.value = null; csv.value = fileName.value = '' }
function applySuggested(s: ImportMapping) {
  for (const t of TARGETS) map[t.key] = s[t.key] ?? null
  for (const f of projectFields.value) fieldMap[String(f.id)] = s.fields?.[String(f.id)] ?? null
}
function currentMapping(): ImportMapping | null {
  if (map.title == null) return null
  const m: ImportMapping = { fields: {} }
  for (const t of TARGETS) if (map[t.key] != null) m[t.key] = map[t.key]
  for (const [id, col] of Object.entries(fieldMap)) if (col != null) m.fields[id] = col
  return m
}

async function onFile(e: Event) {
  const input = e.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file) return
  if (file.size > MAX_BYTES) { toast.error('That file is too large (max ~900 KB and 5,000 rows). Split it and import in parts.'); return }
  try {
    const text = await file.text()
    const report = await importCsv(props.projectId, text)
    reset()
    csv.value = text; fileName.value = file.name; parsed.value = report
    applySuggested(report.suggested)
    dialog.value = true
    schedule(0)
  } catch (err) { toast.error(err instanceof Error ? err.message : String(err)) }
}

// Every mapping change re-validates server-side (dry run) so problems show before importing.
let timer: ReturnType<typeof setTimeout> | undefined
let seq = 0
function schedule(delay = 350) {
  clearTimeout(timer)
  const mapping = currentMapping()
  const s = ++seq // a check of the previous mapping still on its way no longer counts
  if (!parsed.value || !mapping) { check.value = null; checking.value = false; return }
  checking.value = true // also while waiting: the shown result is of another mapping
  timer = setTimeout(async () => {
    try { const r = await importCsv(props.projectId, csv.value, { mapping, dryRun: true, createLabels: createLabels.value }); if (s === seq) check.value = r }
    catch (err) { if (s === seq) { check.value = null; toast.error(err instanceof Error ? err.message : String(err)) } }
    finally { if (s === seq) checking.value = false }
  }, delay)
}
watch([map, fieldMap, createLabels], () => schedule(), { deep: true })
onUnmounted(() => clearTimeout(timer))

async function runImport() {
  const mapping = currentMapping()
  if (!mapping || busy.value) return
  busy.value = true
  try {
    result.value = await importCsv(props.projectId, csv.value, { mapping, createLabels: createLabels.value })
    await refresh()
    toast.success(`Imported ${result.value.created} task${result.value.created === 1 ? '' : 's'}`)
  } catch (err) { toast.error(err instanceof Error ? err.message : String(err)) }
  finally { busy.value = false }
}
function close() { dialog.value = false }
watch(dialog, v => { if (!v) { clearTimeout(timer); seq++; reset() } })

const mappedTo = (col: number) => {
  const names: string[] = TARGETS.filter(t => map[t.key] === col).map(t => t.label.split(' (')[0])
  for (const f of projectFields.value) if (fieldMap[String(f.id)] === col) names.push(f.name)
  return names
}
const okCount = computed(() => check.value?.created ?? 0)
</script>

<template>
  <div class="space-y-6">
    <section class="space-y-2.5">
      <h3 class="text-[13px] font-semibold">Export</h3>
      <p class="text-xs text-muted-foreground">Download every task of this project (trashed tasks and private notes are left out). Cells that start with <code class="font-mono">= + - @</code> are prefixed with a quote so spreadsheets never run them as formulas.</p>
      <div class="flex flex-wrap gap-2">
        <Button size="sm" variant="outline" class="gap-1.5" @click="exportProject(projectId, 'csv')"><FileDown class="size-3.5" /> Download CSV</Button>
        <Button size="sm" variant="outline" class="gap-1.5" @click="exportProject(projectId, 'json')"><Braces class="size-3.5" /> Download JSON</Button>
      </div>
    </section>

    <section class="space-y-2.5 border-t pt-5">
      <h3 class="text-[13px] font-semibold">Import from CSV</h3>
      <p v-if="!canImport" class="text-xs text-muted-foreground">You need edit access to this project to import tasks.</p>
      <template v-else>
        <p class="text-xs text-muted-foreground">
          Bring in tasks from a spreadsheet: a header row plus one task per row (up to 5,000). You choose which column is the title, status, assignee and so on
          on the next step — nothing is created until you confirm. Files exported from Arnotes import as they are.
        </p>
        <input ref="fileInput" type="file" class="hidden" accept=".csv,.tsv,.txt,text/csv,text/plain" @change="onFile" />
        <Button size="sm" variant="outline" class="gap-1.5" @click="fileInput?.click()"><FileUp class="size-3.5" /> Choose CSV file…</Button>
      </template>
    </section>
  </div>

  <Dialog v-model:open="dialog">
    <DialogContent class="max-h-[90vh] max-w-2xl gap-3 overflow-y-auto sm:max-w-2xl" @interact-outside.prevent>
      <DialogTitle class="flex items-center gap-2"><FileSpreadsheet class="size-4 text-muted-foreground" /> Import tasks</DialogTitle>
      <DialogDescription>{{ fileName }} · {{ parsed?.total ?? 0 }} row{{ parsed?.total === 1 ? '' : 's' }}</DialogDescription>

      <!-- Result -->
      <template v-if="result">
        <div class="flex items-start gap-2.5 rounded-lg border bg-muted/40 p-3 text-[13px]">
          <CheckCircle2 class="mt-0.5 size-4 shrink-0 text-emerald-500" />
          <div>
            <p class="font-medium">Created {{ result.created }} task{{ result.created === 1 ? '' : 's' }}<template v-if="result.skipped">, skipped {{ result.skipped }}</template></p>
            <p v-if="result.labels_created" class="text-xs text-muted-foreground">{{ result.labels_created }} new label{{ result.labels_created === 1 ? '' : 's' }} created.</p>
          </div>
        </div>
        <div v-if="result.errors.length" class="max-h-48 overflow-y-auto rounded-lg border">
          <p class="border-b bg-muted/40 px-3 py-1.5 text-[11px] font-medium text-muted-foreground">Skipped rows</p>
          <div v-for="e in result.errors" :key="e.row" class="flex gap-2 border-b px-3 py-1.5 text-xs last:border-b-0"><span class="w-12 shrink-0 tabular-nums text-faint">Row {{ e.row }}</span><span>{{ e.message }}</span></div>
          <p v-if="result.skipped > result.errors.length" class="px-3 py-1.5 text-[11px] text-faint">…and {{ result.skipped - result.errors.length }} more.</p>
        </div>
        <DialogFooter><Button size="sm" @click="close">Done</Button></DialogFooter>
      </template>

      <!-- Mapping + preview -->
      <template v-else-if="parsed">
        <div class="grid grid-cols-[minmax(0,10rem)_1fr] items-center gap-x-3 gap-y-1.5">
          <template v-for="t in TARGETS" :key="t.key">
            <span class="truncate text-xs text-muted-foreground">{{ t.label }}<span v-if="'required' in t" class="text-destructive"> *</span></span>
            <WorkspaceSelect v-model="map[t.key]" :options="columnOptions" :label="t.label" />
          </template>
          <template v-for="f in projectFields" :key="f.id">
            <span class="truncate text-xs text-muted-foreground" :title="f.name">{{ f.name }}</span>
            <WorkspaceSelect v-model="fieldMap[String(f.id)]" :options="columnOptions" :label="f.name" />
          </template>
        </div>

        <div class="overflow-x-auto rounded-lg border">
          <table class="w-full text-left text-xs">
            <thead>
              <tr class="border-b bg-muted/40">
                <th v-for="(c, i) in parsed.columns" :key="i" class="whitespace-nowrap px-2.5 py-1.5 font-medium">
                  {{ c || `Column ${i + 1}` }}
                  <span v-if="mappedTo(i).length" class="ml-1 rounded bg-primary/15 px-1 py-px text-[10px] font-medium text-primary">{{ mappedTo(i).join(', ') }}</span>
                </th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="(row, r) in parsed.sample" :key="r" class="border-b last:border-b-0">
                <td v-for="(_, i) in parsed.columns" :key="i" class="max-w-52 truncate px-2.5 py-1.5 text-muted-foreground">{{ row[i] }}</td>
              </tr>
            </tbody>
          </table>
        </div>
        <p v-if="parsed.total > parsed.sample.length" class="-mt-1.5 text-[11px] text-faint">Showing the first {{ parsed.sample.length }} of {{ parsed.total }} rows.</p>

        <label class="flex items-center justify-between gap-3 text-xs text-muted-foreground">
          Create labels that don't exist yet
          <Switch v-model="createLabels" />
        </label>

        <!-- Server-side validation (dry run) -->
        <div class="rounded-lg border p-3 text-[13px]" aria-live="polite">
          <p v-if="map.title == null" class="flex items-center gap-2 text-muted-foreground"><AlertCircle class="size-4" /> Choose the column that holds the task title.</p>
          <p v-else-if="!check" class="text-muted-foreground">Checking…</p>
          <template v-else>
            <p class="flex items-center gap-2 font-medium">
              <CheckCircle2 class="size-4 text-emerald-500" /> {{ okCount }} task{{ okCount === 1 ? '' : 's' }} will be created<span v-if="checking" class="font-normal text-faint">· checking…</span>
            </p>
            <p v-if="check.skipped" class="mt-0.5 flex items-center gap-2 text-amber-500"><AlertCircle class="size-4" /> {{ check.skipped }} row{{ check.skipped === 1 ? '' : 's' }} will be skipped</p>
            <div v-if="check.errors.length" class="mt-2 max-h-40 overflow-y-auto rounded border">
              <div v-for="e in check.errors" :key="e.row" class="flex gap-2 border-b px-2.5 py-1 text-xs last:border-b-0"><span class="w-12 shrink-0 tabular-nums text-faint">Row {{ e.row }}</span><span>{{ e.message }}</span></div>
              <p v-if="check.skipped > check.errors.length" class="px-2.5 py-1 text-[11px] text-faint">…and {{ check.skipped - check.errors.length }} more.</p>
            </div>
          </template>
        </div>

        <DialogFooter>
          <Button variant="ghost" size="sm" @click="close">Cancel</Button>
          <Button size="sm" :disabled="busy || checking || !check || okCount === 0" @click="runImport">Import {{ okCount }} task{{ okCount === 1 ? '' : 's' }}</Button>
        </DialogFooter>
      </template>
    </DialogContent>
  </Dialog>
</template>
