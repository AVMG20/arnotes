// Mirrors docs/openapi.yml — keep both in sync.
export type Status = 'backlog' | 'todo' | 'in_progress' | 'in_review' | 'done' | 'cancelled'
export type Priority = 'urgent' | 'high' | 'medium' | 'low' | 'none'
export type FieldKind = 'text' | 'number' | 'duration' | 'select' | 'multi_select' | 'date' | 'checkbox' | 'url' | 'person'
export type Role = 'Admin' | 'Member' | 'Client'

export type MemberStatus = 'active' | 'away' | 'busy'
export interface Member {
  id: number; name: string; email: string; color: string; role: Role
  status?: MemberStatus; status_text?: string; status_until?: string | null   // UTC "YYYY-MM-DD HH:MM:SS"
  /** Workspace agent (Workspace settings → API & MCP): an API / MCP identity that can't sign in. */
  agent?: boolean
  /** Agent kept out of the people lists and pickers; it still shows as the author of its work. */
  hidden?: boolean
}
export type NotificationKind = 'assigned' | 'mentioned' | 'commented' | 'status_changed' | 'due_soon'
export interface InboxNotification {
  id: number; kind: NotificationKind; source: '' | 'comment' | 'description' | 'tomorrow' | 'today' | 'overdue' | 'note_comment' | 'note_reply'
  /** About a task, or (`note_id` set) a note comment — then the task fields are null and `comment_id` is the note comment. */
  task_id: number | null; project_id: number | null; actor_id: number | null; comment_id: number | null
  snippet: string; created_at: string; read_at: string | null; archived_at: string | null
  /** Snoozed until (UTC); set only in the Snoozed view. `resurfaced_at`: when a snooze ended — the sort time from then on. */
  snoozed_until?: string | null; resurfaced_at?: string | null
  task: { id: number; project_id: number; seq: number; title: string; status: Status; priority: Priority; identifier: string; state_id?: number | null } | null
  note_id?: number | null; note?: { id: number; title: string } | null
}
/** A Home "Today" pin (today.rs): `day` = the member's local day it was pinned for. */
export interface TodayPin { task_id: number; day: string; position: number }
export interface Group { id: number; name: string; role: Role; done_button?: boolean }
/** A pending (unused, unexpired) workspace invite. The link itself cannot be recovered: tokens are stored hashed. */
export interface PendingInvite { id: number; email: string | null; created_at: string; expires_at: string; created_by: number | null; created_by_name: string | null }
export interface Project {
  id: number; name: string; description: string; color: string; icon: string
  identifier: string; lead_id: number | null; created_at: string
  /** Saved task-property order (built-in keys and `field:<id>`); null = default order. */
  property_order?: string[] | null
  /** Properties kept out of list rows, board cards and Table columns (same keys); the task panel still shows them. Never estimate / cycle. */
  hidden_properties?: string[]
  /** The project uses Cycles (Project settings → Properties). */
  cycles_enabled?: boolean
}
export interface ArchivedProject {
  id: number; name: string; description: string; color: string; icon: string; identifier: string
  archived_at: string; archived_by: number | null; task_count: number
}
export interface Label { id: number; name: string; color: string }
export interface FieldOption { id: string; label: string; color: string }
export interface Field { id: number; project_id: number; name: string; kind: FieldKind; options: FieldOption[]; position: number }
export type FieldValue = string | number | boolean | string[] | null
export interface Task {
  id: number; project_id: number; seq: number; parent_id: number | null
  title: string; description: string; status: Status; priority: Priority
  assignee_id: number | null; start_date: string | null; due_date: string | null
  position: number; label_ids: number[]; fields: Record<string, FieldValue>
  created_by: number | null; created_at: string; updated_at: string; completed_at: string | null
  /** Number of file attachments (server-computed). */
  attachments?: number
  /** Workflow state (project_states); `status` is the legacy status of its category. */
  state_id?: number | null
  /** Estimate on the project's scale (null = none) and cycle of the same project (server: cycles.rs). */
  estimate?: number | null
  cycle_id?: number | null
  /** Snapshot tasks only: `description` is sent as "" and this says whether there is one (loadTaskDescription). */
  has_description?: boolean
  /** Snapshot tasks only: checklist [done, total] of the left-out description. */
  checklist?: [number, number]
}
/** Per-project estimate scale: off | points (1,2,3,5,8,13) | linear (0–10). */
export type EstimateScale = 'off' | 'points' | 'linear'
/** A date-boxed cycle (sprint). `completed_at` is set by "Complete cycle"; current/upcoming derive from the dates. */
export interface Cycle { id: number; project_id: number; name: string; start_date: string; end_date: string; created_by: number | null; created_at: string; completed_at: string | null }
/** Workflow state category — drives icon + semantics (completed/cancelled = closed). */
export type StateCategory = 'backlog' | 'unstarted' | 'started' | 'review' | 'completed' | 'cancelled'
export interface ProjectState { id: number; project_id: number; name: string; color: string; category: StateCategory; position: number }
export type RelationKind = 'blocks' | 'relates_to' | 'duplicate_of'
/** One row per task pair; "blocked by" is the inverse of `blocks`. */
export interface TaskRelation { id: number; task_id: number; related_id: number; kind: RelationKind; created_by: number | null; created_at: string }
export interface Attachment { id: number; task_id: number; member_id: number | null; filename: string; mime: string; size: number; created_at: string }
export interface ActivityItem { id: number; task_id: number; member_id: number | null; content: string; kind: 'comment' | 'note' | 'event'; created_at: string }
export interface Reaction { emoji: string; member_ids: number[] }
/** A task comment: optionally a one-level reply (`parent_id`), editable by its author, with emoji reactions.
 * `private`: employees only (Admins and Members); replies inherit their thread's flag. */
export interface CommentItem extends ActivityItem { kind: 'comment'; parent_id: number | null; edited_at: string | null; private: boolean; reactions: Reaction[] }
export interface TaskActivity { updates: ActivityItem[]; comments: CommentItem[] }
/** Saved view config — opaque to the server; the frontend owns its shape. */
export interface SavedViewConfig { layout?: ViewKind; groupBy?: GroupBy; filters?: Partial<Filters> }
export interface SavedView {
  id: number; project_id: number; owner_id: number; name: string; config: SavedViewConfig
  shared: boolean; position: number; created_at: string; updated_at: string
}
/** Project trash entry (`GET /projects/{id}/trash`): root of a deletion + how many sub-tasks went with it. */
export interface TrashItem { task: Task; deleted_at: string; deleted_by: number | null; subtasks: number }
/** Project-level access. Workspace Admins implicitly have `admin` on every project; Clients are always `viewer`. */
export type ProjectRole = 'admin' | 'editor' | 'viewer'
export interface ProjectMember { project_id: number; member_id: number; role: ProjectRole }
export interface Workspace { group: Group; projects: Project[]; members: Member[]; tasks: Task[]; labels: Label[]; fields: Field[]; project_members: ProjectMember[]; states?: ProjectState[]; relations?: TaskRelation[]; saved_views?: SavedView[]; cycles?: Cycle[]; estimate_scales?: Record<string, EstimateScale> }

/** The signed-in user's sidebar place of a project (server project_prefs.rs): favourite + index inside its list. */
export interface ProjectPref { project_id: number; favorite: boolean; position: number | null }
// Declaration merging keeps the long `Workspace` line above untouched.
export interface Workspace { project_prefs?: ProjectPref[] }

export type TaskPatch =Partial<Pick<Task, 'title' | 'description' | 'status' | 'state_id' | 'priority' | 'assignee_id' | 'start_date' | 'due_date' | 'position' | 'project_id' | 'parent_id' | 'label_ids' | 'estimate' | 'cycle_id'>> & { fields?: Record<string, FieldValue> }
export type TaskCreate = Partial<Omit<TaskPatch, 'project_id'>> & { project_id: number; title: string }

export type ViewKind = 'list' | 'board' | 'table' | 'calendar' | 'timeline'
export type GroupBy = 'status' | 'priority' | 'assignee' | 'label' | 'cycle' | 'none'
export type Route =
  | { name: 'home' }
  | { name: 'project'; projectId: number; view: ViewKind }
  | { name: 'project-settings'; projectId: number; tab?: string }
  | { name: 'cycles'; projectId: number; cycleId?: number }
  | { name: 'members' }
  | { name: 'inbox' }
  | { name: 'profile' }
  | { name: 'admin' }
  | { name: 'settings' }
  | { name: 'notes'; noteId?: number | null; trash?: boolean }

export interface Filters {
  search: string
  statuses: Status[]
  /** Workflow state ids (project views); empty = all. */
  states?: number[]
  /** Cycle ids (project views); null = no cycle; empty = all. */
  cycles?: (number | null)[]
  priorities: Priority[]
  assignees: (number | null)[]   // null = unassigned
  labels: number[]
  showCompleted: boolean
  showSubtasks: boolean
}

// ---------- notes (docs/NOTES_SPEC.md §2) ----------
export type NoteVisibility = 'private' | 'workspace' | 'project'
export interface NoteSummary {
  id: number; title: string; excerpt: string; tags: string[]; pinned: boolean
  visibility: NoteVisibility; project_id: number | null; author_id: number | null
  created_at: string; updated_at: string
  /** Only on `GET /notes/trash` entries. */
  deleted_at?: string | null
}
export interface Note extends NoteSummary { content: string; can_edit: boolean }
export type NotePatch = Partial<Pick<Note, 'title' | 'content' | 'pinned' | 'visibility' | 'project_id'>>
/** `GET /notes/search` hit; `snippet` wraps matched terms in \u0001…\u0002. */
export interface NoteSearchHit { id: number; title: string; snippet: string; tags: string[]; updated_at: string }
export interface NoteTagCount { tag: string; count: number }
export interface NoteUpload { id: number; name: string; mime: string; size: number; url: string }
/** Inline note comment (`/notes/{id}/comments`, server/src/note_comments.rs). `anchor` = id of the `commentAnchor` mark, null when made without edit rights. */
export interface NoteComment {
  id: number; note_id: number; author_id: number | null; anchor: string | null; quote: string; body: string
  resolved_at: string | null; resolved_by: number | null; created_at: string; updated_at: string
  /** Top-level comment this replies to (one level; replies have no anchor / quote). */
  parent_id?: number | null
}
