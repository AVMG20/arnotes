// AI client for the editor (backend contract: docs/NOTES_SPEC.md §2 → AI).
//   GET  /api/ai/config → {enabled, model}           (fetched once per page load, cached)
//   POST /api/ai/stream {action, text?, context?, instruction?, language?} → text/plain stream of Markdown
import { ref } from 'vue'

export type AiAction =
  | 'improve' | 'fix-spelling' | 'shorter' | 'longer' | 'simplify' | 'professional' | 'casual'
  | 'translate' | 'summarize' | 'continue' | 'outline' | 'brainstorm' | 'to-checklist' | 'explain'
  | 'custom' | 'ask' | 'draft-description'

export interface AiRequest { action: AiAction; text?: string; context?: string; instruction?: string; language?: string }

/** Selection actions that rewrite the text (the preview offers "Replace"). */
export const REWRITE_ACTIONS: { id: AiAction; label: string; hint?: string }[] = [
  { id: 'improve', label: 'Improve writing' },
  { id: 'fix-spelling', label: 'Fix spelling & grammar' },
  { id: 'shorter', label: 'Make shorter' },
  { id: 'longer', label: 'Make longer' },
  { id: 'simplify', label: 'Simplify language' },
  { id: 'professional', label: 'More professional' },
  { id: 'casual', label: 'More casual' },
  { id: 'to-checklist', label: 'Turn into checklist' },
]
export const SIMPLE_ACTIONS: AiAction[] = ['improve', 'fix-spelling', 'shorter', 'to-checklist']
/** Actions that rewrite existing text (the selection, or the whole document from `runAi`). */
export const REWRITES = new Set<AiAction>(['improve', 'fix-spelling', 'shorter', 'longer', 'simplify', 'professional', 'casual', 'translate', 'to-checklist', 'custom'])
export const TRANSLATE_LANGUAGES = ['English', 'Dutch', 'German', 'French', 'Spanish', 'Italian', 'Portuguese', 'Polish', 'Swedish', 'Turkish', 'Japanese', 'Chinese (Simplified)']

export const ACTION_LABELS: Record<AiAction, string> = {
  improve: 'Improve writing', 'fix-spelling': 'Fix spelling & grammar', shorter: 'Make shorter', longer: 'Make longer',
  simplify: 'Simplify', professional: 'More professional', casual: 'More casual', translate: 'Translate',
  summarize: 'Summary', continue: 'Continue writing', outline: 'Outline', brainstorm: 'Ideas', 'to-checklist': 'Checklist',
  explain: 'Explanation', custom: 'Custom', ask: 'Answer', 'draft-description': 'Draft description',
}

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
      : response.status === 503 ? 'AI is not configured on this server.'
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
  onText(text)
  return text
}

/** Caps text sent as context (the server caps too); keeps the part nearest the caret/selection. */
export function capContext(text: string, max = 20_000, keep: 'start' | 'end' = 'start') {
  if (text.length <= max) return text
  return keep === 'start' ? `${text.slice(0, max)}\n…` : `…\n${text.slice(-max)}`
}
