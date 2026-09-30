// "Improve" for one editor: rewrites the selection in place while the answer streams in.
// Every chunk re-renders original-document-with-the-selection-replaced (lib/editor/aiRewrite.ts) as
// an unhistoried diff, so the document always shows the text so far; the region shimmers and new
// text fades in. When the stream ends the original is restored and the final text is applied as ONE
// history step (Mod+Z brings the original back). Esc / unmount / an error restore the original.
// The document is locked meanwhile, and the editor's owner must not save intermediate states
// (`busy` → RichEditor skips `update:modelValue` while streaming).
import { ref, type ShallowRef } from 'vue'
import type { Editor } from '@tiptap/core'
import { closeHistory } from '@tiptap/pm/history'
import { TextSelection } from '@tiptap/pm/state'
import { toast } from 'vue-sonner'
import { AiError, normalizeAiOutput, streamAi } from '@/lib/editor/ai'
import { AI_TR, aiPendingOf, diffInto, rewriteDoc, selectionSource, setAiPending, type AiPending } from '@/lib/editor/aiRewrite'

export function useEditorAi(editor: ShallowRef<Editor | undefined>) {
  const busy = ref(false)
  let controller: AbortController | null = null

  function dispatchPending(e: Editor, pending: AiPending | null, target?: { doc: Editor['state']['doc'] }) {
    const tr = e.state.tr
    let changed: { from: number; to: number } | null = null
    if (target) changed = diffInto(tr, target.doc)
    if (pending && changed && changed.to > changed.from) {
      const now = performance.now()
      pending = { ...pending, fresh: [...pending.fresh.filter(f => now - f.at < 700 && f.to <= changed!.from), { ...changed, at: now }] }
    }
    e.view.dispatch(setAiPending(tr, pending))
    return pending
  }

  async function improve() {
    const e = editor.value
    if (!e || busy.value || !e.isEditable) return
    const { from, to } = e.state.selection
    const source = selectionSource(e.state.doc, from, to)
    if (!source) return
    busy.value = true
    controller = new AbortController()
    const signal = controller.signal
    let pending: AiPending | null = { from, to, started: performance.now(), fresh: [] }
    let rendered = ''
    let frame = 0
    let latest = ''
    e.view.dispatch(closeHistory(setAiPending(e.state.tr, pending)))
    e.view.focus()

    const paint = () => {
      frame = 0
      if (e.isDestroyed || !aiPendingOf(e.state) || latest === rendered) return
      const target = rewriteDoc(source, latest)
      if (!target) return
      rendered = latest
      pending = dispatchPending(e, { ...pending!, from: target.from, to: target.to }, target)
    }
    const restore = () => {
      if (e.isDestroyed) return
      dispatchPending(e, null, { doc: source.doc })
    }

    try {
      const text = await streamAi({ action: 'improve', text: source.markdown }, t => {
        latest = normalizeAiOutput(t, source.markdown)
        if (!frame) frame = requestAnimationFrame(paint)
      }, signal)
      cancelAnimationFrame(frame)
      if (e.isDestroyed) return
      const target = rewriteDoc(source, normalizeAiOutput(text, source.markdown))
      restore()
      if (!target) throw new AiError('The AI answer could not be inserted here.')
      busy.value = false
      // One history step, separate from what was typed before and after.
      const tr = closeHistory(e.state.tr)
      diffInto(tr, target.doc)
      tr.setMeta(AI_TR, true).setSelection(TextSelection.near(tr.doc.resolve(Math.min(target.to, tr.doc.content.size)), -1))
      e.view.dispatch(tr.scrollIntoView())
      e.view.dispatch(closeHistory(e.state.tr))
    } catch (error) {
      cancelAnimationFrame(frame)
      restore()
      const aborted = error instanceof DOMException && error.name === 'AbortError'
      if (!aborted) toast.error('AI couldn’t improve the text', { description: error instanceof Error ? error.message : String(error) })
    } finally {
      busy.value = false
      controller = null
      if (!e.isDestroyed && aiPendingOf(e.state)) e.view.dispatch(setAiPending(e.state.tr, null))
    }
  }

  /** Stops a running rewrite and restores the original text. */
  function cancel() { controller?.abort() }

  return { busy, improve, cancel }
}
