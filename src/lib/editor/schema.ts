// The one schema factory for every rich text surface. `RichEditor` and `RichView` both build their
// extensions here, per preset, so what is written and what is read can never diverge.
//   simple — task descriptions and comments (client-friendly): StarterKit, links, mentions, checklists,
//            images, file chips.
//   full   — notes: simple + highlight colours, syntax-highlighted code blocks, tables, comment anchors
//            (`commentAnchor {id}`, lib/editor/comments.ts).
// The full schema is a superset of the simple one; read-only views render with the full schema.
import { getSchema, mergeAttributes, Node, type AnyExtension } from '@tiptap/core'
import type { Schema } from '@tiptap/pm/model'
import StarterKit from '@tiptap/starter-kit'
import { TaskItem, TaskList } from '@tiptap/extension-list'
import { Placeholder } from '@tiptap/extensions'
import Mention, { type MentionOptions } from '@tiptap/extension-mention'
import Image from '@tiptap/extension-image'
import Highlight from '@tiptap/extension-highlight'
import CodeBlockLowlight from '@tiptap/extension-code-block-lowlight'
import { Table, TableCell, TableHeader, TableRow } from '@tiptap/extension-table'
import { VueNodeViewRenderer } from '@tiptap/vue-3'
import type { Component } from 'vue'
import { CommentAnchor } from './comments'
import { isHighlightColor } from './content'
import { lowlight } from './highlight'
import { safeLinkHref, safeMediaSrc } from './urls'

export type Preset = 'simple' | 'full'

export interface ExtensionOptions {
  preset: Preset
  editable?: boolean
  placeholder?: () => string
  /** Id of the signed-in member (their mentions are emphasised). */
  meId?: () => string | number | null | undefined
  /** `@` autocomplete; omitted for read-only rendering. */
  mentionSuggestion?: MentionOptions['suggestion']
  /** Interactive node views (editor only). */
  views?: { image?: Component; codeBlock?: Component; fileAttachment?: Component }
}

export function formatBytes(n: number) {
  if (!Number.isFinite(n) || n <= 0) return ''
  if (n < 1024) return `${n} B`
  if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`
  return `${(n / 1024 / 1024).toFixed(n < 10 * 1024 * 1024 ? 1 : 0)} MB`
}

const positiveInt = (value: string | null) => {
  const n = value ? Number.parseInt(value, 10) : NaN
  return Number.isFinite(n) && n > 0 ? n : null
}

/** Block image; `src` must be same-origin `/api/...` (checked on parse, render and load). */
const SafeImage = Image.extend({
  addAttributes() {
    return {
      src: {
        default: null,
        parseHTML: el => safeMediaSrc(el.getAttribute('src')),
        renderHTML: attrs => ({ src: safeMediaSrc(attrs.src, { transient: true }) ?? '' }),
      },
      alt: { default: null },
      title: { default: null },
      width: {
        default: null,
        parseHTML: el => positiveInt(el.getAttribute('width')) ?? positiveInt((el as HTMLElement).style?.width ?? null),
        renderHTML: attrs => (attrs.width ? { width: attrs.width, style: `width: ${Number(attrs.width)}px` } : {}),
      },
    }
  },
  parseHTML() {
    return [{ tag: 'img[src]', getAttrs: el => (safeMediaSrc((el as HTMLElement).getAttribute('src')) ? null : false) }]
  },
}).configure({ inline: false, allowBase64: false, HTMLAttributes: { loading: 'lazy', draggable: 'false' } })

/** Inline file chip: a download link to an uploaded file. */
export const FileAttachment = Node.create({
  name: 'fileAttachment',
  group: 'inline',
  inline: true,
  atom: true,
  selectable: true,
  draggable: true,
  addAttributes() {
    return {
      src: { default: null, parseHTML: el => safeMediaSrc(el.getAttribute('href')), renderHTML: () => ({}) },
      name: { default: 'file', parseHTML: el => el.getAttribute('data-name') || el.textContent?.trim() || 'file', renderHTML: () => ({}) },
      mime: { default: '', parseHTML: el => el.getAttribute('data-mime') ?? '', renderHTML: () => ({}) },
      size: { default: 0, parseHTML: el => positiveInt(el.getAttribute('data-size')) ?? 0, renderHTML: () => ({}) },
    }
  },
  parseHTML() {
    return [{ tag: 'a[data-file-attachment]', getAttrs: el => (safeMediaSrc((el as HTMLElement).getAttribute('href')) ? null : false) }]
  },
  renderHTML({ node, HTMLAttributes }) {
    const { src, name, mime, size } = node.attrs as { src: string; name: string; mime: string; size: number }
    const href = safeMediaSrc(src)
    return ['a', mergeAttributes(HTMLAttributes, {
      ...(href ? { href, download: name } : {}),
      class: 'file-chip',
      'data-file-attachment': '',
      'data-name': name,
      'data-mime': mime,
      'data-size': String(size || ''),
      target: '_blank',
      rel: 'noopener noreferrer',
      title: `Download ${name}`,
    }), ['span', { class: 'file-chip-name' }, name], ['span', { class: 'file-chip-size' }, formatBytes(size)]]
  },
  renderText: ({ node }) => String(node.attrs.name ?? ''),
})

/** Highlight colours are stored by name (`data-color="blue"`), the stylesheet owns the actual colour per theme. */
const ColorHighlight = Highlight.extend({
  addAttributes() {
    return {
      color: {
        default: null,
        parseHTML: el => {
          const color = el.getAttribute('data-color')
          return isHighlightColor(color) && color !== 'yellow' ? color : null
        },
        renderHTML: attrs => (attrs.color ? { 'data-color': attrs.color } : {}),
      },
    }
  },
}).configure({ multicolor: true })

export function createExtensions(options: ExtensionOptions): AnyExtension[] {
  const full = options.preset === 'full'
  const editable = options.editable ?? false
  const meId = options.meId ?? (() => null)
  const views = options.views ?? {}

  const extensions: AnyExtension[] = [
    StarterKit.configure({
      heading: { levels: [1, 2, 3] },
      codeBlock: full ? false : { HTMLAttributes: { spellcheck: 'false' } },
      dropcursor: { color: 'var(--primary)', width: 2 },
      link: {
        openOnClick: !editable,
        autolink: true,
        linkOnPaste: true,
        protocols: ['http', 'https', 'mailto'],
        // Applies to pasted and loaded content too: stored JSON is untrusted.
        isAllowedUri: url => safeLinkHref(url) !== null,
        shouldAutoLink: url => safeLinkHref(url.includes(':') ? url : `https://${url}`) !== null,
        HTMLAttributes: { rel: 'noopener noreferrer nofollow', target: '_blank' },
      },
    }),
    TaskList,
    TaskItem.configure({ nested: true }),
    Mention.configure({
      renderHTML: ({ node }) => ['span', {
        class: String(node.attrs.id) === String(meId() ?? '') ? 'mention mention-me' : 'mention',
        'data-type': 'mention', 'data-id': node.attrs.id, 'data-label': node.attrs.label,
      }, `@${node.attrs.label ?? node.attrs.id}`],
      ...(options.mentionSuggestion ? { suggestion: options.mentionSuggestion } : {}),
    }),
    views.image ? SafeImage.extend({ addNodeView: () => VueNodeViewRenderer(views.image!) }) : SafeImage,
    views.fileAttachment ? FileAttachment.extend({ addNodeView: () => VueNodeViewRenderer(views.fileAttachment!) }) : FileAttachment,
  ]

  if (full) {
    const codeBlock = CodeBlockLowlight.configure({ lowlight, defaultLanguage: null, HTMLAttributes: { spellcheck: 'false' } })
    extensions.push(
      views.codeBlock ? codeBlock.extend({ addNodeView: () => VueNodeViewRenderer(views.codeBlock!) }) : codeBlock,
      ColorHighlight,
      CommentAnchor,
      Table.configure({ resizable: editable, cellMinWidth: 60, lastColumnResizable: true, allowTableNodeSelection: true }),
      TableRow, TableHeader, TableCell,
    )
  }

  if (editable && options.placeholder) {
    const placeholder = options.placeholder
    extensions.push(Placeholder.configure({ placeholder: () => placeholder(), includeChildren: false }))
  }
  return extensions
}

const schemas = new Map<Preset, Schema>()
/** The (cached) ProseMirror schema of a preset, for fitting and rendering without an editor. */
export function schemaFor(preset: Preset): Schema {
  let schema = schemas.get(preset)
  if (!schema) {
    schema = getSchema(createExtensions({ preset }))
    schemas.set(preset, schema)
  }
  return schema
}
