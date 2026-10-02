// AI client for the editor (backend: server/src/ai.rs, docs/openapi.yml → AI).
//   GET  /api/ai/config → {enabled, model}   per workspace (workspace OpenRouter key → server env → off);
//                                             fetched once, refetched on workspace switch / settings change
//   POST /api/ai/stream {action: 'improve', text} → text/plain stream of Markdown
import { ref, watch } from 'vue'
import { onServerEvent } from '@/stores/realtime'
import { data } from '@/stores/workspace'

export interface AiRequest { action: 'improve'; text: string }

// ---------- config ----------
export const aiConfig = ref<{ enabled: boolean; model: string | null } | null>(null)
let configRequest: Promise<void> | null = null

/** Loads `/api/ai/config` once; failures (old server, offline) count as disabled. */
export function loadAiConfig(): Promise<void> {
  configRequest ??= fetch('/api/ai/config', { credentials: 'include' })
    .then(async res => {
      const body = res.ok ? await res.json() as { enabled?: boolean; model?: string | null } : null
      aiConfig.value = { enabled: !!body?.enabled, model: body?.model ?? null }
    })
    .catch(() => { aiConfig.value = { enabled: false, model: null } })
  return configRequest
}

/** Refetches the config (workspace switched, AI settings saved) — only if it was loaded before. */
export function reloadAiConfig() {
  if (!configRequest) return
  configRequest = null
  void loadAiConfig()
}
watch(() => data.value.group.id, (id, old) => { if (id !== old) reloadAiConfig() })
onServerEvent(m => { if (m.type === 'ai_config_changed') reloadAiConfig() })

// ---------- streaming ----------
export class AiError extends Error {
  constructor(message: string, public status = 0) { super(message) }
}

/**
 * Streams one AI request. `onText` gets the accumulated Markdown after each chunk. Resolves with the
 * full text; rejects with `AiError` (or an `AbortError` DOMException when `signal` aborts).
 */
export async function streamAi(body: AiRequest, onText: (text: string) => void, signal?: AbortSignal): Promise<string> {
  const response = await fetch('/api/ai/stream', {
    method: 'POST',
    credentials: 'include',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
    signal,
  })
  if (!response.ok) {
    const error = await response.json().catch(() => null) as { error?: string } | null
    const fallback = response.status === 429 ? 'Too many AI requests — wait a moment and retry.'
      : response.status === 503 ? 'AI is not configured for this workspace.'
        : response.status === 403 ? 'AI is not available for your account.'
          : `AI request failed (${response.status})`
    throw new AiError(error?.error || fallback, response.status)
  }
  if (!response.body) throw new AiError('The AI response could not be streamed.')
  const reader = response.body.getReader()
  const decoder = new TextDecoder()
  let text = ''
  try {
    for (;;) {
      const { done, value } = await reader.read()
      if (done) break
      text += decoder.decode(value, { stream: true })
      onText(text)
    }
    text += decoder.decode()
  } finally {
    reader.releaseLock()
  }
  if (!text.trim()) throw new AiError('The model returned an empty response.')
  return text
}

/** Drops a code fence the model wrapped around its whole reply (unless the input was code). */
export function normalizeAiOutput(text: string, input: string) {
  const trimmed = text.trim()
  const fenced = /^```[\w-]*\n([\s\S]*?)\n?```$/.exec(trimmed)
  return fenced && !input.trim().startsWith('```') ? fenced[1].trim() : trimmed
}
