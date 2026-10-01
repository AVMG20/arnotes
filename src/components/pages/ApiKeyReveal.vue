<script setup lang="ts">
import { computed, ref } from 'vue'
import { toast } from 'vue-sonner'
import { Check, Copy } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'

/*
 * A freshly created API key (shown once) plus ready-to-paste setup for Claude Code, Codex and the
 * REST API. Used by Profile → API keys and Workspace settings → Agents.
 */
const props = defineProps<{ token: string; name?: string }>()

const origin = window.location.origin
const endpoint = `${origin}/mcp`
type Client = 'claude' | 'codex' | 'rest'
const client = ref<Client>('claude')
const CLIENTS: { value: Client; label: string }[] = [{ value: 'claude', label: 'Claude Code' }, { value: 'codex', label: 'Codex' }, { value: 'rest', label: 'REST API' }]

const snippet = computed(() => {
  if (client.value === 'claude') return `claude mcp add --transport http arnotes ${endpoint} --header "Authorization: Bearer ${props.token}"`
  if (client.value === 'codex') return `# ~/.codex/config.toml\n[mcp_servers.arnotes]\nurl = "${endpoint}"\nbearer_token_env_var = "ARNOTES_TOKEN"\n\n# then, in your shell profile:\nexport ARNOTES_TOKEN="${props.token}"`
  return `curl ${origin}/api/workspace \\\n  -H "Authorization: Bearer ${props.token}"`
})
const hint = computed(() => ({
  claude: 'Run it in a terminal, then check with claude mcp list (or /mcp inside Claude Code).',
  codex: 'Add the server to your Codex config, set the variable (or load it from a secret manager rather than a plain dotfile), then restart Codex.',
  rest: 'Projects, tasks, comments, labels, inbox (and notes, if allowed) accept this header; see docs/API.md → API keys.',
}[client.value]))

const copied = ref<string | null>(null)
async function copy(text: string, what: string) {
  try {
    await navigator.clipboard.writeText(text)
    copied.value = what
    setTimeout(() => { if (copied.value === what) copied.value = null }, 1500)
  } catch { toast.error('Copy failed — select the text and copy it manually') }
}
</script>

<template>
  <div class="space-y-3 text-xs">
    <p class="text-muted-foreground">Copy the key now — it won't be shown again.</p>
    <div class="flex items-center gap-2">
      <code class="min-w-0 flex-1 truncate rounded-md bg-muted px-2 py-1.5 text-[11px]">{{ token }}</code>
      <Button size="sm" variant="outline" class="h-7 text-xs" @click="copy(token, 'token')">
        <component :is="copied === 'token' ? Check : Copy" class="size-3.5" /> Copy
      </Button>
    </div>
    <div class="space-y-2">
      <div class="inline-flex rounded-md border p-0.5" role="group" aria-label="Connect with">
        <button v-for="c in CLIENTS" :key="c.value" type="button" :aria-pressed="client === c.value"
          :class="cn('h-6 rounded px-2.5 text-[11px] font-medium text-muted-foreground hover:text-foreground', client === c.value && 'bg-accent text-foreground')"
          @click="client = c.value">{{ c.label }}</button>
      </div>
      <div class="relative">
        <pre class="overflow-x-auto whitespace-pre-wrap break-all rounded-md bg-muted p-2 pr-16 text-[11px]">{{ snippet }}</pre>
        <Button size="sm" variant="outline" class="absolute top-1.5 right-1.5 h-6 px-2 text-[11px]" @click="copy(snippet, client)">
          <component :is="copied === client ? Check : Copy" class="size-3" /> Copy
        </Button>
      </div>
      <p class="text-faint">{{ hint }}</p>
    </div>
  </div>
</template>
