import { describe, expect, it } from 'vitest'
import { absolutizeUrls, buildExportFiles, mapLimit, noteFileName, noteMarkdown, slugify, uniquePath, type ExportableNote } from './noteExport'
import { markdownToDoc } from './editor/markdown'

const note = (over: Partial<ExportableNote> & { md?: string }): ExportableNote => ({
  id: 1, title: 'T', content: over.md != null ? JSON.stringify(markdownToDoc(over.md)) : '', visibility: 'private', project_id: null,
  updated_at: '2026-09-30 12:00:00', ...over,
})

describe('slugify', () => {
  it('lowercases, strips accents and punctuation', () => {
    expect(slugify('Sprint Plan: Q3 / 2026!')).toBe('sprint-plan-q3-2026')
    expect(slugify('CON')).toBe('con-note')
    expect(slugify('com1')).toBe('com1-note')
    expect(slugify('Aux planning')).toBe('aux-planning')
    expect(slugify('Café déjà vu')).toBe('cafe-deja-vu')
  })
  it('keeps non-latin letters, falls back for empty results', () => {
    expect(slugify('会議メモ')).toBe('会議メモ')
    expect(slugify('')).toBe('untitled')
    expect(slugify('   ///  ')).toBe('untitled')
  })
  it('truncates long titles without a dangling dash', () => {
    const s = slugify(`${'a'.repeat(58)} bbb ccc`)
    expect(s.length).toBeLessThanOrEqual(60)
    expect(s.endsWith('-')).toBe(false)
  })
  it('names the single-note file', () => {
    expect(noteFileName('My note')).toBe('my-note.md')
    expect(noteFileName('')).toBe('untitled.md')
  })
})

describe('uniquePath', () => {
  it('dedupes per folder, case-insensitively', () => {
    const used = new Set<string>()
    expect(uniquePath(used, '', 'plan')).toBe('plan.md')
    expect(uniquePath(used, '', 'plan')).toBe('plan-2.md')
    expect(uniquePath(used, '', 'Plan')).toBe('Plan-3.md')
    expect(uniquePath(used, 'private', 'plan')).toBe('private/plan.md')
  })
})

describe('noteMarkdown', () => {
  it('writes the title as a heading followed by the body', () => {
    expect(noteMarkdown(note({ title: 'Plan', md: '## Goals\n\n- [ ] ship **it**\n\n`x` and #tag' }))).toBe('# Plan\n\n## Goals\n\n- [ ] ship **it**\n\n`x` and #tag\n')
  })
  it('handles empty notes, blank titles and legacy plain text', () => {
    expect(noteMarkdown(note({ title: '', content: '' }))).toBe('# Untitled\n\n')
    expect(noteMarkdown(note({ title: 'Old', content: 'line 1\nline 2' }))).toBe('# Old\n\nline 1\nline 2\n')
    expect(noteMarkdown(note({ title: 'a\nb ', content: '' }))).toBe('# a b\n\n')
  })
  it('makes site-relative images, files and links absolute when given an origin', () => {
    const md = noteMarkdown(note({ md: '![p](/api/note-attachments/3) and [doc](/api/note-attachments/4) and [x](https://x.io)' }), { origin: 'https://notes.example' })
    expect(md).toContain('![p](https://notes.example/api/note-attachments/3)')
    expect(md).toContain('[doc](https://notes.example/api/note-attachments/4)')
    expect(md).toContain('[x](https://x.io)')
    expect(noteMarkdown(note({ md: '![p](/api/a/1)' }))).toContain('![p](/api/a/1)')
  })
  it('absolutizeUrls leaves protocol-relative and absolute URLs alone and does not mutate its input', () => {
    const doc = { type: 'doc', content: [{ type: 'image', attrs: { src: '//cdn.x/a.png' } }, { type: 'image', attrs: { src: '/a.png' } }] }
    const out = absolutizeUrls(doc, 'https://o')
    expect(out.content?.map(n => n.attrs?.src)).toEqual(['//cdn.x/a.png', 'https://o/a.png'])
    expect(doc.content[1].attrs.src).toBe('/a.png')
  })
})

describe('buildExportFiles', () => {
  it('files notes by visibility and project with unique names', () => {
    const files = buildExportFiles([
      note({ id: 1, title: 'Plan', md: 'a' }),
      note({ id: 2, title: 'Plan', md: 'b' }),
      note({ id: 3, title: 'Plan', visibility: 'workspace', md: 'c' }),
      note({ id: 4, title: 'Spec', visibility: 'project', project_id: 7, md: 'd' }),
      note({ id: 5, title: 'Spec', visibility: 'project', project_id: 7, md: 'e' }),
      note({ id: 6, title: '', visibility: 'project', project_id: 99 }),
    ], { projectName: id => (id === 7 ? 'Website Refresh' : undefined) })
    expect(files.map(f => f.name)).toEqual([
      'private/plan.md', 'private/plan-2.md', 'workspace/plan.md',
      'projects/website-refresh/spec.md', 'projects/website-refresh/spec-2.md', 'projects/project/untitled.md',
    ])
    expect(files[3].data).toBe('# Spec\n\nd\n')
    expect(files[0].date?.toISOString()).toBe('2026-09-30T12:00:00.000Z')
  })
  it('tolerates an unparsable timestamp', () => {
    expect(buildExportFiles([note({ updated_at: 'garbage' })])[0].date).toBeUndefined()
  })
})

describe('mapLimit', () => {
  it('keeps order and never exceeds the limit', async () => {
    let running = 0
    let peak = 0
    const out = await mapLimit([5, 4, 3, 2, 1, 0], 2, async n => {
      running++; peak = Math.max(peak, running)
      await new Promise(r => setTimeout(r, n))
      running--
      return n * 2
    })
    expect(out).toEqual([10, 8, 6, 4, 2, 0])
    expect(peak).toBe(2)
  })
  it('handles an empty list', async () => {
    expect(await mapLimit([], 4, async () => 1)).toEqual([])
  })
})
