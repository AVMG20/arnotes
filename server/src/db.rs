// Schema creation, idempotent migration of the legacy pre-groups/pre-fields database, and demo seeding.
use rand_core::{OsRng, RngCore};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;

/// Integer ids as an SQL list for `IN (...)` (ids are numbers, so inlining them is safe); `NULL`
/// for none, which matches nothing.
pub fn id_list(ids: impl IntoIterator<Item = i64>) -> String {
    let list = ids.into_iter().map(|id| id.to_string()).collect::<Vec<_>>().join(",");
    if list.is_empty() { "NULL".into() } else { list }
}

pub fn has_column(db: &Connection, table: &str, col: &str) -> rusqlite::Result<bool> {
    Ok(db.prepare(&format!("PRAGMA table_info({table})"))?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .iter()
        .any(|n| n == col))
}

fn table_exists(db: &Connection, table: &str) -> rusqlite::Result<bool> {
    db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)", [table], |r| r.get(0))
}

pub fn gen_id() -> String {
    let mut bytes = [0u8; 4];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Derives a 2-5 char uppercase identifier from a project name, avoiding collisions with `taken`.
pub fn derive_identifier(name: &str, taken: &[String]) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let mut base: String = if words.len() >= 2 {
        words.iter().take(5).filter_map(|w| w.chars().find(|c| c.is_alphanumeric())).collect::<String>().to_uppercase()
    } else {
        name.chars().filter(|c| c.is_alphanumeric()).take(4).collect::<String>().to_uppercase()
    };
    while base.chars().count() < 2 { base.push('X'); }
    if base.chars().count() > 5 { base = base.chars().take(5).collect(); }
    if taken.iter().all(|t| !t.eq_ignore_ascii_case(&base)) { return base; }
    let stem: String = base.chars().take(4).collect();
    for n in 2..1000 {
        let candidate = format!("{stem}{n}");
        let candidate: String = candidate.chars().take(5).collect();
        if taken.iter().all(|t| !t.eq_ignore_ascii_case(&candidate)) { return candidate; }
    }
    base
}

/// Creates the full current schema on a fresh database (all `IF NOT EXISTS`, so harmless to
/// re-run) and migrates any legacy tables (pre-groups, pre-fields, pre-subtasks) in place.
/// Demo seeding is a separate step (`seed_demo`, called by `main::open_state_with` after this) —
/// this function never seeds and never depends on demo mode.
pub fn init(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("PRAGMA journal_mode = WAL;")?;
    // Project access control arrived with `project_members`; remember whether this DB predates it
    // so existing projects are backfilled exactly once (see step 6).
    let had_project_members = table_exists(db, "project_members")?;

    // --- 1. Fresh-install schema (no-ops on an already-migrated database) -----------------
    db.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS members (
          id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT NOT NULL UNIQUE,
          color TEXT NOT NULL DEFAULT '#b7a4e8', role TEXT NOT NULL DEFAULT 'Member',
          password_hash TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS groups (
          id INTEGER PRIMARY KEY, name TEXT NOT NULL,
          created_by INTEGER REFERENCES members(id) ON DELETE SET NULL,
          created_at TEXT NOT NULL DEFAULT (datetime('now')),
          cycles_enabled INTEGER NOT NULL DEFAULT 0,
          done_button INTEGER NOT NULL DEFAULT 1
        );
        CREATE TABLE IF NOT EXISTS group_members (
          group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
          member_id INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
          role TEXT NOT NULL CHECK(role IN ('Admin','Member','Client')),
          PRIMARY KEY(group_id,member_id)
        );
        CREATE TABLE IF NOT EXISTS group_invites (
          id INTEGER PRIMARY KEY,
          group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
          email TEXT, token_hash TEXT NOT NULL,
          created_by INTEGER REFERENCES members(id) ON DELETE SET NULL,
          expires_at TEXT NOT NULL, used_at TEXT
        );
        CREATE TABLE IF NOT EXISTS projects (
          id INTEGER PRIMARY KEY, group_id INTEGER REFERENCES groups(id) ON DELETE CASCADE,
          name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '',
          color TEXT NOT NULL DEFAULT '#8078e9', icon TEXT NOT NULL DEFAULT 'layers',
          identifier TEXT NOT NULL DEFAULT '', lead_id INTEGER REFERENCES members(id) ON DELETE SET NULL,
          created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE TABLE IF NOT EXISTS labels (
          id INTEGER PRIMARY KEY, group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
          name TEXT NOT NULL, color TEXT NOT NULL DEFAULT '#a3a3a3'
        );
        CREATE TABLE IF NOT EXISTS fields (
          id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
          name TEXT NOT NULL, kind TEXT NOT NULL,
          options TEXT NOT NULL DEFAULT '[]', position INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS tasks (
          id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
          seq INTEGER NOT NULL DEFAULT 1,
          parent_id INTEGER REFERENCES tasks(id) ON DELETE CASCADE,
          title TEXT NOT NULL, description TEXT NOT NULL DEFAULT '',
          status TEXT NOT NULL DEFAULT 'todo' CHECK(status IN ('backlog','todo','in_progress','in_review','done','cancelled')),
          priority TEXT NOT NULL DEFAULT 'none' CHECK(priority IN ('urgent','high','medium','low','none')),
          assignee_id INTEGER REFERENCES members(id) ON DELETE SET NULL,
          start_date TEXT, due_date TEXT,
          position REAL NOT NULL DEFAULT 0,
          created_by INTEGER REFERENCES members(id) ON DELETE SET NULL,
          created_at TEXT NOT NULL DEFAULT (datetime('now')),
          updated_at TEXT NOT NULL DEFAULT (datetime('now')),
          completed_at TEXT
        );
        CREATE TABLE IF NOT EXISTS task_labels (
          task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
          label_id INTEGER NOT NULL REFERENCES labels(id) ON DELETE CASCADE,
          PRIMARY KEY(task_id,label_id)
        );
        CREATE TABLE IF NOT EXISTS task_field_values (
          task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
          field_id INTEGER NOT NULL REFERENCES fields(id) ON DELETE CASCADE,
          value TEXT NOT NULL,
          PRIMARY KEY(task_id,field_id)
        );
        CREATE TABLE IF NOT EXISTS task_private_descriptions (
          task_id INTEGER PRIMARY KEY REFERENCES tasks(id) ON DELETE CASCADE,
          content TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS task_updates (
          id INTEGER PRIMARY KEY, task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
          member_id INTEGER REFERENCES members(id) ON DELETE SET NULL,
          kind TEXT NOT NULL DEFAULT 'note' CHECK(kind IN ('note','event')),
          content TEXT NOT NULL, created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE TABLE IF NOT EXISTS comments (
          id INTEGER PRIMARY KEY, task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
          member_id INTEGER REFERENCES members(id) ON DELETE SET NULL,
          content TEXT NOT NULL, created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_task_updates_task ON task_updates(task_id,id);
        CREATE INDEX IF NOT EXISTS idx_comments_task ON comments(task_id,id);
        CREATE TABLE IF NOT EXISTS project_members (
          project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
          member_id INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
          role TEXT NOT NULL CHECK(role IN ('admin','editor','viewer')),
          PRIMARY KEY(project_id,member_id)
        );
        CREATE INDEX IF NOT EXISTS idx_project_members_member ON project_members(member_id,project_id);
        -- Task attachments (attachments.rs). Files live on disk under their random storage_key;
        -- the trigger queues the key of every removed row (incl. FK cascades) for file deletion.
        CREATE TABLE IF NOT EXISTS attachments (
          id INTEGER PRIMARY KEY, task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
          member_id INTEGER REFERENCES members(id) ON DELETE SET NULL,
          filename TEXT NOT NULL, mime TEXT NOT NULL, size INTEGER NOT NULL,
          storage_key TEXT NOT NULL UNIQUE, created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_attachments_task ON attachments(task_id,id);
        CREATE TABLE IF NOT EXISTS attachment_trash (storage_key TEXT PRIMARY KEY);
        CREATE TRIGGER IF NOT EXISTS attachments_trash AFTER DELETE ON attachments BEGIN
          INSERT OR IGNORE INTO attachment_trash(storage_key) VALUES(old.storage_key);
        END;
        "#,
    )?;

    // --- 2. Column-level migrations for tables that pre-date a field ----------------------
    if !has_column(db, "members", "password_hash")? {
        db.execute("ALTER TABLE members ADD COLUMN password_hash TEXT NOT NULL DEFAULT ''", [])?;
    }
    if !has_column(db, "task_updates", "kind")? {
        db.execute("ALTER TABLE task_updates ADD COLUMN kind TEXT NOT NULL DEFAULT 'note'", [])?;
    }
    if !has_column(db, "groups", "cycles_enabled")? {
        db.execute("ALTER TABLE groups ADD COLUMN cycles_enabled INTEGER NOT NULL DEFAULT 0", [])?;
    }
    if !has_column(db, "groups", "done_button")? {
        db.execute("ALTER TABLE groups ADD COLUMN done_button INTEGER NOT NULL DEFAULT 1", [])?;
    }
    if !has_column(db, "projects", "group_id")? {
        db.execute("ALTER TABLE projects ADD COLUMN group_id INTEGER REFERENCES groups(id)", [])?;
    }
    if !has_column(db, "projects", "lead_id")? {
        db.execute("ALTER TABLE projects ADD COLUMN lead_id INTEGER REFERENCES members(id) ON DELETE SET NULL", [])?;
    }
    let identifier_missing = !has_column(db, "projects", "identifier")?;
    if identifier_missing {
        db.execute("ALTER TABLE projects ADD COLUMN identifier TEXT NOT NULL DEFAULT ''", [])?;
    }

    // --- 3. Rebuild `tasks` if it predates seq/parent_id/start_date/etc -------------------
    if table_exists(db, "tasks")? && !has_column(db, "tasks", "seq")? {
        if !has_column(db, "tasks", "board_status")? {
            db.execute("ALTER TABLE tasks ADD COLUMN board_status TEXT NOT NULL DEFAULT ''", [])?;
        }
        db.execute_batch("PRAGMA foreign_keys = OFF;")?;
        db.execute_batch(
            r#"
            CREATE TABLE tasks_new (
              id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
              seq INTEGER NOT NULL DEFAULT 1,
              parent_id INTEGER REFERENCES tasks_new(id) ON DELETE CASCADE,
              title TEXT NOT NULL, description TEXT NOT NULL DEFAULT '',
              status TEXT NOT NULL DEFAULT 'todo' CHECK(status IN ('backlog','todo','in_progress','in_review','done','cancelled')),
              priority TEXT NOT NULL DEFAULT 'none' CHECK(priority IN ('urgent','high','medium','low','none')),
              assignee_id INTEGER REFERENCES members(id) ON DELETE SET NULL,
              start_date TEXT, due_date TEXT,
              position REAL NOT NULL DEFAULT 0,
              created_by INTEGER REFERENCES members(id) ON DELETE SET NULL,
              created_at TEXT NOT NULL DEFAULT (datetime('now')),
              updated_at TEXT NOT NULL DEFAULT (datetime('now')),
              completed_at TEXT
            );
            "#,
        )?;
        db.execute(
            r#"INSERT INTO tasks_new (id,project_id,seq,parent_id,title,description,status,priority,assignee_id,start_date,due_date,position,created_by,created_at,updated_at,completed_at)
               SELECT id, project_id,
                 ROW_NUMBER() OVER (PARTITION BY project_id ORDER BY id),
                 NULL, title, description,
                 CASE WHEN board_status='backlog' THEN 'backlog'
                      WHEN status IN ('backlog','todo','in_progress','in_review','done','cancelled') THEN status
                      ELSE 'todo' END,
                 CASE WHEN priority IN ('urgent','high','medium','low','none') THEN priority ELSE 'medium' END,
                 assignee_id, NULL, due_date, CAST(position AS REAL), NULL, created_at, created_at,
                 CASE WHEN status IN ('done','cancelled') THEN created_at ELSE NULL END
               FROM tasks"#,
            [],
        )?;
        db.execute_batch(
            r#"
            DROP TABLE tasks;
            ALTER TABLE tasks_new RENAME TO tasks;
            CREATE INDEX IF NOT EXISTS idx_tasks_project_status ON tasks(project_id,status,position);
            CREATE INDEX IF NOT EXISTS idx_tasks_parent ON tasks(parent_id);
            "#,
        )?;
        db.execute_batch("PRAGMA foreign_keys = ON;")?;
    }
    db.execute("CREATE INDEX IF NOT EXISTS idx_tasks_project_status ON tasks(project_id,status,position)", [])?;
    db.execute("CREATE INDEX IF NOT EXISTS idx_tasks_parent ON tasks(parent_id)", [])?;

    // --- 4. Backfill project identifiers now that the column definitely exists ------------
    if identifier_missing {
        let rows: Vec<(i64, i64, String)> = db
            .prepare("SELECT id, COALESCE(group_id,0), name FROM projects ORDER BY COALESCE(group_id,0), id")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut taken: HashMap<i64, Vec<String>> = HashMap::new();
        for (id, group_id, name) in rows {
            let list = taken.entry(group_id).or_default();
            let ident = derive_identifier(&name, list);
            list.push(ident.clone());
            db.execute("UPDATE projects SET identifier=? WHERE id=?", params![ident, id])?;
        }
    }
    // Any project that still has an empty identifier (edge case: renamed to '') gets one too.
    {
        let rows: Vec<(i64, i64, String)> = db
            .prepare("SELECT id, COALESCE(group_id,0), name FROM projects WHERE identifier='' ORDER BY COALESCE(group_id,0), id")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if !rows.is_empty() {
            let mut taken: HashMap<i64, Vec<String>> = HashMap::new();
            for group_id in db.prepare("SELECT DISTINCT COALESCE(group_id,0) FROM projects")?.query_map([], |r| r.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()? {
                let list: Vec<String> = db.prepare("SELECT identifier FROM projects WHERE COALESCE(group_id,0)=? AND identifier<>''")?
                    .query_map([group_id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
                taken.insert(group_id, list);
            }
            for (id, group_id, name) in rows {
                let list = taken.entry(group_id).or_default();
                let ident = derive_identifier(&name, list);
                list.push(ident.clone());
                db.execute("UPDATE projects SET identifier=? WHERE id=?", params![ident, id])?;
            }
        }
    }
    db.execute("CREATE UNIQUE INDEX IF NOT EXISTS idx_projects_group_identifier ON projects(group_id,identifier)", [])?;
    db.execute("CREATE INDEX IF NOT EXISTS idx_projects_group ON projects(group_id,id)", [])?;
    // Per-request lookups that otherwise scan instance-wide tables (every workspace's rows):
    // the snapshot's fields + labels, the member's group list, and login by (lower-cased) email.
    db.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_fields_project ON fields(project_id,position);
         CREATE INDEX IF NOT EXISTS idx_labels_group ON labels(group_id);
         CREATE INDEX IF NOT EXISTS idx_group_members_member ON group_members(member_id);
         CREATE INDEX IF NOT EXISTS idx_members_email_lower ON members(lower(email));",
    )?;

    // --- 5. Ensure every member has a password, fold legacy ungrouped data into a group ---
    // Legacy members without a password get a locked hash ('!' never verifies) so production
    // never ends up with a well-known password. (Demo accounts are always inserted with a real
    // hash by `seed_demo`, so this never touches them.)
    db.execute("UPDATE members SET password_hash='!' WHERE password_hash=''", [])?;

    // Only a pre-workspace database (projects without a group) is folded in. Members without a
    // workspace are normal today: people who left or deleted their last one, removed agents.
    let orphan_projects: i64 = db.query_row("SELECT COUNT(*) FROM projects WHERE group_id IS NULL", [], |r| r.get(0))?;
    if orphan_projects > 0 {
        let legacy_id: i64 = match db.query_row("SELECT id FROM groups WHERE name='Studio North' ORDER BY id LIMIT 1", [], |r| r.get(0)).optional()? {
            Some(id) => id,
            None => {
                db.execute(
                    "INSERT INTO groups(name,created_by) VALUES('Studio North',(SELECT id FROM members WHERE lower(email)='olivia@arnotes.team' LIMIT 1))",
                    [],
                )?;
                db.last_insert_rowid()
            }
        };
        db.execute("UPDATE projects SET group_id=? WHERE group_id IS NULL", [legacy_id])?;
        db.execute(
            "INSERT OR IGNORE INTO group_members(group_id,member_id,role) SELECT ?,m.id,m.role FROM members m WHERE NOT EXISTS(SELECT 1 FROM group_members gm WHERE gm.member_id=m.id)",
            [legacy_id],
        )?;
        // Projects may have been folded in after identifiers were assigned; backfill any blanks.
        let blanks: Vec<(i64, String)> = db.prepare("SELECT id,name FROM projects WHERE group_id=? AND identifier=''")?
            .query_map([legacy_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        if !blanks.is_empty() {
            let mut taken: Vec<String> = db.prepare("SELECT identifier FROM projects WHERE group_id=? AND identifier<>''")?
                .query_map([legacy_id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
            for (id, name) in blanks {
                let ident = derive_identifier(&name, &taken);
                taken.push(ident.clone());
                db.execute("UPDATE projects SET identifier=? WHERE id=?", params![ident, id])?;
            }
        }
    }

    augment_existing_groups(db)?;
    // --- 6. Project access backfill (once, when upgrading a DB that predates project_members):
    // keep today's behaviour — employees become editors, Clients viewers, the lead admin.
    // Projects that already have rows (e.g. the fresh demo seed) are left alone.
    if !had_project_members {
        db.execute(
            "INSERT OR IGNORE INTO project_members(project_id,member_id,role)
             SELECT p.id, gm.member_id,
               CASE WHEN gm.role='Client' THEN 'viewer' WHEN p.lead_id=gm.member_id THEN 'admin' ELSE 'editor' END
             FROM projects p JOIN group_members gm ON gm.group_id=p.group_id
             WHERE NOT EXISTS(SELECT 1 FROM project_members x WHERE x.project_id=p.id)",
            [],
        )?;
    }
    db.pragma_update(None, "user_version", 3)?;
    Ok(())
}

/// `ARNOTES_DEMO=1` = demo instance: `main::open_state_with` wipes the whole database + uploads dir
/// on every start and this module reseeds it fresh (see `seed_demo`). Off by default (production).
pub fn demo_enabled() -> bool {
    match std::env::var("ARNOTES_DEMO") {
        Ok(v) => { let v = v.trim(); v != "0" && !v.eq_ignore_ascii_case("false") }
        Err(_) => false,
    }
}

/// Fixed, publicly-known password shared by every seeded demo account. Fine: a demo instance is
/// wiped and reseeded on every deploy and never holds real data.
pub const DEMO_PASSWORD: &str = "arnotes-demo";

const DEMO_MEMBERS: [(&str, &str, &str, &str); 5] = [
    ("Olivia Rhye", "olivia@arnotes.team", "#9b8fe6", "Admin"),
    ("Phoenix Baker", "phoenix@arnotes.team", "#e3a589", "Member"),
    ("Lana Steiner", "lana@arnotes.team", "#83b8b1", "Member"),
    ("Demi Wilkinson", "demi@arnotes.team", "#c29cb8", "Member"),
    ("Client Preview", "client@arnotes.team", "#98a8bc", "Client"),
];

/// Inserts (or refreshes the password hash of) the 5 fixed demo accounts. Returns their ids by
/// email. `members.role` is intentionally left at its default here — the workspace-scoped role
/// that actually matters is set on `group_members` by `seed_demo_content`.
fn seed_demo_members(db: &Connection, demo_password_hash: &str) -> rusqlite::Result<HashMap<&'static str, i64>> {
    let mut member_ids: HashMap<&str, i64> = HashMap::new();
    for (name, email, color, _) in DEMO_MEMBERS {
        db.execute(
            "INSERT INTO members(name,email,color,role,password_hash) VALUES(?,?,?,'Member',?) ON CONFLICT(email) DO UPDATE SET password_hash=excluded.password_hash",
            params![name, email, color, demo_password_hash],
        )?;
        let id: i64 = db.query_row("SELECT id FROM members WHERE email=?", [email], |r| r.get(0))?;
        member_ids.insert(email, id);
    }
    Ok(member_ids)
}

/// Seeds the demo workspace into what `main::open_state_with` has just guaranteed is an empty
/// database (it wipes the SQLite file before opening whenever demo mode is on — see there). Called
/// unconditionally on every demo-mode start; there is no "already seeded" check because the
/// database never has anything else in it by the time this runs.
pub fn seed_demo(db: &Connection, demo_password_hash: &str) -> rusqlite::Result<()> {
    db.execute_batch("BEGIN;")?;
    let member_ids = seed_demo_members(db, demo_password_hash)?;
    let olivia = member_ids["olivia@arnotes.team"];
    db.execute("INSERT INTO groups(name,created_by) VALUES('Studio North',?)", [olivia])?;
    let group_id = db.last_insert_rowid();
    seed_demo_content(db, group_id, &member_ids)?;
    db.execute_batch("COMMIT;")?;
    Ok(())
}

/// Populates an already-created, empty group with the full demo dataset: memberships, 4 projects
/// + access, labels, custom fields, ~31 tasks, a few comments/events.
fn seed_demo_content(db: &Connection, group_id: i64, member_ids: &HashMap<&str, i64>) -> rusqlite::Result<()> {
    let olivia = member_ids["olivia@arnotes.team"];
    let phoenix = member_ids["phoenix@arnotes.team"];
    let lana = member_ids["lana@arnotes.team"];
    let demi = member_ids["demi@arnotes.team"];
    let client = member_ids["client@arnotes.team"];

    for (_, email, _, role) in DEMO_MEMBERS {
        db.execute("INSERT OR REPLACE INTO group_members(group_id,member_id,role) VALUES(?,?,?)", params![group_id, member_ids[email], role])?;
    }

    let projects = [
        ("Website refresh", "A fresh look and feel for our digital home.", "#8c7be8", "sparkles", "WEB", olivia),
        ("Mobile app", "Building a more seamless experience on the go.", "#e3a278", "smartphone", "APP", phoenix),
        ("Brand guidelines", "Making every touchpoint feel unmistakably us.", "#79b4aa", "palette", "BRD", lana),
        ("Product launch", "Everything we need for a great release.", "#8aa6dc", "rocket", "LCH", demi),
    ];
    let mut project_ids: HashMap<&str, i64> = HashMap::new();
    for (name, description, color, icon, identifier, lead_id) in projects {
        db.execute(
            "INSERT INTO projects(group_id,name,description,color,icon,identifier,lead_id) VALUES(?,?,?,?,?,?,?)",
            params![group_id, name, description, color, icon, identifier, lead_id],
        )?;
        project_ids.insert(identifier, db.last_insert_rowid());
    }
    let web = project_ids["WEB"];
    let app = project_ids["APP"];
    let brd = project_ids["BRD"];
    let lch = project_ids["LCH"];

    // Project access: the client only sees WEB and BRD (as viewer); Brand guidelines is restricted
    // to part of the team (Phoenix has no access). Olivia is workspace Admin and sees everything anyway.
    let access: [(i64, i64, &str); 16] = [
        (web, olivia, "admin"), (web, phoenix, "editor"), (web, lana, "editor"), (web, demi, "editor"), (web, client, "viewer"),
        (app, phoenix, "admin"), (app, olivia, "editor"), (app, lana, "editor"), (app, demi, "editor"),
        (brd, lana, "admin"), (brd, demi, "editor"), (brd, client, "viewer"),
        (lch, demi, "admin"), (lch, phoenix, "editor"), (lch, lana, "editor"), (lch, olivia, "editor"),
    ];
    for (project_id, member_id, role) in access {
        db.execute("INSERT OR IGNORE INTO project_members(project_id,member_id,role) VALUES(?,?,?)", params![project_id, member_id, role])?;
    }

    let labels = [
        ("Bug", "#ef4444"), ("Feature", "#6366f1"), ("Design", "#ec4899"), ("Research", "#14b8a6"), ("Chore", "#a3a3a3"),
    ];
    let mut label_ids: HashMap<&str, i64> = HashMap::new();
    for (name, color) in labels {
        db.execute("INSERT INTO labels(group_id,name,color) VALUES(?,?,?)", params![group_id, name, color])?;
        label_ids.insert(name, db.last_insert_rowid());
    }

    // Custom fields on WEB.
    let team_design = gen_id();
    let team_eng = gen_id();
    let team_marketing = gen_id();
    let sprint12 = gen_id();
    let sprint13 = gen_id();
    let sprint14 = gen_id();
    let team_options = serde_json::json!([
        {"id": team_design, "label": "Design", "color": "#ec4899"},
        {"id": team_eng, "label": "Engineering", "color": "#6366f1"},
        {"id": team_marketing, "label": "Marketing", "color": "#f59e0b"},
    ]).to_string();
    let sprint_options = serde_json::json!([
        {"id": sprint12, "label": "Sprint 12", "color": "#a3a3a3"},
        {"id": sprint13, "label": "Sprint 13", "color": "#a3a3a3"},
        {"id": sprint14, "label": "Sprint 14", "color": "#a3a3a3"},
    ]).to_string();
    db.execute("INSERT INTO fields(project_id,name,kind,options,position) VALUES(?,?,?,?,?)", params![web, "Estimate", "number", "[]", 1])?;
    let field_estimate = db.last_insert_rowid();
    db.execute("INSERT INTO fields(project_id,name,kind,options,position) VALUES(?,?,?,?,?)", params![web, "Team", "select", team_options, 2])?;
    let field_team = db.last_insert_rowid();
    db.execute("INSERT INTO fields(project_id,name,kind,options,position) VALUES(?,?,?,?,?)", params![web, "Sprint", "select", sprint_options, 3])?;
    let field_sprint = db.last_insert_rowid();
    db.execute("INSERT INTO fields(project_id,name,kind,options,position) VALUES(?,?,?,?,?)", params![web, "Spec", "url", "[]", 4])?;
    let field_spec = db.last_insert_rowid();
    db.execute("INSERT INTO fields(project_id,name,kind,options,position) VALUES(?,?,?,?,?)", params![web, "Reviewer", "person", "[]", 5])?;
    let field_reviewer = db.last_insert_rowid();

    struct T<'a> { project: i64, title: &'a str, status: &'a str, priority: &'a str, assignee: Option<i64>, start: Option<i32>, due: Option<i32>, labels: &'a [&'a str], parent: Option<usize> }
    let members_slice = [olivia, phoenix, lana, demi];
    let _ = members_slice;
    let tasks: Vec<T> = vec![
        // WEB
        T { project: web, title: "Audit current website", status: "done", priority: "medium", assignee: Some(olivia), start: Some(-9), due: Some(-6), labels: &["Research"], parent: None },
        T { project: web, title: "Explore visual directions", status: "backlog", priority: "high", assignee: Some(phoenix), start: None, due: Some(4), labels: &["Design"], parent: None },
        T { project: web, title: "Write homepage copy", status: "todo", priority: "low", assignee: Some(lana), start: None, due: Some(7), labels: &["Feature"], parent: None },
        T { project: web, title: "Design new homepage", status: "in_progress", priority: "high", assignee: Some(olivia), start: Some(-2), due: Some(3), labels: &["Design", "Feature"], parent: None },
        T { project: web, title: "Design hero section", status: "in_progress", priority: "medium", assignee: Some(olivia), start: Some(-1), due: Some(1), labels: &["Design"], parent: Some(3) },
        T { project: web, title: "Design footer", status: "todo", priority: "low", assignee: Some(demi), start: None, due: Some(5), labels: &[], parent: Some(3) },
        T { project: web, title: "Update component library", status: "in_review", priority: "medium", assignee: Some(demi), start: Some(-3), due: Some(6), labels: &["Chore"], parent: None },
        T { project: web, title: "Fix navbar overlap on mobile", status: "todo", priority: "urgent", assignee: Some(phoenix), start: None, due: Some(1), labels: &["Bug"], parent: None },
        T { project: web, title: "Kickoff & project brief", status: "done", priority: "medium", assignee: Some(olivia), start: Some(-10), due: Some(-8), labels: &[], parent: None },
        T { project: web, title: "Gather stakeholder feedback", status: "done", priority: "low", assignee: Some(lana), start: Some(-4), due: Some(-3), labels: &[], parent: None },
        T { project: web, title: "Deprecate old marketing site", status: "cancelled", priority: "none", assignee: None, start: None, due: None, labels: &[], parent: None },
        T { project: web, title: "Set up analytics dashboard", status: "backlog", priority: "none", assignee: None, start: None, due: Some(20), labels: &["Chore"], parent: None },
        // APP
        T { project: app, title: "Map onboarding flow", status: "backlog", priority: "high", assignee: Some(phoenix), start: None, due: Some(5), labels: &["Feature"], parent: None },
        T { project: app, title: "Prototype dashboard", status: "in_progress", priority: "medium", assignee: Some(olivia), start: Some(-1), due: Some(8), labels: &["Design"], parent: None },
        T { project: app, title: "Wire up chart components", status: "todo", priority: "low", assignee: Some(demi), start: None, due: Some(9), labels: &[], parent: Some(13) },
        T { project: app, title: "Fix crash on login", status: "in_review", priority: "urgent", assignee: Some(lana), start: Some(-1), due: Some(2), labels: &["Bug"], parent: None },
        T { project: app, title: "Push notification research", status: "todo", priority: "medium", assignee: Some(phoenix), start: None, due: Some(15), labels: &["Research"], parent: None },
        T { project: app, title: "Ship v1.2 release", status: "done", priority: "high", assignee: Some(olivia), start: Some(-8), due: Some(-5), labels: &[], parent: None },
        T { project: app, title: "Retire legacy API", status: "cancelled", priority: "none", assignee: None, start: None, due: None, labels: &[], parent: None },
        // BRD
        T { project: brd, title: "Define brand voice", status: "todo", priority: "medium", assignee: Some(lana), start: None, due: Some(9), labels: &["Research"], parent: None },
        T { project: brd, title: "Logo refresh concepts", status: "in_progress", priority: "high", assignee: Some(demi), start: Some(-2), due: Some(6), labels: &["Design"], parent: None },
        T { project: brd, title: "Brand guidelines document", status: "in_review", priority: "medium", assignee: Some(lana), start: Some(-1), due: Some(11), labels: &["Feature"], parent: None },
        T { project: brd, title: "Approve color palette", status: "done", priority: "low", assignee: Some(olivia), start: Some(-3), due: Some(-1), labels: &[], parent: None },
        T { project: brd, title: "Explore rebrand (shelved)", status: "backlog", priority: "none", assignee: None, start: None, due: Some(25), labels: &[], parent: None },
        // LCH
        T { project: lch, title: "Plan launch timeline", status: "todo", priority: "high", assignee: Some(demi), start: None, due: Some(12), labels: &["Feature"], parent: None },
        T { project: lch, title: "Draft press release", status: "in_progress", priority: "medium", assignee: Some(phoenix), start: Some(-2), due: Some(10), labels: &["Chore"], parent: None },
        T { project: lch, title: "Coordinate beta testers", status: "in_review", priority: "high", assignee: Some(olivia), start: Some(-1), due: Some(14), labels: &["Research"], parent: None },
        T { project: lch, title: "Launch day checklist", status: "backlog", priority: "urgent", assignee: None, start: None, due: Some(22), labels: &[], parent: None },
        T { project: lch, title: "Post-launch retro", status: "done", priority: "low", assignee: Some(lana), start: Some(-5), due: Some(-4), labels: &[], parent: None },
        T { project: lch, title: "Collect survey responses", status: "done", priority: "low", assignee: Some(lana), start: Some(-5), due: Some(-4), labels: &[], parent: Some(28) },
        T { project: lch, title: "Cancel Q1 launch event", status: "cancelled", priority: "none", assignee: None, start: None, due: None, labels: &[], parent: None },
    ];

    let mut seq_counter: HashMap<i64, i64> = HashMap::new();
    let mut task_ids: Vec<i64> = Vec::with_capacity(tasks.len());
    for (idx, t) in tasks.iter().enumerate() {
        let seq = { let c = seq_counter.entry(t.project).or_insert(0); *c += 1; *c };
        let parent_id = t.parent.map(|p| task_ids[p]);
        let completed_at_offset = if matches!(t.status, "done" | "cancelled") { t.due.or(Some(0)) } else { None };
        db.execute(
            r#"INSERT INTO tasks(project_id,seq,parent_id,title,description,status,priority,assignee_id,start_date,due_date,position,created_by,created_at,updated_at,completed_at)
               VALUES(?,?,?,?,'',?,?,?, date('now',?), date('now',?), ?, ?, datetime('now',?), datetime('now',?), CASE WHEN ? IS NULL THEN NULL ELSE datetime('now',?) END)"#,
            params![
                t.project, seq, parent_id, t.title, t.status, t.priority, t.assignee,
                t.start.map(|n| format!("{n:+} days")), t.due.map(|n| format!("{n:+} days")),
                (seq as f64) * 1024.0,
                t.assignee.or(Some(olivia)),
                t.start.or(t.due).map(|n| format!("{n:+} days")).unwrap_or_else(|| "+0 days".into()),
                t.start.or(t.due).map(|n| format!("{n:+} days")).unwrap_or_else(|| "+0 days".into()),
                completed_at_offset,
                completed_at_offset.map(|n| format!("{n:+} days")).unwrap_or_default(),
            ],
        )?;
        let id = db.last_insert_rowid();
        task_ids.push(id);
        for label in t.labels {
            db.execute("INSERT INTO task_labels(task_id,label_id) VALUES(?,?)", params![id, label_ids[label]])?;
        }
        let _ = idx;
    }

    // Custom field values on a handful of WEB tasks (index 0..=11 above).
    let web_task = |i: usize| task_ids[i];
    db.execute("INSERT INTO task_field_values(task_id,field_id,value) VALUES(?,?,?)", params![web_task(0), field_estimate, "3"])?;
    db.execute("INSERT INTO task_field_values(task_id,field_id,value) VALUES(?,?,?)", params![web_task(0), field_team, serde_json::json!(team_marketing).to_string()])?;
    db.execute("INSERT INTO task_field_values(task_id,field_id,value) VALUES(?,?,?)", params![web_task(3), field_estimate, "8"])?;
    db.execute("INSERT INTO task_field_values(task_id,field_id,value) VALUES(?,?,?)", params![web_task(3), field_team, serde_json::json!(team_design).to_string()])?;
    db.execute("INSERT INTO task_field_values(task_id,field_id,value) VALUES(?,?,?)", params![web_task(3), field_sprint, serde_json::json!(sprint13).to_string()])?;
    db.execute("INSERT INTO task_field_values(task_id,field_id,value) VALUES(?,?,?)", params![web_task(3), field_spec, serde_json::json!("https://figma.com/file/web-homepage").to_string()])?;
    db.execute("INSERT INTO task_field_values(task_id,field_id,value) VALUES(?,?,?)", params![web_task(3), field_reviewer, serde_json::json!(demi).to_string()])?;
    db.execute("INSERT INTO task_field_values(task_id,field_id,value) VALUES(?,?,?)", params![web_task(6), field_estimate, "5"])?;
    db.execute("INSERT INTO task_field_values(task_id,field_id,value) VALUES(?,?,?)", params![web_task(6), field_team, serde_json::json!(team_eng).to_string()])?;
    db.execute("INSERT INTO task_field_values(task_id,field_id,value) VALUES(?,?,?)", params![web_task(6), field_sprint, serde_json::json!(sprint12).to_string()])?;
    db.execute("INSERT INTO task_field_values(task_id,field_id,value) VALUES(?,?,?)", params![web_task(7), field_estimate, "2"])?;
    db.execute("INSERT INTO task_field_values(task_id,field_id,value) VALUES(?,?,?)", params![web_task(7), field_team, serde_json::json!(team_eng).to_string()])?;
    db.execute("INSERT INTO task_field_values(task_id,field_id,value) VALUES(?,?,?)", params![web_task(7), field_sprint, serde_json::json!(sprint14).to_string()])?;

    // A few comments and events for flavor.
    db.execute("INSERT INTO comments(task_id,member_id,content) VALUES(?,?,?)", params![web_task(3), client, "This is looking great, excited to see it live!"])?;
    db.execute("INSERT INTO comments(task_id,member_id,content) VALUES(?,?,?)", params![web_task(3), phoenix, "Agreed, love the direction on the hero section."])?;
    db.execute("INSERT INTO comments(task_id,member_id,content) VALUES(?,?,?)", params![task_ids[15], lana, "Repro steps are in the linked ticket."])?;
    db.execute("INSERT INTO task_updates(task_id,member_id,kind,content) VALUES(?,?,'event',?)", params![web_task(3), olivia, "changed status from To do to In progress"])?;
    db.execute("INSERT INTO task_updates(task_id,member_id,kind,content) VALUES(?,?,'event',?)", params![web_task(3), olivia, "set priority to High"])?;
    db.execute("INSERT INTO task_updates(task_id,member_id,kind,content) VALUES(?,?,'note',?)", params![web_task(3), demi, "Blocked briefly on final copy, unblocked now."])?;
    db.execute("INSERT INTO task_updates(task_id,member_id,kind,content) VALUES(?,?,'event',?)", params![task_ids[15], lana, "assigned Lana Steiner"])?;

    Ok(())
}

/// For groups whose data predates labels/fields, adds the standard demo set so the feature
/// is visible without touching existing tasks beyond attaching a few sample values.
fn augment_existing_groups(db: &Connection) -> rusqlite::Result<()> {
    let groups: Vec<i64> = db.prepare("SELECT id FROM groups")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for group_id in groups {
        let has_projects: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM projects WHERE group_id=?)", [group_id], |r| r.get(0))?;
        if !has_projects { continue; }

        let label_count: i64 = db.query_row("SELECT COUNT(*) FROM labels WHERE group_id=?", [group_id], |r| r.get(0))?;
        let mut label_ids: HashMap<&str, i64> = HashMap::new();
        if label_count == 0 {
            for (name, color) in [("Bug", "#ef4444"), ("Feature", "#6366f1"), ("Design", "#ec4899"), ("Research", "#14b8a6"), ("Chore", "#a3a3a3")] {
                db.execute("INSERT INTO labels(group_id,name,color) VALUES(?,?,?)", params![group_id, name, color])?;
                label_ids.insert(name, db.last_insert_rowid());
            }
            // Sprinkle labels on a few existing tasks so they're visible immediately.
            let task_ids: Vec<i64> = db.prepare("SELECT t.id FROM tasks t JOIN projects p ON p.id=t.project_id WHERE p.group_id=? ORDER BY t.id LIMIT 6")?
                .query_map([group_id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
            let cycle = ["Bug", "Feature", "Design", "Research", "Chore"];
            for (i, task_id) in task_ids.iter().enumerate() {
                let label = cycle[i % cycle.len()];
                db.execute("INSERT OR IGNORE INTO task_labels(task_id,label_id) VALUES(?,?)", params![task_id, label_ids[label]])?;
            }
        }

        let field_count: i64 = db.query_row("SELECT COUNT(*) FROM fields f JOIN projects p ON p.id=f.project_id WHERE p.group_id=?", [group_id], |r| r.get(0))?;
        if field_count == 0 {
            let project_id: Option<i64> = db.query_row("SELECT id FROM projects WHERE group_id=? ORDER BY id LIMIT 1", [group_id], |r| r.get(0)).optional()?;
            let Some(project_id) = project_id else { continue };
            let design = gen_id();
            let engineering = gen_id();
            let marketing = gen_id();
            let team_options = serde_json::json!([
                {"id": design, "label": "Design", "color": "#ec4899"},
                {"id": engineering, "label": "Engineering", "color": "#6366f1"},
                {"id": marketing, "label": "Marketing", "color": "#f59e0b"},
            ]).to_string();
            db.execute("INSERT INTO fields(project_id,name,kind,options,position) VALUES(?,'Estimate','number','[]',1)", [project_id])?;
            let field_estimate = db.last_insert_rowid();
            db.execute("INSERT INTO fields(project_id,name,kind,options,position) VALUES(?,?,?,?,?)", params![project_id, "Team", "select", team_options, 2])?;
            let field_team = db.last_insert_rowid();
            db.execute("INSERT INTO fields(project_id,name,kind,options,position) VALUES(?,'Spec','url','[]',3)", [project_id])?;
            db.execute("INSERT INTO fields(project_id,name,kind,options,position) VALUES(?,'Reviewer','person','[]',4)", [project_id])?;

            let task_ids: Vec<i64> = db.prepare("SELECT id FROM tasks WHERE project_id=? ORDER BY id LIMIT 4")?
                .query_map([project_id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
            let options = [design, engineering, marketing];
            for (i, task_id) in task_ids.iter().enumerate() {
                db.execute("INSERT OR IGNORE INTO task_field_values(task_id,field_id,value) VALUES(?,?,?)", params![task_id, field_estimate, (i as i64 + 1) * 2])?;
                db.execute("INSERT OR IGNORE INTO task_field_values(task_id,field_id,value) VALUES(?,?,?)", params![task_id, field_team, serde_json::json!(options[i % options.len()]).to_string()])?;
            }
        }
    }
    Ok(())
}
