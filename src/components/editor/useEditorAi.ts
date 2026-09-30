// AI sessions of one editor. A request streams Markdown into a preview region inside the document
// flow (a widget decoration, not document content), so nothing changes until the result is accepted:
// Accept = one transaction = one undo step; Discard/Escape leaves the document untouched.
import { ref, shallowRef, type ShallowRef } from 'vue'
import type { Editor } from '@tiptap/core'
import type { Schema } from '@tiptap/pm/model'
import { ACTION_LABELS, AiError, REWRITES, capContext, streamAi, type AiRequest } from '@/lib/editor/ai'
import type { JSONNode } from '@/lib/editor/content'
import { docToMarkdown } from '@/lib/editor/markdown'
import { aiSlotOf, blockInsertRange, markdownNodes, setWidgets } from '@/lib/editor/plugins'

export interface AiSession {
  request: AiRequest
  label: string
  /** 'rewrite': a selection is being rewritten (Replace + Insert below); 'insert': new content at the caret. */
  kind: 'rewrite' | 'insert'
  status: 'streaming' | 'done' | 'error' | 'stopped'
  text: string
  error: string
}

export function useEditorAi(editor: ShallowRef<Editor | undefined>, schema: Schema) {
  const session = ref<AiSession | null>(null)
  const slot = shallowRef<HTMLElement | null>(null)
  let controller: AbortController | null = null
  let runId = 0

  const docMarkdown = (e: Editor) => capContext(docToMarkdown(e.getJSON() as JSONNode))
  function rangeMarkdown(e: Editor, from: number, to: number) {
    const json = e.state.doc.slice(from, to).content.toJSON() as JSONNode[] | null
    return json ? docToMarkdown(json) : ''
  }

  /** Rewrite/explain the current selection (or `range`, e.g. the whole document). */
  function runOnSelection(request: Omit<AiRequest, 'text' | 'context'>, range?: { from: number; to: number }) {
    const e = editor.value
    if (!e) return
    const { from, to } = range ?? e.state.selection
    if (from === to) return
    const text = rangeMarkdown(e, from, to)
    if (!text.trim()) return
    const kind = REWRITES.has(request.action) ? 'rewrite' : 'insert'
    const $to = e.state.doc.resolve(to)
    const anchor = $to.depth ? $to.after(1) : to
    start(e, { ...request, text, context: docMarkdown(e) }, { from, to, anchor }, kind)
  }

  /**
   * Generate at the caret, or at `at` (continue / summarize / outline / brainstorm / custom / ask /
   * draft-description). A `context` given by the caller (e.g. task details) replaces the document.
   */
  function runAtCaret(request: AiRequest, at?: number) {
    const e = editor.value
    if (!e) return
    const caret = at ?? e.state.selection.to
    const context = request.context != null ? capContext(request.context)
      : request.action === 'continue'
        ? capContext(docToMarkdown(e.state.doc.slice(0, caret).content.toJSON() as JSONNode[]), 20_000, 'end')
        : docMarkdown(e)
    const range = blockInsertRange(e.state, caret)
    start(e, { ...request, context }, { from: caret, to: caret, anchor: range.to }, 'insert')
  }

  function start(e: Editor, request: AiRequest, range: { from: number; to: number; anchor: number }, kind: AiSession['kind']) {
    stop()
    const el = document.createElement('div')
    el.className = 'ai-slot'
    el.contentEditable = 'false'
    slot.value = el
    setWidgets(e.view, { ai: { ...range, el } })
    session.value = { request, label: ACTION_LABELS[request.action] ?? 'AI', kind, status: 'streaming', text: '', error: '' }
    void run()
  }

  async function run() {
    const current = session.value
    if (!current) return
    const id = ++runId
    controller?.abort()
    controller = new AbortController()
    current.status = 'streaming'
    current.text = ''
    current.error = ''
    try {
      await streamAi(current.request, text => { if (id === runId && session.value) session.value.text = text }, controller.signal)
      if (id === runId && session.value) session.value.status = 'done'
    } catch (error) {
      if (id !== runId || !session.value) return
      const aborted = error instanceof DOMException && error.name === 'AbortError'
      session.value.status = aborted ? 'stopped' : 'error'
      if (!aborted) session.value.error = error instanceof AiError || error instanceof Error ? error.message : String(error)
    } finally {
      if (id === runId) controller = null
    }
  }

  function stop() { controller?.abort() }
  function retry() { if (session.value) void run() }

  function clear() {
    stop()
    runId++
    const e = editor.value
    if (e && !e.isDestroyed && aiSlotOf(e.state)) setWidgets(e.view, { ai: null })
    session.value = null
    slot.value = null
  }

  function discard() {
    clear()
    editor.value?.commands.focus()
  }

  /** Writes the result into the document as one undoable step. */
  function accept(mode: 'replace' | 'insert') {
    const e = editor.value
    const s = session.value
    if (!e || !s || !s.text.trim()) return
    const target = aiSlotOf(e.state)
    const nodes = markdownNodes(s.text, schema)
    clear()
    if (!target || !nodes.length) return
    if (mode === 'replace' && target.to > target.from) {
      const $from = e.state.doc.resolve(target.from)
      const $to = e.state.doc.resolve(target.to)
      const inline = $from.sameParent($to) && $from.parent.isTextblock && nodes.length === 1 && nodes[0].type === 'paragraph'
      const content = inline ? (nodes[0].content ?? []) : nodes
      e.chain().focus().insertContentAt({ from: target.from, to: target.to }, content).run()
      return
    }
    const range = target.to > target.from ? { from: target.anchor, to: target.anchor } : blockInsertRange(e.state, target.from)
    e.chain().focus().insertContentAt(range, nodes).run()
  }

  /** Keys from the editor while a preview is open. */
  function onKey(key: 'Escape' | 'Mod-Enter') {
    const s = session.value
    if (!s) return false
    if (key === 'Escape') { if (s.status === 'streaming') stop(); else discard(); return true }
    if (s.status === 'done' || s.status === 'stopped') { accept(s.kind === 'rewrite' ? 'replace' : 'insert'); return true }
    return true
  }

  return { session, slot, runOnSelection, runAtCaret, stop, retry, discard, accept, onKey, clear }
}
