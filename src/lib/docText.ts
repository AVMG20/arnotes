// Plain text <-> TipTap documents, for places that edit descriptions as plain text (task templates, CSV import).
/** Plain text of a TipTap JSON document: one line per block, lists prefixed, mentions as @Name. */
export function docToText(doc: string): string {
  if (!doc) return ''
  type Node = { type?: string; text?: string; attrs?: { label?: string; checked?: boolean }; content?: Node[] }
  const walk = (n: Node, out: string[]) => {
    if (n.type === 'text') { out.push(n.text ?? ''); return }
    if (n.type === 'mention') { out.push(`@${n.attrs?.label ?? 'someone'}`); return }
    if (n.type === 'hardBreak') { out.push('\n'); return }
    if (n.type === 'listItem') out.push('- ')
    if (n.type === 'taskItem') out.push(n.attrs?.checked ? '[x] ' : '[ ] ')
    for (const c of n.content ?? []) walk(c, out)
    const empty = n.type === 'paragraph' && !(n.content?.length)
    if (['paragraph', 'heading', 'codeBlock', 'blockquote', 'listItem', 'taskItem'].includes(n.type ?? '')) {
      const last = out.length ? out[out.length - 1] : ''
      if (empty || !last.endsWith('\n')) out.push('\n')
    }
  }
  try {
    const parts: string[] = []
    walk(JSON.parse(doc) as Node, parts)
    return parts.join('').trim()
  } catch { return doc.replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ').trim() }
}
/** Plain text → TipTap JSON string (one paragraph per line); empty → ''. */
export function textToDoc(text: string): string {
  const trimmed = text.replace(/\r\n?/g, '\n').trim()
  if (!trimmed) return ''
  return JSON.stringify({
    type: 'doc',
    content: trimmed.split('\n').map(line => (line.trim() ? { type: 'paragraph', content: [{ type: 'text', text: line }] } : { type: 'paragraph' })),
  })
}

