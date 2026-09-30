import { categoryOfStatus, PRIORITIES, STATUSES, statusOfCategory } from '@/lib/meta'
import type { Cycle, GroupBy, Label, Member, Priority, ProjectState, Status, Task, TaskCreate, TaskPatch } from '@/lib/types'

/** One column/section produced by `groupTasks` — shared by ListView and BoardView. */
export interface TaskGroup {
  id: string
  kind: GroupBy
  label: string
  color: string
  tasks: Task[]
  addDefaults: Partial<TaskCreate>
  statusId?: Status
  /** Workflow state of a status column (project views). */
  state?: ProjectState
  priorityId?: Priority
  memberId?: number | null
  labelId?: number
  /** Cycle of a cycle group; null = "No cycle". */
  cycleId?: number | null
}

export function groupTasks(tasks: Task[], groupBy: GroupBy, ctx: { members: Member[]; labels: Label[]; states?: ProjectState[]; cycles?: Cycle[] }): TaskGroup[] {
  if (groupBy === 'status' && ctx.states?.length) {
    // Columns = the project's workflow states in order. Tasks with an unknown state fall into the
    // first state of their status' category.
    const states = ctx.states
    const home = (t: Task) => states.find(s => s.id === t.state_id) ?? states.find(s => s.category === categoryOfStatus(t.status)) ?? states[0]
    const buckets = new Map<number, Task[]>(states.map(s => [s.id, []]))
    for (const t of tasks) buckets.get(home(t).id)!.push(t)
    return states.map(s => ({
      id: `state-${s.id}`, kind: 'status', label: s.name, color: s.color, statusId: statusOfCategory(s.category), state: s,
      tasks: buckets.get(s.id)!, addDefaults: { state_id: s.id },
    }))
  }
  if (groupBy === 'status') {
    return STATUSES.map(s => ({
      id: s.id, kind: 'status', label: s.label, color: s.color, statusId: s.id,
      tasks: tasks.filter(t => t.status === s.id), addDefaults: { status: s.id },
    }))
  }
  if (groupBy === 'priority') {
    return PRIORITIES.map(p => ({
      id: p.id, kind: 'priority', label: p.label, color: p.color, priorityId: p.id,
      tasks: tasks.filter(t => t.priority === p.id), addDefaults: { priority: p.id },
    }))
  }
  if (groupBy === 'assignee') {
    const members = [...ctx.members].filter(m => m.role !== 'Client').sort((a, b) => a.name.localeCompare(b.name))
    const groups: TaskGroup[] = [{
      id: 'none', kind: 'assignee', label: 'No assignee', color: '#71717a', memberId: null,
      tasks: tasks.filter(t => t.assignee_id == null), addDefaults: { assignee_id: null },
    }]
    for (const m of members) {
      groups.push({
        id: String(m.id), kind: 'assignee', label: m.name, color: m.color, memberId: m.id,
        tasks: tasks.filter(t => t.assignee_id === m.id), addDefaults: { assignee_id: m.id },
      })
    }
    return groups
  }
  if (groupBy === 'label') {
    const groups: TaskGroup[] = ctx.labels.map(l => ({
      id: String(l.id), kind: 'label', label: l.name, color: l.color, labelId: l.id,
      tasks: tasks.filter(t => t.label_ids.includes(l.id)), addDefaults: { label_ids: [l.id] },
    }))
    groups.push({ id: 'none', kind: 'label', label: 'No label', color: '#71717a', tasks: tasks.filter(t => t.label_ids.length === 0), addDefaults: {} })
    return groups
  }
  if (groupBy === 'cycle') {
    // Open cycles by start date; completed ones only while they still hold tasks of the view.
    const cycles = [...(ctx.cycles ?? [])].sort((a, b) => a.start_date.localeCompare(b.start_date) || a.id - b.id)
    const known = new Set(cycles.map(c => c.id))
    const groups: TaskGroup[] = cycles.map(c => ({
      id: `cycle-${c.id}`, kind: 'cycle' as const, label: c.name, color: '#71717a', cycleId: c.id,
      tasks: tasks.filter(t => t.cycle_id === c.id), addDefaults: c.completed_at ? {} : { cycle_id: c.id },
    })).filter((g, i) => !cycles[i].completed_at || g.tasks.length)
    groups.push({ id: 'cycle-none', kind: 'cycle', label: 'No cycle', color: '#71717a', cycleId: null, tasks: tasks.filter(t => t.cycle_id == null || !known.has(t.cycle_id)), addDefaults: {} })
    return groups
  }
  return [{ id: 'all', kind: 'none', label: 'All tasks', color: '#71717a', tasks, addDefaults: {} }]
}

/** What changes to apply to a task dropped into `group` (besides its new position). */
export function groupPatch(group: TaskGroup, task: Task): TaskPatch {
  switch (group.kind) {
    case 'status':
      if (group.state) return task.state_id === group.state.id ? {} : { state_id: group.state.id }
      return group.statusId ? { status: group.statusId } : {}
    case 'priority': return group.priorityId ? { priority: group.priorityId } : {}
    case 'assignee': return { assignee_id: group.memberId ?? null }
    case 'label':
      if (group.labelId == null) return task.label_ids.length ? { label_ids: [] } : {}
      return task.label_ids.includes(group.labelId) ? {} : { label_ids: [...task.label_ids, group.labelId] }
    case 'cycle': return (task.cycle_id ?? null) === (group.cycleId ?? null) ? {} : { cycle_id: group.cycleId ?? null }
    default: return {}
  }
}
