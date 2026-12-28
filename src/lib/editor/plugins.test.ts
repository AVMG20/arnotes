import { Editor } from '@tiptap/core'
import { EditorState } from '@tiptap/pm/state'
import { describe, expect, it } from 'vitest'
import { toEditorDoc } from './content'
import { settleDocument } from './plugins'
import { createExtensions, schemaFor } from './schema'

describe('settleDocument', () => {
  it('leaves nothing for a focus to change in a document that ends in a list', () => {
    const stored = JSON.stringify({ type: 'doc', content: [{ type: 'bulletList', content: [{ type: 'listItem', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'last' }] }] }] }] })
    const content = toEditorDoc(stored, schemaFor('full'))
    const editor = new Editor({ element: null, content, extensions: createExtensions({ preset: 'full', editable: true }) })
    const state = EditorState.create({ doc: editor.schema.nodeFromJSON(content), plugins: editor.extensionManager.plugins })
    const focus = (s: EditorState) => s.applyTransaction(s.tr.setMeta('focus', {}))
    expect(focus(state).state.doc.eq(state.doc)).toBe(false) // the trailing paragraph
    const settled = state.apply(settleDocument(state))
    expect(settled.doc.lastChild?.type.name).toBe('paragraph')
    expect(focus(settled).state.doc.eq(settled.doc)).toBe(true)
  })
})
