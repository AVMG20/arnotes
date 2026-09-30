# Notes (knowledge base) + shared rich text editor — build contract

Shared contract for the agents building this in parallel. Change it only if you must, and then say so in
`docs/CHANGELOG.md`. Inspiration: the user's notes app at `~/tools/asana` (Nuxt + TipTap + `#tag` search);
read `app/components/RichEditor.vue`, `app/components/editor/*`, `app/utils/editor/*`,
`app/composables/useEditorAi.ts`, `server/utils/ai.ts`, `shared/utils/tags.ts`, `app/components/Notes*.vue`,
`app/composables/useNotes.ts`. Do **not** port mermaid / charts.

## 1. Storage format (unchanged, all surfaces)
Rich text is stored as a **TipTap JSON string** (`''` when empty; legacy plain text accepted on load).
Existing node names must stay: `mention {id,label}` (parsed server-side for notifications), `taskList`/`taskItem`
(checklist progress in `src/lib/meta.ts`). New nodes:
- `image {src, alt, width}` — `src` must be a same-origin `/api/...` URL (or `data:`/`blob:` only transiently while uploading); anything else is dropped on parse.
- `fileAttachment {src, name, mime, size}` — inline file chip (download link), same `src` rule.
- `commentAnchor {id}` mark (full preset only, `<span data-comment-id>`, id `^[A-Za-z0-9_-]{6,40}$`) — anchors an inline
  comment (`server/src/note_comments.rs`, `src/lib/editor/comments.ts`); dropped by `fitToSchema` when the id is invalid,
  ignored (text kept) by tags, search, excerpts and Markdown export.
- Tags are **plain text** `#tag` in text nodes (highlighted by a decoration, not a mark). Tag regex (both sides):
  `(^|[^\p{L}\p{N}_/#&])#([\p{L}\p{N}_][\p{L}\p{N}_\-/]{0,62})` — case-insensitive, stored lowercase, not inside `code` marks or `codeBlock`.
  Trailing `/` and `-` are trimmed from a match (`#work/` → `work`), unique, in order of appearance.

## 2. Backend (Rust) — `server/src/notes.rs`, `server/src/ai.rs`
Table `notes(id, group_id, author_id, title, content, tags JSON array text, pinned, visibility, project_id NULL,
created_at, updated_at, deleted_at NULL)`; FTS5 index over title + plain text (+ tags). `visibility`:
- `private` — author only
- `workspace` — every Admin/Member of the group
- `project` — Admins/Members with access to `project_id` (read-only for project viewers)
- **Clients never see, create or touch notes** (since 2026-09-30): every notes endpoint is `403` for them, search/MCP find none,
  realtime note events are employees-only, and the UI hides Notes.
Edit rights: author always; workspace notes: any Admin/Member; project notes: project editor+. Workspace Admins can delete any non-private note.
`pinned` is per note (simple). Tags are recomputed server-side from title + content on every write.

Endpoints (all JSON, same auth/CSRF as the rest; see `docs/API.md` once written):
- `GET /api/notes` → `NoteSummary[]` visible to me, not deleted, newest `updated_at` first
  `NoteSummary = {id, title, excerpt (≤200 chars plain text), tags: string[], pinned, visibility, project_id, author_id, created_at, updated_at}`
- `GET /api/notes/tags` → `{tag, count}[]` over visible notes
- `GET /api/notes/search?q=` → `{id, title, snippet (plain text, matched terms wrapped in \u0001…\u0002), tags, updated_at}[]` (FTS5, prefix match per word, ≤50)
- `POST /api/notes {title?, content?, visibility?='private', project_id?}` → `Note` (= NoteSummary + `content`, `can_edit`)
- `GET /api/notes/{id}` → `Note`
- `PATCH /api/notes/{id} {title?, content?, pinned?, visibility?, project_id?}` → `Note`
- `DELETE /api/notes/{id}` → 204 (soft delete) · `POST /api/notes/{id}/restore` · `GET /api/notes/trash` · `DELETE /api/notes/{id}/permanent`
- `POST /api/notes/{id}/attachments` (multipart `file`) → `{id, name, mime, size, url}` with `url = /api/note-attachments/{id}`; `GET /api/note-attachments/{id}` (same safe headers as task attachments)
- Realtime event `note` `{note: NoteSummary}` / `{id, deleted: true}` to everyone who can see it; live draft events like task descriptions are optional.

AI (`server/src/ai.rs`), OpenAI-compatible chat completions. **Since 2026-09-30 configured per workspace**: an Admin's
OpenRouter key + model + "Improve" prompt (Workspace settings → AI, `server/src/ai_settings.rs`, API in `docs/API.md` →
"Workspace AI settings"), falling back to env `FOLIO_AI_API_KEY`, `FOLIO_AI_BASE_URL` (default `https://openrouter.ai/api/v1`),
`FOLIO_AI_MODEL` (default `openai/gpt-4o-mini`). The UI only uses `improve` (system prompt = the workspace's improve prompt,
user message = the selected text as Markdown); the other actions below remain server-side for API clients / tests:
- `GET /api/ai/config` → `{enabled: bool, model: string|null}`
- `POST /api/ai/stream {action, text?, context?, instruction?, language?}` → `text/plain; charset=utf-8` chunked stream of **markdown** deltas
  (503 `{error}` when disabled, 403 for Clients, per-user rate limit). Actions: `improve`, `fix-spelling`, `shorter`, `longer`,
  `simplify`, `professional`, `casual`, `translate` (instruction = target language), `summarize`, `continue`, `outline`,
  `brainstorm`, `to-checklist`, `explain`, `custom` (instruction), `ask` (answer a question about `context`).
- `POST /api/ai/json {action: 'suggest-tags'|'extract-tasks'|'title', context}` → `{tags: string[]}` / `{tasks: {title, description}[]}` / `{title}`.
Context/text capped server-side (e.g. 24k chars). Never log prompts or keys.

Backend clarifications (implemented in `notes.rs`/`ai.rs`, details in `docs/API.md`):
- Delete / restore / permanent delete **and visibility changes**: the author, or a workspace Admin for non-private notes.
  Clients can't create notes at all; `project` needs project editor+.
- `project_id` is only kept for `project` notes; a non-null `project_id` without `visibility` implies `project`.
  Deleting a project turns its notes into private notes of their author.
- `GET /api/notes/trash` → `NoteSummary & {deleted_at, deleted_by}`[]; permanent delete requires the note to be in the trash.
- `ask` takes the question in `instruction` (falls back to `text`); rewrite actions need `text` (400 otherwise).
- (follow-up) Stream action `draft-description`: `text` = task title (400 without), `context` = task details → a short description.
- (follow-up) Websocket client message `{type:"note_editing", note_id, active?}` → relayed as `{type:"note_editing", group_id, actor_id, note_id, active}`
  to the note's audience when the sender can edit the live, non-private note (never echoed to the sending socket).
- (follow-up) Note attachments no stored text references (notes, task descriptions, private descriptions, comments, task updates) are deleted
  after > 24 h unreferenced by the hourly job (`note_attachments.unreferenced_since`).

## 3. Shared editor — `src/components/editor/` + `src/lib/editor/`
`src/components/editor/RichEditor.vue` replaces `TaskRichEditor.vue`; `src/components/editor/RichView.vue` replaces `TaskRichView.vue`
(both old files deleted, all usages migrated). Props:
```ts
modelValue: string            // TipTap JSON string
preset: 'simple' | 'full'     // simple = task descriptions, comments, client-friendly; full = notes
variant?: 'document' | 'compact' // compact = bordered composer, Mod+Enter emits submit (simple preset only)
placeholder?: string; label: string; editable?: boolean
mentionables?: Member[]       // @ mentions
tags?: string[]               // known tags for `#` autocomplete (full preset)
upload?: (file: File) => Promise<{ url: string; name: string; mime: string; size: number } | null> // enables paste/drop/insert of images + files
ai?: boolean                  // "Improve" in the selection bubble (hidden if /api/ai/config says disabled, for Clients, or read-only)
```
Emits `update:modelValue`, `focus`, `blur`, `submit`. Exposes `focus()`, `clear()`, `editor`.
- **simple**: StarterKit, links, mentions, checklist, markdown shortcuts, selection bubble menu, `/` block menu (document variant),
  a small **visible toolbar** (bold, italic, strike, code, bullet, numbered, checklist, link, attach) so non-technical clients can format
  without knowing shortcuts; paste/drop images → inline image via `upload`. Toolbar on top of an editable description (document variant), at the
  bottom of composers (compact). AI: "Improve" in the bubble for members (see "AI in the editor" below).
- **full**: everything above plus sticky toolbar (undo/redo, text style dropdown, marks, highlight colours, lists, quote, code block with
  syntax highlight, table picker + table controls, divider, image/file), block drag handle (drag to reorder any top-level block,
  Alt+Shift+↑/↓ to move, handle menu: turn into / duplicate / delete), `#tag` highlight + autocomplete, smart markdown paste,
  resizable images, file chips, AI: "Improve" in the bubble.
- **AI in the editor (2026-09-30, replaces the bubble AI menu, Ctrl/Cmd+J / `/ai` / "Ask AI", the preview block, the task
  toolbar AI menu + "Draft from title" and the note header Suggest tags / Create tasks / Summarize)**: select text → bubble
  **Improve** → the improved text streams **in place** over the selection (`lib/editor/aiRewrite.ts` + `useEditorAi.ts`): each
  chunk re-renders "original document with the selection replaced by the Markdown so far" as a minimal unhistoried diff; the
  region shimmers, new text fades in, an "Improving" pill marks the end; the document is locked meanwhile and intermediate
  states are never emitted (no autosave / live drafts). Done → original restored + final text applied as ONE history step
  (Mod+Z restores the original); Esc (or an error, or unmount) restores the original. One textblock → inline content only (edge
  spaces kept); across blocks → Markdown round trip with the slice wrapped in its lists / quotes and the result slice opened to
  the same depth, so lists, headings and marks survive; `@Label` of mentions in the selection become mentions again.
`RichView` renders the same schema read-only (both presets), clickable links + file chips, tags highlighted.

### 3a. As built (editor agent, 2026-09-30)
- Props as above; `preset` is optional (default `'simple'`), `variant` default `'document'` (the full preset ignores `compact`),
  `placeholder` optional. `preset`/`variant` are read once at creation (remount with a `:key` to change them).
- `upload` result `url` must pass the media rule (same-origin `/api/...`); `image/png|jpeg|gif|webp` become `image` nodes, anything
  else a `fileAttachment` chip. Tasks use `taskUploader(taskId)` from `src/lib/attachments.ts`.
- Exposes `focus()`, `clear()`, `editor` and `aiBusy` (an Improve is streaming). (`runAi` / `aiDraft` were removed 2026-09-30.)
- `focus`/`blur` are emitted for the whole editor (content, toolbar, bubble and its popovers), not just the contenteditable.
- `RichView` props: `content: string`, `preset?: 'simple'|'full'` (full = highlight `#tags`), `small?`, `empty?` (text for '').
- Pure helpers for other code: `src/lib/editor/{content,markdown,tags,urls,schema,ai}.ts` (e.g. `plainText`, `docToMarkdown`,
  `markdownToDoc`, `fitToSchema`, `extractTags`, `safeLinkHref`, `aiConfig`/`loadAiConfig`).
- AI requests: only `{action: 'improve', text}` (selection as Markdown).
