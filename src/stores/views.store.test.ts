import { afterEach, describe, expect, it } from 'vitest'
import type { SavedView } from '@/lib/types'
import { boot, call, cleanup } from './storeHarness'

afterEach(cleanup)
const view = (id: number, filters: object): SavedView => ({ id, project_id: 1, owner_id: 7, name: `V${id}`, config: { layout: 'board', groupBy: 'status', filters }, shared: false, position: id, created_at: '', updated_at: '' })

describe('saved views', () => {
  it('a view saved without a cycle filter clears the current one and is not "modified"', async () => {
    const ws = await boot()
    const views = await import('@/stores/views')
    ws.data.value = { ...ws.data.value, projects: [{ id: 1, name: 'P', identifier: 'P', cycles_enabled: true } as never], saved_views: [view(1, { statuses: ['done'] })] }
    ws.filters.cycles = [3]
    views.applyView(ws.data.value.saved_views![0])
    expect(ws.filters.cycles).toEqual([])
    expect(views.modified.value).toBe(false)
    ws.filters.statuses.push('todo') // must not write into the stored view
    expect(ws.data.value.saved_views![0].config.filters!.statuses).toEqual(['done'])
    expect(views.modified.value).toBe(true)
  })

  it('a failed delete brings back only that view', async () => {
    const ws = await boot()
    const views = await import('@/stores/views')
    ws.data.value = { ...ws.data.value, saved_views: [view(1, {}), view(2, {})] }
    const a = views.deleteView(1), b = views.deleteView(2)
    call('DELETE', '/views/2').answer(204)
    await b
    call('DELETE', '/views/1').answer(500)
    await a
    expect(ws.data.value.saved_views!.map(v => v.id)).toEqual([1])
  })
})
