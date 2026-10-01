import { describe, expect, it } from 'vitest'
import {
  appendTagToContent, buildTagTree, completeTrailingTag, expandTagToken, extractTags, flattenTagTree, matchesTagRequirements, matchesText,
  parseQuery, projectTag, snippetParts, tagColor, toggleTagInQuery, completeTrailingProject, matchProjects, projectToken,
} from './tags'

describe('@project tokens', () => {
  const projects = [
    { id: 1, name: 'Sanitairkamer tickets', identifier: 'ST' },
    { id: 2, name: 'Sanitair webshop', identifier: 'SW' },
    { id: 3, name: 'Website refresh', identifier: 'WEB' },
    { id: 4, name: '🚀', identifier: 'ROCK' },
  ]
  it('names a project by its name as a tag, else its identifier', () => {
    expect(projects.map(projectToken)).toEqual(['sanitairkamer-tickets', 'sanitair-webshop', 'website-refresh', 'rock'])
  })
  it('expands like a #tag prefix, over tokens and identifiers', () => {
    expect(matchProjects('sanitair', projects).map(p => p.id)).toEqual([1, 2])
    expect(matchProjects('@Sanitairkamer', projects).map(p => p.id)).toEqual([1])
    expect(matchProjects('web', projects).map(p => p.id)).toEqual([3])
    expect(matchProjects('sw', projects).map(p => p.id)).toEqual([2])
    expect(matchProjects('ro', projects).map(p => p.id)).toEqual([4])
    expect(matchProjects('zzz', projects)).toEqual([])
  })
})

const KNOWN = ['sanitairkamer', 'sanitair', 'todo', 'work', 'work/client', 'work/client/acme', 'workshop']

describe('extractTags', () => {
  it('finds lowercase unique tags with the spec boundaries', () => {
    expect(extractTags('Plan #Work and #work/Client, also #todo.')).toEqual(['work', 'work/client', 'todo'])
    expect(extractTags('mail a#b, url x/#y, entity &#39; and ##double')).toEqual([])
    expect(extractTags('#émigré #日本 #a_b-c')).toEqual(['émigré', '日本', 'a_b-c'])
    expect(extractTags('#-bad #_ok')).toEqual(['_ok'])
  })
  it('trims trailing separators', () => {
    expect(extractTags('#work/ and #todo-')).toEqual(['work', 'todo'])
  })
})

describe('expandTagToken', () => {
  it('expands partial tokens to every completion', () => {
    expect(expandTagToken('sani', KNOWN)).toEqual(['sanitairkamer', 'sanitair'])
  })
  it('keeps exact tags, adding nested children', () => {
    expect(expandTagToken('todo', KNOWN)).toBe('todo')
    expect(expandTagToken('work', KNOWN)).toEqual(['work', 'work/client', 'work/client/acme'])
    expect(expandTagToken('#Work/Client', KNOWN)).toEqual(['work/client', 'work/client/acme'])
  })
  it('keeps unknown tokens as typed so nothing matches', () => {
    expect(expandTagToken('zzz', KNOWN)).toBe('zzz')
  })
})

describe('matchesTagRequirements', () => {
  it('requires every requirement, any alternative', () => {
    const reqs = [expandTagToken('sani', KNOWN), expandTagToken('todo', KNOWN)]
    expect(matchesTagRequirements(['sanitairkamer', 'todo'], reqs)).toBe(true)
    expect(matchesTagRequirements(['sanitair', 'TODO'], reqs)).toBe(true)
    expect(matchesTagRequirements(['sanitairkamer'], reqs)).toBe(false)
    expect(matchesTagRequirements([], [])).toBe(true)
  })
  it('matches a parent filter against child tags', () => {
    expect(matchesTagRequirements(['work/client/acme'], [expandTagToken('work', KNOWN)])).toBe(true)
    expect(matchesTagRequirements(['workshop'], [expandTagToken('work', KNOWN)])).toBe(false)
  })
})

describe('query parsing', () => {
  it('splits tags from free text and tracks the trailing token', () => {
    expect(parseQuery('#Sani  boiler #todo ')).toEqual({ tags: ['sani', 'todo'], projects: [], text: 'boiler', trailing: null, trailingProject: null })
    expect(parseQuery('boiler #wo')).toEqual({ tags: ['wo'], projects: [], text: 'boiler', trailing: 'wo', trailingProject: null })
    expect(parseQuery('boiler #').trailing).toBe('')
    expect(parseQuery('').tags).toEqual([])
  })
  it('splits @project tokens and tracks the trailing one', () => {
    expect(parseQuery('#todo @Sanitair-kamer boiler @web')).toEqual({ tags: ['todo'], projects: ['sanitair-kamer', 'web'], text: 'boiler', trailing: null, trailingProject: 'web' })
    expect(parseQuery('boiler @').trailingProject).toBe('')
    expect(parseQuery('boiler @').projects).toEqual([])
    expect(parseQuery('mail me@example.com').text).toBe('mail me@example.com')
    expect(parseQuery('@web boiler').trailingProject).toBeNull()
  })
  it('completes the trailing @project token', () => {
    expect(completeTrailingProject('boiler @sa', 'sanitairkamer-tickets')).toBe('boiler @sanitairkamer-tickets ')
    expect(completeTrailingProject('@', 'web')).toBe('@web ')
    expect(completeTrailingProject('#sa', 'web')).toBe('#sa')
  })
  it('toggles tag tokens', () => {
    expect(toggleTagInQuery('', 'work')).toBe('#work ')
    expect(toggleTagInQuery('#work ', 'work')).toBe('')
    expect(toggleTagInQuery('boiler', 'todo')).toBe('#todo boiler')
    expect(toggleTagInQuery('#todo boiler #work', 'TODO')).toBe('#work boiler')
  })
  it('completes the trailing token', () => {
    expect(completeTrailingTag('boiler #sa', 'sanitair')).toBe('boiler #sanitair ')
    expect(completeTrailingTag('#', 'todo')).toBe('#todo ')
  })
  it('matches all free-text words', () => {
    expect(matchesText('Boiler service Q3', 'q3 boil')).toBe(true)
    expect(matchesText('Boiler service', 'boiler roof')).toBe(false)
    expect(matchesText('anything', '  ')).toBe(true)
  })
})

describe('tag tree', () => {
  it('nests by slash with implicit parents and branch totals', () => {
    const tree = buildTagTree([['work/client/acme', 'todo'], ['work'], ['work/client', 'work/client/acme'], ['a/b']])
    const work = tree.find(n => n.tag === 'work')!
    expect(work.own).toBe(1)
    expect(work.total).toBe(3)
    expect(work.children[0].tag).toBe('work/client')
    expect(work.children[0].total).toBe(2)
    expect(work.children[0].children[0]).toMatchObject({ tag: 'work/client/acme', name: 'acme', own: 2, depth: 2 })
    const a = tree.find(n => n.tag === 'a')!
    expect(a).toMatchObject({ own: 0, total: 1 })
    expect(tree[0].tag).toBe('work') // biggest branch first
  })
  it('flattens depth-first and hides collapsed branches', () => {
    const tree = buildTagTree([['x/y/z'], ['w']])
    expect(flattenTagTree(tree).map(n => n.tag)).toEqual(['w', 'x', 'x/y', 'x/y/z'])
    expect(flattenTagTree(tree, new Set(['x'])).map(n => n.tag)).toEqual(['w', 'x'])
  })
})

describe('misc', () => {
  it('gives stable colours, shared within a branch', () => {
    expect(tagColor('work')).toBe(tagColor('WORK'))
    expect(tagColor('work/client')).toBe(tagColor('work'))
    expect(tagColor('x')).toMatch(/^#[0-9a-f]{6}$/)
  })
  it('splits FTS snippets into highlighted parts', () => {
    expect(snippetParts('a \u0001boil\u0002er b')).toEqual([{ text: 'a ', hit: false }, { text: 'boil', hit: true }, { text: 'er b', hit: false }])
    expect(snippetParts('plain')).toEqual([{ text: 'plain', hit: false }])
  })
})

describe('appendTagToContent', () => {
  const doc = (...paras: string[]) => JSON.stringify({ type: 'doc', content: paras.map(t => ({ type: 'paragraph', content: t ? [{ type: 'text', text: t }] : [] })) })
  const texts = (json: string) => JSON.parse(json).content.map((p: { content?: { text: string }[] }) => (p.content ?? []).map(c => c.text).join(''))
  it('adds a tag paragraph, then gathers further tags on it', () => {
    const once = appendTagToContent(doc('Hello'), 'Work')
    expect(texts(once)).toEqual(['Hello', '#work'])
    expect(texts(appendTagToContent(once, 'todo'))).toEqual(['Hello', '#work #todo'])
  })
  it('skips tags already present and handles empty / plain text', () => {
    expect(texts(appendTagToContent(doc('see #work'), 'work'))).toEqual(['see #work'])
    expect(texts(appendTagToContent('', 'a'))).toEqual(['#a'])
    expect(texts(appendTagToContent('line one\nline two', 'b'))).toEqual(['line one', 'line two', '#b'])
  })
})

describe('projectTag', () => {
  it('slugs project names into tags', () => {
    expect(projectTag('Website refresh')).toBe('website-refresh')
    expect(projectTag('  Q3 / Launch!! ')).toBe('q3-launch')
    expect(projectTag('Café Ürün')).toBe('café-ürün')
    expect(projectTag('---')).toBeNull()
  })
})
