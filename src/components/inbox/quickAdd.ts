import { computed, ref, watch } from 'vue'
import { createTask, editableProjects, me } from '@/stores/workspace'

/** "Add a task for me…" row (My tasks, Home): a project picker + title, creates a task assigned to me. */
export function useQuickAdd() {
  const options = computed(() => editableProjects.value.map(p => ({ value: p.id, label: `${p.identifier} — ${p.name}` })))
  const projectId = ref<number | null>(null)
  watch(options, opts => { if (!opts.some(o => o.value === projectId.value)) projectId.value = opts[0]?.value ?? null }, { immediate: true })
  const title = ref('')
  async function add() {
    const value = title.value.trim()
    if (!value || !projectId.value) return
    title.value = ''
    await createTask({ project_id: projectId.value, assignee_id: me.value?.id ?? null, title: value })
  }
  return { options, projectId, title, add }
}
