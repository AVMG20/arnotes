<script setup lang="ts">
// Workspace settings → AI (Admins): OpenRouter key (write-only; shown as …abcd), model picker fed by
// `/api/workspace/ai/models?q=`, reasoning level and the "Improve text" prompt (server/src/ai_settings.rs).
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import { Check, ChevronsUpDown, ExternalLink, KeyRound, Loader2, RotateCcw, Search, Sparkles, TriangleAlert } from '@lucide/vue'
import { toast } from 'vue-sonner'
import { Button } from '@/components/ui/button'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { ApiError, get, put } from '@/lib/api'
import { confirmDialog } from '@/lib/confirm'
import { reloadAiConfig } from '@/lib/editor/ai'

interface AiSettings {
  has_key: boolean
  key_hint: string | null
  model: string | null
  effective_model: string | null
  default_model: string
  /** OpenRouter reasoning effort; null = off (default). */
  reasoning: string | null
  reasoning_levels: string[]
  improve_prompt: string
  default_improve_prompt: string
  source: 'workspace' | 'env' | 'none'
}
/** Prices: USD per 1M input (prompt) / output (completion) tokens; null = unknown or variable. */
interface ModelInfo { id: string; name: string; context_length: number | null; input_price: number | null; output_price: number | null }

const settings = ref<AiSettings | null>(null)
const loadError = ref('')
const saving = ref(false)
const keyDraft = ref('')
const replacingKey = ref(false)
const modelDraft = ref<string | null>(null)
const reasoningDraft = ref<string | null>(null)
const promptDraft = ref('')
const keyInput = ref<HTMLInputElement>()

function apply(s: AiSettings) {
  settings.value = s
  keyDraft.value = ''
  replacingKey.value = !s.has_key
  modelDraft.value = s.model
  reasoningDraft.value = s.reasoning
  promptDraft.value = s.improve_prompt
}
onMounted(async () => {
  try { apply(await get<AiSettings>('/workspace/ai')) } catch (e) { loadError.value = e instanceof Error ? e.message : String(e) }
})

const keyDirty = computed(() => replacingKey.value && !!keyDraft.value.trim())
const modelDirty = computed(() => !!settings.value && modelDraft.value !== settings.value.model)
const reasoningDirty = computed(() => !!settings.value && reasoningDraft.value !== settings.value.reasoning)
const promptDirty = computed(() => !!settings.value && promptDraft.value.trim() !== settings.value.improve_prompt.trim())
const dirty = computed(() => keyDirty.value || modelDirty.value || reasoningDirty.value || promptDirty.value)
const REASONING_LABELS: Record<string, string> = { minimal: 'Minimal', low: 'Low', medium: 'Medium', high: 'High', xhigh: 'Extra high' }
const reasoningOptions = computed(() => [
  { value: null as string | null, label: 'Off' },
  ...(settings.value?.reasoning_levels ?? []).map(l => ({ value: l as string | null, label: REASONING_LABELS[l] ?? l })),
])
const promptIsDefault = computed(() => !!settings.value && promptDraft.value.trim() === settings.value.default_improve_prompt)

async function save(body?: Record<string, unknown>) {
  const s = settings.value
  if (!s) return
  const payload: Record<string, unknown> = body ?? {}
  if (!body) {
    if (keyDirty.value) payload.api_key = keyDraft.value.trim()
    if (modelDirty.value) payload.model = modelDraft.value
    if (reasoningDirty.value) payload.reasoning = reasoningDraft.value
    if (promptDirty.value) payload.improve_prompt = promptIsDefault.value ? null : promptDraft.value.trim()
  }
  if (!Object.keys(payload).length) return
  saving.value = true
  try {
    apply(await put<AiSettings>('/workspace/ai', payload))
    reloadAiConfig()
    toast.success(body && 'api_key' in body && body.api_key === null ? 'API key removed' : 'AI settings saved')
  } catch (e) {
    toast.error(e instanceof ApiError ? e.message : 'Could not save the AI settings')
  } finally { saving.value = false }
}
function replaceKey() {
  replacingKey.value = true
  keyDraft.value = ''
  nextTick(() => keyInput.value?.focus())
}
function cancelReplace() {
  replacingKey.value = !settings.value?.has_key
  keyDraft.value = ''
}
async function removeKey() {
  const ok = await confirmDialog({
    title: 'Remove the OpenRouter key?',
    description: settings.value?.source === 'workspace' ? 'AI falls back to the server’s key if one is configured, otherwise it is turned off for this workspace.' : undefined,
    confirmLabel: 'Remove key',
  })
  if (ok) await save({ api_key: null })
}
function resetPrompt() { if (settings.value) promptDraft.value = settings.value.default_improve_prompt }

const status = computed(() => {
  const s = settings.value
  if (!s) return null
  if (s.source === 'workspace') return { tone: 'ok', text: `AI enabled via the workspace key · ${s.effective_model}` }
  if (s.source === 'env') return { tone: 'ok', text: `AI enabled via the server’s key · ${s.effective_model}` }
  return { tone: 'off', text: 'AI is disabled — add an OpenRouter key to enable it' }
})

// ---------- model picker ----------
const pickerOpen = ref(false)
const query = ref('')
const models = ref<ModelInfo[]>([])
const modelsLoading = ref(false)
const modelsError = ref('')
const active = ref(0)
const searchInput = ref<HTMLInputElement>()
let timer: ReturnType<typeof setTimeout> | undefined
let seq = 0
async function loadModels() {
  const id = ++seq
  modelsLoading.value = true
  try {
    const list = await get<ModelInfo[]>(`/workspace/ai/models?q=${encodeURIComponent(query.value.trim())}`)
    if (id !== seq) return
    models.value = list
    modelsError.value = ''
    active.value = 0
  } catch (e) {
    if (id !== seq) return
    models.value = []
    modelsError.value = e instanceof Error ? e.message : String(e)
  } finally { if (id === seq) modelsLoading.value = false }
}
watch(pickerOpen, open => {
  if (!open) return
  query.value = ''
  void loadModels()
  nextTick(() => searchInput.value?.focus())
})
watch(query, () => {
  clearTimeout(timer)
  timer = setTimeout(loadModels, 200)
})
const MODEL_ID = /^[a-z0-9._-]+\/[A-Za-z0-9._:-]+$/
/** Rows: "Default", the matches, and a typed id that isn't in the list. */
const rows = computed(() => {
  const q = query.value.trim()
  const out: { id: string | null; name: string; context?: number | null; price?: string; custom?: boolean }[] = []
  if (!q) out.push({ id: null, name: `Default (${settings.value?.default_model ?? 'openai/gpt-4o-mini'})` })
  for (const m of models.value) out.push({ id: m.id, name: m.name, context: m.context_length, price: priceLabel(m) })
  if (q && MODEL_ID.test(q) && !models.value.some(m => m.id === q)) out.push({ id: q, name: `Use “${q}”`, custom: true })
  return out
})
function pick(id: string | null) {
  modelDraft.value = id
  pickerOpen.value = false
}
function onSearchKey(e: KeyboardEvent) {
  const n = rows.value.length
  if (!n) return
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault()
    active.value = (active.value + (e.key === 'ArrowDown' ? 1 : -1) + n) % n
    nextTick(() => document.querySelector('[data-model-row][aria-selected="true"]')?.scrollIntoView({ block: 'nearest' }))
  } else if (e.key === 'Enter') {
    e.preventDefault()
    const row = rows.value[Math.min(active.value, n - 1)]
    if (row) pick(row.id)
  }
}
const usd = (n: number) => `$${n < 0.1 ? +n.toPrecision(2) : +n.toFixed(2)}`
/** "$0.15 in · $0.60 out" (per 1M tokens), "Free", or '' when OpenRouter gives no fixed price. */
function priceLabel(m: ModelInfo) {
  const { input_price: i, output_price: o } = m
  if (i == null && o == null) return ''
  if (i === 0 && o === 0) return 'Free'
  return [i != null && `${usd(i)} in`, o != null && `${usd(o)} out`].filter(Boolean).join(' · ')
}
function contextLabel(n: number | null | undefined) {
  if (!n) return ''
  return n >= 1_000_000 ? `${Math.round(n / 100_000) / 10}M ctx` : `${Math.round(n / 1000)}k ctx`
}
</script>

<template>
  <section>
    <h2 class="mb-3 flex items-center gap-1.5 text-[13px] font-semibold"><Sparkles class="size-3.5 text-primary" /> AI</h2>
    <div class="rounded-lg border">
      <div v-if="!settings" class="px-3 py-6 text-center text-xs" :class="loadError ? 'text-destructive' : 'text-faint'">{{ loadError || 'Loading…' }}</div>
      <template v-else>
        <div class="flex items-center gap-2 border-b px-3 py-2 text-xs" :class="status?.tone === 'ok' ? 'text-foreground' : 'text-muted-foreground'" aria-live="polite">
          <span class="size-2 shrink-0 rounded-full" :class="status?.tone === 'ok' ? 'bg-emerald-500' : 'bg-muted-foreground/40'" />
          <span class="min-w-0 truncate">{{ status?.text }}</span>
        </div>

        <div class="space-y-4 p-3">
          <!-- Key -->
          <div>
            <div class="mb-1.5 flex items-center justify-between gap-2">
              <label for="ai-key" class="text-xs text-muted-foreground">OpenRouter API key</label>
              <a href="https://openrouter.ai/keys" target="_blank" rel="noopener noreferrer" class="flex items-center gap-1 text-[11px] text-muted-foreground hover:text-foreground">
                Get a key at openrouter.ai/keys <ExternalLink class="size-3" />
              </a>
            </div>
            <div v-if="settings.has_key && !replacingKey" class="flex items-center gap-2">
              <div class="flex h-8 flex-1 items-center gap-2 rounded-md border bg-muted/30 px-2.5 text-[13px]">
                <KeyRound class="size-3.5 text-muted-foreground" /><span class="font-mono tracking-wider">••••••••{{ settings.key_hint?.replace('…', '') }}</span>
              </div>
              <Button size="sm" variant="outline" class="h-8 text-xs" @click="replaceKey">Replace</Button>
              <Button size="sm" variant="outline" class="h-8 text-xs text-destructive hover:text-destructive" :disabled="saving" @click="removeKey">Remove</Button>
            </div>
            <div v-else class="flex items-center gap-2">
              <input id="ai-key" ref="keyInput" v-model="keyDraft" type="password" autocomplete="off" spellcheck="false" maxlength="200" placeholder="sk-or-v1-…"
                class="h-8 flex-1 rounded-md border bg-transparent px-2.5 font-mono text-[13px] outline-none placeholder:text-faint focus:border-ring"
                @keydown.enter.prevent="save()" />
              <Button v-if="settings.has_key" size="sm" variant="ghost" class="h-8 text-xs" @click="cancelReplace">Cancel</Button>
            </div>
            <p class="mt-1 text-[11px] text-faint">Stored on the server and only used for this workspace. It is never shown again.</p>
          </div>

          <!-- Model -->
          <div>
            <label class="mb-1.5 block text-xs text-muted-foreground">Model</label>
            <Popover v-model:open="pickerOpen">
              <PopoverTrigger as-child>
                <button type="button" class="flex h-8 w-full items-center gap-2 rounded-md border px-2.5 text-left text-[13px] hover:bg-accent/50" aria-label="Choose a model">
                  <span v-if="modelDraft" class="min-w-0 flex-1 truncate font-mono text-xs">{{ modelDraft }}</span>
                  <span v-else class="min-w-0 flex-1 truncate text-muted-foreground">Default <span class="font-mono text-xs">({{ settings.default_model }})</span></span>
                  <ChevronsUpDown class="size-3.5 shrink-0 text-faint" />
                </button>
              </PopoverTrigger>
              <PopoverContent align="start" class="w-(--reka-popover-trigger-width) min-w-80 p-0">
                <div class="flex items-center gap-2 border-b px-2.5">
                  <Search class="size-3.5 shrink-0 text-faint" />
                  <input ref="searchInput" v-model="query" class="h-9 min-w-0 flex-1 bg-transparent text-[13px] outline-none placeholder:text-faint" placeholder="Search models (e.g. claude, gpt-4o, llama)…"
                    role="combobox" aria-autocomplete="list" aria-controls="ai-model-list" :aria-expanded="true" @keydown="onSearchKey" />
                  <Loader2 v-if="modelsLoading" class="size-3.5 shrink-0 animate-spin text-faint" />
                </div>
                <div id="ai-model-list" class="max-h-72 overflow-y-auto p-1" role="listbox" aria-label="Models">
                  <p v-if="modelsError" class="flex items-start gap-1.5 px-2 py-3 text-xs text-destructive"><TriangleAlert class="mt-px size-3.5 shrink-0" /> {{ modelsError }}</p>
                  <button v-for="(row, i) in rows" :key="row.id ?? 'default'" type="button" role="option" data-model-row :aria-selected="i === active"
                    class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left" :class="i === active ? 'bg-accent text-foreground' : 'text-muted-foreground'"
                    @mouseenter="active = i" @click="pick(row.id)">
                    <Check class="size-3.5 shrink-0" :class="modelDraft === row.id ? 'text-primary' : 'invisible'" />
                    <span class="min-w-0 flex-1">
                      <span class="block truncate text-[13px] text-foreground">{{ row.name }}</span>
                      <span v-if="row.id && !row.custom" class="block truncate font-mono text-[11px] text-faint">{{ row.id }}</span>
                    </span>
                    <span v-if="row.price || row.context" class="shrink-0 text-right text-[11px] text-faint tabular-nums">
                      <span v-if="row.price" class="block text-muted-foreground" title="USD per 1M tokens (input · output)">{{ row.price }}</span>
                      <span v-if="row.context" class="block">{{ contextLabel(row.context) }}</span>
                    </span>
                  </button>
                  <p v-if="!modelsLoading && !modelsError && !models.length && query.trim()" class="px-2 py-3 text-center text-xs text-faint">No models match “{{ query.trim() }}”</p>
                </div>
                <p v-if="models.length" class="border-t px-3 py-1.5 text-[11px] text-faint">Prices in USD per 1M tokens (input · output), from OpenRouter.</p>
              </PopoverContent>
            </Popover>
            <p v-if="settings.source === 'env' && !settings.has_key" class="mt-1 text-[11px] text-faint">The model applies once a workspace key is set; the server key uses its own model.</p>
          </div>

          <!-- Reasoning -->
          <div>
            <label class="mb-1.5 block text-xs text-muted-foreground">Reasoning</label>
            <nav class="flex w-fit flex-wrap items-center rounded-lg bg-muted p-0.5" aria-label="Reasoning">
              <button v-for="o in reasoningOptions" :key="o.value ?? 'off'" type="button" :aria-pressed="reasoningDraft === o.value"
                class="h-6 rounded-md px-2.5 text-xs font-medium text-muted-foreground hover:text-foreground"
                :class="reasoningDraft === o.value && 'bg-background text-foreground shadow-sm'" @click="reasoningDraft = o.value">{{ o.label }}</button>
            </nav>
            <p class="mt-1 text-[11px] text-faint">How much the model thinks before it writes. Off is fastest and enough for improving text; models that can't turn it off use Low automatically. Higher levels are slower and cost more, and may time out on long thinking.</p>
          </div>

          <!-- Improve prompt -->
          <div>
            <div class="mb-1.5 flex items-center justify-between gap-2">
              <label for="ai-improve" class="text-xs text-muted-foreground">“Improve” prompt</label>
              <button type="button" class="flex items-center gap-1 text-[11px] text-muted-foreground hover:text-foreground disabled:opacity-40" :disabled="promptIsDefault" @click="resetPrompt">
                <RotateCcw class="size-3" /> Reset to default
              </button>
            </div>
            <textarea id="ai-improve" v-model="promptDraft" rows="4" maxlength="4000"
              class="block w-full resize-y rounded-md border bg-transparent px-2.5 py-2 text-[13px] leading-relaxed outline-none focus:border-ring" />
            <p class="mt-1 text-[11px] text-faint">Used as the system prompt when someone selects text in a note or task and clicks Improve; the selected text is sent as the message.</p>
          </div>

          <div class="flex justify-end">
            <Button size="sm" class="h-8 text-xs" :disabled="!dirty || saving" @click="save()">
              <Loader2 v-if="saving" class="size-3.5 animate-spin" /> Save
            </Button>
          </div>
        </div>
      </template>
    </div>
  </section>
</template>
