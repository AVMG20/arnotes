import type { Component } from 'vue'
import type { Editor, Range } from '@tiptap/core'
import type { Member } from '@/lib/types'

/** One row of a suggestion popup (`@` mentions, `/` blocks, `#` tags). */
export interface SuggestItem {
  id: string
  label: string
  member?: Member
  icon?: Component
  hint?: string
  group?: string
  /** Slash command / tag action. */
  run?: (editor: Editor, range: Range) => void
}

export interface SuggestPopupState {
  kind: 'mention' | 'slash' | 'tag'
  items: SuggestItem[]
  index: number
  style: Record<string, string>
  command: (item: SuggestItem) => void
}

export interface UploadResult { url: string; name: string; mime: string; size: number }
export type Uploader = (file: File) => Promise<UploadResult | null>

/** A new inline comment (full preset): `anchor` is null when the document isn't editable (quote only). */
export interface CommentDraft { anchor: string | null; quote: string; body: string }
