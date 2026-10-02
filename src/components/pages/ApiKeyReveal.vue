<script setup lang="ts">
import { computed, ref } from 'vue'
import { toast } from 'vue-sonner'
import { Check, Copy } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'

/*
 * A freshly created key (shown once) plus ready-to-paste setup. With `client` the setup for that one
 * client is shown (Workspace settings → API & MCP); without it a switcher offers all of them
 * (Profile → API keys & MCP, where a personal key serves any of them).
 */
export type KeyClient = 'claude' | 'codex' | 'other' | 'rest'
const props = defineProps<{ token: string; client?: KeyClient }>()

const origin = window.location.origin
const endpoint = `${origin}/mcp`
const picked = ref<KeyClient>('claude')
const client = computed(() => props.client ?? picked.value)
const CLIENTS: { value: KeyClient; label: string }[] = [{ value: 'claude', label: 'Claude Code' }, { value: 'codex', label: 'Codex' }, { value: 'other', label: 'Other MCP' }, { value: 'rest', label: 'REST API' }]

const steps = computed(() => ({
  claude: { title: 'Run in a terminal', hint: '--scope user makes it available in every project on this machine. Then check it with claude mcp list, or /mcp inside Claude Code.' },
  codex: { title: 'Add to ~/.codex/config.toml', hint: 'Codex reads the key from the ARNOTES_TOKEN environment variable (below), then restart Codex.' },
  other: { title: 'Add a remote MCP server (Streamable HTTP)', hint: 'Any MCP client that supports custom headers works; Claude Desktop can use mcp-remote (docs/MCP.md).' },
  rest: { title: 'Call the API', hint: 'Send the header with every request to the endpoints in docs/openapi.yml → API keys (projects, tasks, comments, labels, inbox, notes if allowed).' },
}[client.value]))
const snippet = computed(() => ({
  claude: `claude mcp add --scope user --transport http arnotes ${endpoint} --header "Authorization: Bearer ${props.token}"`,
  codex: `[mcp_servers.arnotes]\nurl = "${endpoint}"\nbearer_token_env_var = "ARNOTES_TOKEN"`,
  other: `URL:    ${endpoint}\nHeader: Authorization: Bearer ${props.token}`,
  rest: `curl ${origin}/api/workspace \\\n  -H "Authorization: Bearer ${props.token}"`,
}[client.value]))

// Codex keeps the key out of its config: a second step sets the environment variable.
const envStep = computed(() => (client.value === 'codex' ? `export ARNOTES_TOKEN="${props.token}"` : null))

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
    <div class="space-y-1.5">
      <p class="font-medium">{{ client === 'rest' ? 'API key' : 'Key' }} <span class="font-normal text-faint">— copy it now, it won't be shown again</span></p>
      <div class="flex items-center gap-2">
        <code class="min-w-0 flex-1 truncate rounded-md bg-muted px-2 py-1.5 text-[11px]">{{ token }}</code>
        <Button size="sm" variant="outline" class="h-7 text-xs" @click="copy(token, 'token')">
          <component :is="copied === 'token' ? Check : Copy" class="size-3.5" /> Copy
        </Button>
      </div>
      <p v-if="client === 'rest'" class="text-faint">Base URL <code class="text-muted-foreground">{{ origin }}/api</code> · header <code class="text-muted-foreground">Authorization: Bearer &lt;key&gt;</code></p>
    </div>
    <div class="space-y-1.5">
      <div v-if="!props.client" class="inline-flex rounded-md border p-0.5" role="group" aria-label="Connect with">
        <button v-for="c in CLIENTS" :key="c.value" type="button" :aria-pressed="client === c.value"
          :class="cn('h-6 rounded px-2.5 text-[11px] font-medium text-muted-foreground hover:text-foreground', client === c.value && 'bg-accent text-foreground')"
          @click="picked = c.value">{{ c.label }}</button>
      </div>
      <p class="font-medium">{{ steps.title }}</p>
      <div class="relative">
        <pre class="overflow-x-auto whitespace-pre-wrap break-all rounded-md bg-muted p-2 pr-16 text-[11px]">{{ snippet }}</pre>
        <Button size="sm" variant="outline" class="absolute top-1.5 right-1.5 h-6 px-2 text-[11px]" @click="copy(snippet, client)">
          <component :is="copied === client ? Check : Copy" class="size-3" /> Copy
        </Button>
      </div>
      <p class="text-faint">{{ steps.hint }}</p>
    </div>
    <div v-if="envStep" class="space-y-1.5">
      <p class="font-medium">Set the key in your shell profile <span class="font-normal text-faint">(or load it from a secret manager)</span></p>
      <div class="relative">
        <pre class="overflow-x-auto whitespace-pre-wrap break-all rounded-md bg-muted p-2 pr-16 text-[11px]">{{ envStep }}</pre>
        <Button size="sm" variant="outline" class="absolute top-1.5 right-1.5 h-6 px-2 text-[11px]" @click="copy(envStep, 'env')">
          <component :is="copied === 'env' ? Check : Copy" class="size-3" /> Copy
        </Button>
      </div>
    </div>
  </div>
</template>
