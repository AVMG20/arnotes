import { describe, expect, it } from 'vitest'
import { groupPatch, groupTasks } from './grouping'
import type { Label, Member, ProjectState, Task } from '@/lib/types'

const task = (id: number, patch: Partial<Task> = {}): Task => ({
  id, project_id: 1, seq: id, parent_id: null, title: `Task ${id}`, description: '', status: 'todo', priority: 'none',
  assignee_id: null, start_date: null, due_date: null, position: id * 1024, label_ids: [], fields: {},
  created_by: null, created_at: '', updated_at: '', completed_at: null, ...patch,
})
const members: Member[] = [
  { id: 2, name: 'Zoe', email: 'z@x', color: '#000000', role: 'Member' },
  { id: 1, name: 'Ann', email: 'a@x', color: '#000000', role: 'Admin' },
  { id: 3, name: 'Client', email: 'c@x', color: '#000000', role: 'Client' },
]
const labels: Label[] = [{ id: 7, name: 'Bug', color: '#ff0000' }]
const tasks = [task(1, { status: 'done', assignee_id: 1, label_ids: [7] }), task(2, { priority: 'high' }), task(3, { assignee_id: 2 })]

describe('groupTasks', () => {
  it('groups by legacy status with every status column', () => {
    const groups = groupTasks(tasks, 'status', { members, labels })
    expect(groups.map(g => g.id)).toEqual(['backlog', 'todo', 'in_progress', 'in_review', 'done', 'cancelled'])
    expect(groups.find(g => g.id === 'todo')!.tasks.map(t => t.id)).toEqual([2, 3])
    expect(groupPatch(groups.find(g => g.id === 'done')!, tasks[1])).toEqual({ status: 'done' })
  })

  it('groups by workflow state, falling back to the status category', () => {
    const states: ProjectState[] = [
      { id: 10, project_id: 1, name: 'Todo', color: '#aaaaaa', category: 'unstarted', position: 1 },
      { id: 11, project_id: 1, name: 'Shipped', color: '#00ff00', category: 'completed', position: 2 },
    ]
    const groups = groupTasks([...tasks, task(4, { state_id: 11, status: 'done' })], 'status', { members, labels, states })
    expect(groups.map(g => g.label)).toEqual(['Todo', 'Shipped'])
    expect(groups[1].tasks.map(t => t.id)).toEqual([1, 4])
    expect(groupPatch(groups[1], tasks[1])).toEqual({ state_id: 11 })
    expect(groupPatch(groups[1], task(4, { state_id: 11 }))).toEqual({})
  })

  it('groups by assignee (no Clients, sorted, "No assignee" first)', () => {
    const groups = groupTasks(tasks, 'assignee', { members, labels })
    expect(groups.map(g => g.label)).toEqual(['No assignee', 'Ann', 'Zoe'])
    expect(groups[0].tasks.map(t => t.id)).toEqual([2])
    expect(groupPatch(groups[0], tasks[0])).toEqual({ assignee_id: null })
  })

  it('groups by label and adds labels on drop', () => {
    const groups = groupTasks(tasks, 'label', { members, labels })
    expect(groups.map(g => g.label)).toEqual(['Bug', 'No label'])
    expect(groups[1].tasks.map(t => t.id)).toEqual([2, 3])
    expect(groupPatch(groups[0], tasks[1])).toEqual({ label_ids: [7] })
    expect(groupPatch(groups[1], tasks[0])).toEqual({ label_ids: [] })
  })

  it('groups by priority and supports no grouping', () => {
    expect(groupTasks(tasks, 'priority', { members, labels }).find(g => g.id === 'high')!.tasks.map(t => t.id)).toEqual([2])
    expect(groupTasks(tasks, 'none', { members, labels })).toHaveLength(1)
  })
})
