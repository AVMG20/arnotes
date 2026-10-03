import { describe, expect, it } from 'vitest'
import { BUILTIN_PROPERTIES, mergeVisibleOrder, moveKey, moveKeyTo, orderedProperties } from './propertyOrder'
import type { Field } from './types'

const field = (id: number, name: string, position = id): Field => ({ id, project_id: 1, name, kind: 'text', options: [], position })
const keys = (order: string[] | null, fields: Field[]) => orderedProperties({ property_order: order }, fields).map(e => e.key)
const DEFAULT = BUILTIN_PROPERTIES.map(b => b.key as string)

describe('orderedProperties', () => {
  const fields = [field(3, 'Size'), field(7, 'Sprint')]

  it('defaults to built-ins then custom fields', () => {
    expect(keys(null, fields)).toEqual([...DEFAULT, 'field:3', 'field:7'])
    expect(keys([], fields)).toEqual([...DEFAULT, 'field:3', 'field:7'])
    expect(orderedProperties(undefined, [])).toHaveLength(DEFAULT.length)
  })

  it('applies the saved order', () => {
    const order = ['field:7', 'due_date', 'status']
    expect(keys(order, fields).slice(0, 3)).toEqual(order)
  })

  it('appends anything missing in default order', () => {
    // field:3 and most built-ins are not in the saved list (e.g. a field added later).
    expect(keys(['cycle', 'field:7'], fields)).toEqual(['cycle', 'field:7', 'status', 'priority', 'assignee', 'labels', 'start_date', 'due_date', 'estimate', 'field:3'])
  })

  it('drops unknown / deleted keys and duplicates', () => {
    expect(keys(['field:99', 'nope', 'due_date', 'due_date', 'field:3'], fields))
      .toEqual(['due_date', 'field:3', 'status', 'priority', 'assignee', 'labels', 'start_date', 'estimate', 'cycle', 'field:7'])
  })

  it('carries labels and fields', () => {
    const entries = orderedProperties(null, fields)
    expect(entries[0]).toMatchObject({ key: 'status', kind: 'builtin', label: 'Status' })
    expect(entries.at(-1)).toMatchObject({ key: 'field:7', kind: 'field', label: 'Sprint' })
  })
})

describe('moving keys', () => {
  const list = ['a', 'b', 'c', 'd']
  it('moves one step', () => {
    expect(moveKey(list, 'b', -1)).toEqual(['b', 'a', 'c', 'd'])
    expect(moveKey(list, 'b', 1)).toEqual(['a', 'c', 'b', 'd'])
    expect(moveKey(list, 'a', -1)).toBe(list)
    expect(moveKey(list, 'd', 1)).toBe(list)
    expect(moveKey(list, 'x', 1)).toBe(list)
  })
  it('moves next to a target', () => {
    expect(moveKeyTo(list, 'a', 'c', false)).toEqual(['b', 'a', 'c', 'd'])
    expect(moveKeyTo(list, 'a', 'c', true)).toEqual(['b', 'c', 'a', 'd'])
    expect(moveKeyTo(list, 'd', 'a', false)).toEqual(['d', 'a', 'b', 'c'])
    expect(moveKeyTo(list, 'a', 'a', true)).toBe(list)
  })
})

describe('mergeVisibleOrder', () => {
  it('reorders visible keys and keeps the others in place', () => {
    expect(mergeVisibleOrder(['status', 'estimate', 'priority', 'cycle', 'labels'], ['labels', 'status', 'priority']))
      .toEqual(['labels', 'estimate', 'status', 'cycle', 'priority'])
    expect(mergeVisibleOrder(['a', 'b'], ['b', 'a'])).toEqual(['b', 'a'])
  })
})
