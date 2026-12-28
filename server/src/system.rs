//! Instance admin page (`#/admin` in the app, API under `/api/system`): who is on this Arnotes
//! instance, and its database backups. Instance admins are the accounts in `ARNOTES_ADMIN_EMAILS`
//! (comma-separated), else the first account created (backup.rs `is_instance_admin`); they sign in
//! normally, there is no separate key.
//!
//! * `GET  /system/overview`                   workspaces, users, backup settings
//! * `GET  /system/backups`                    local snapshots, newest first
//! * `POST /system/backups`                    snapshot now (+ S3 copy when configured)
//! * `GET  /system/backups/{file}`             download one snapshot
//! * `POST /system/backups/{file}/restore`     restore that snapshot
//! * `POST /system/restore` (multipart `file`) restore an uploaded database
//! * `GET  /system/logs?level=&q=&before=&limit=` recent log lines (logbuf.rs), newest first
//!
//! Restores never swap the database under the running app: the checked file is parked as
//! `arnotes-restore-pending.db` next to the database and the server shuts down gracefully (Docker's
//! `restart: unless-stopped` starts it again). On startup [`apply_pending_restore`] first saves
//! the current database as `backups/arnotes-pre-restore-<stamp>.db` (never pruned), then moves the
//! pending file into place, so the normal migrations run on it and a wrong restore can be undone.
use axum::{
    body::Body,
    extract::{Multipart, Path as UrlPath, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, time::{Duration, UNIX_EPOCH}};

use crate::{backup, ApiError, ApiResult, AppState};

/// Tables a Arnotes database must have to be accepted as a restore.
const REQUIRED_TABLES: [&str; 6] = ["members", "groups", "group_members", "projects", "tasks", "sessions"];
/// Largest database accepted for a restore.
pub const MAX_RESTORE_BYTES: usize = 512 * 1024 * 1024;

fn pending_path(db_path: &Path) -> PathBuf { data_dir(db_path).join("arnotes-restore-pending.db") }
fn data_dir(db_path: &Path) -> PathBuf {
    db_path.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."))
}
fn stamp() -> String {
    Connection::open_in_memory().and_then(|c| c.query_row("SELECT strftime('%Y%m%d-%H%M%S','now')", [], |r| r.get(0)))
        .unwrap_or_else(|_| "now".into())
}
fn server_error(e: impl std::fmt::Display) -> ApiError {
    tracing::error!(error = %e, "instance admin action failed");
    ApiError(StatusCode::INTERNAL_SERVER_ERROR, "That didn't work (see server log)".into())
}

/// The caller must be an instance admin (`403` otherwise). Returns their member id.
async fn require_admin(state: &AppState, headers: &HeaderMap) -> Result<i64, ApiError> {
    let member = crate::session_member(state, headers)?;
    let (id, email) = (member.id, member.email.clone());
    if !state.read(move |db| Ok(backup::is_instance_admin(db, id, &email)?)).await? {
        return Err(ApiError(StatusCode::FORBIDDEN, "Instance admins only".into()));
    }
    Ok(member.id)
}

/// Startup notice: without `ARNOTES_ADMIN_EMAILS`, the *first account* becomes instance admin
/// (backups = the whole database, restore, logs). While sign-up is open and no account exists yet,
/// whoever registers first — anyone who can reach the instance — gets that. Loud, so it is claimed
/// before the instance is exposed or pinned to known emails.
pub fn warn_if_admin_unclaimed(db: &crate::Db) {
    if !std::env::var("ARNOTES_ADMIN_EMAILS").unwrap_or_default().trim().is_empty() { return; }
    let accounts: i64 = db.writer().query_row("SELECT COUNT(*) FROM members", [], |r| r.get(0)).unwrap_or(0);
    if accounts == 0 && crate::security::config().allow_signup {
        tracing::warn!("no ARNOTES_ADMIN_EMAILS set and no accounts yet: the FIRST account to register becomes the instance admin (database backups, restore, logs). Register yours now, or set ARNOTES_ADMIN_EMAILS / ARNOTES_ALLOW_SIGNUP=0.");
    }
}

/// Is this member an instance admin? (`/auth/me` uses it to show the Admin button.)
pub fn is_admin(db: &Connection, member_id: i64, email: &str) -> bool {
    backup::is_instance_admin(db, member_id, email).unwrap_or(false)
}

// ---------------------------------------------------------------------------------------------
// Overview
// ---------------------------------------------------------------------------------------------

/// `GET /system/overview`.
pub async fn overview(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Value> {
    require_admin(&state, &headers).await?;
    let db_path = state.db.path().to_path_buf();
    state.read(move |db| {
        let workspaces: Vec<Value> = db.prepare(
            "SELECT g.id, g.name, g.created_at,
                    (SELECT COUNT(*) FROM group_members gm WHERE gm.group_id=g.id),
                    (SELECT COUNT(*) FROM projects p WHERE p.group_id=g.id),
                    (SELECT COUNT(*) FROM tasks t JOIN projects p ON p.id=t.project_id WHERE p.group_id=g.id AND t.deleted_at IS NULL),
                    (SELECT COUNT(*) FROM notes n WHERE n.group_id=g.id AND n.deleted_at IS NULL)
             FROM groups g ORDER BY g.id")?
            .query_map([], |r| Ok(json!({
                "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "created_at": r.get::<_, String>(2)?,
                "members": r.get::<_, i64>(3)?, "projects": r.get::<_, i64>(4)?, "tasks": r.get::<_, i64>(5)?, "notes": r.get::<_, i64>(6)?,
            })))?.collect::<rusqlite::Result<_>>()?;
        let memberships: Vec<(i64, String, String)> = db.prepare("SELECT gm.member_id, g.name, gm.role FROM group_members gm JOIN groups g ON g.id=gm.group_id ORDER BY g.id")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        let users: Vec<Value> = db.prepare(
            "SELECT m.id, m.name, m.email, (SELECT MAX(s.last_seen) FROM sessions s WHERE s.member_id=m.id) FROM members m ORDER BY m.id")?
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<i64>>(3)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter().map(|(id, name, email, last_seen)| json!({
                "id": id, "name": name, "email": email, "last_seen": last_seen,
                "admin": is_admin(db, id, &email),
                "workspaces": memberships.iter().filter(|(m, _, _)| *m == id).map(|(_, g, role)| json!({"name": g, "role": role})).collect::<Vec<_>>(),
            })).collect();
        let s3 = crate::s3::target().map(|t| json!({"bucket": t.bucket(), "endpoint": t.endpoint()}));
        let env_u64 = |k: &str, d: u64| std::env::var(k).ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(d);
        Ok(Json(json!({
            "workspaces": workspaces,
            "users": users,
            "database_bytes": std::fs::metadata(&db_path).map(|m| m.len()).unwrap_or(0),
            "backups": {
                "interval_hours": env_u64("ARNOTES_BACKUP_INTERVAL_HOURS", 24), "keep": env_u64("ARNOTES_BACKUP_KEEP", 7),
                "s3": s3, "restore_pending": pending_path(&db_path).exists(),
            },
        })))
    }).await
}

// ---------------------------------------------------------------------------------------------
// Logs
// ---------------------------------------------------------------------------------------------

#[derive(serde::Deserialize)]
pub struct LogsQuery {
    /// Minimum severity: `error`, `warn`, `info`, `debug` (absent = all).
    #[serde(default)] level: Option<String>,
    #[serde(default)] q: Option<String>,
    /// Page backwards: only lines with a smaller id.
    #[serde(default)] before: Option<u64>,
    #[serde(default)] limit: Option<usize>,
}

/// `GET /system/logs` → `{lines, errors, warnings}` (counts over the whole buffer).
pub async fn logs(State(state): State<AppState>, headers: HeaderMap, axum::extract::Query(q): axum::extract::Query<LogsQuery>) -> ApiResult<Value> {
    require_admin(&state, &headers).await?;
    let level = q.level.as_deref().filter(|l| matches!(*l, "error" | "warn" | "info" | "debug"));
    let query: String = q.q.unwrap_or_default().chars().take(200).collect();
    let (lines, errors, warnings) = crate::logbuf::query(level, &query, q.before, q.limit.unwrap_or(300).clamp(1, 1000));
    Ok(Json(json!({"lines": lines, "errors": errors, "warnings": warnings})))
}

// ---------------------------------------------------------------------------------------------
// Backups
// ---------------------------------------------------------------------------------------------

#[derive(Serialize)]
pub struct BackupFile { file: String, bytes: u64, modified: i64, pre_restore: bool }

/// `GET /system/backups` → newest first.
pub async fn backups(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Vec<BackupFile>> {
    require_admin(&state, &headers).await?;
    let dir = backup::backup_dir(state.db.path());
    let mut out: Vec<BackupFile> = backup::list_backups(&dir).into_iter().filter_map(|(path, modified)| {
        let file = path.file_name()?.to_string_lossy().into_owned();
        Some(BackupFile {
            bytes: std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0),
            modified: modified.duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0),
            pre_restore: backup::is_pre_restore(&file), file,
        })
    }).collect();
    out.reverse();
    Ok(Json(out))
}

/// `POST /system/backups` → a snapshot now (rate limited like `POST /admin/backup`).
pub async fn backup_now(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<backup::BackupInfo> {
    require_admin(&state, &headers).await?;
    crate::security::limiter().hit("backup", 3.0, 1.0 / 60.0).map_err(crate::security::too_many)?;
    backup::backup_now(state.db.clone()).await.map(Json).map_err(server_error)
}

fn backup_file(state: &AppState, file: &str) -> Result<PathBuf, ApiError> {
    if !backup::is_backup_name(file) { return Err(crate::not_found()); }
    let path = backup::backup_dir(state.db.path()).join(file);
    if !path.is_file() { return Err(crate::not_found()); }
    Ok(path)
}

/// `GET /system/backups/{file}` → the snapshot as a download.
pub async fn download(State(state): State<AppState>, headers: HeaderMap, UrlPath(file): UrlPath<String>) -> Result<Response, ApiError> {
    require_admin(&state, &headers).await?;
    let path = backup_file(&state, &file)?;
    let handle = tokio::fs::File::open(&path).await.map_err(server_error)?;
    let len = handle.metadata().await.map_err(server_error)?.len();
    Ok((
        [
            (header::CONTENT_TYPE, "application/vnd.sqlite3".to_string()),
            (header::CONTENT_LENGTH, len.to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{file}\"")),
        ],
        Body::from_stream(tokio_util::io::ReaderStream::new(handle)),
    ).into_response())
}

// ---------------------------------------------------------------------------------------------
// Restore
// ---------------------------------------------------------------------------------------------

/// Is `path` a healthy Arnotes database? `Err` carries a message for the admin.
fn check_database(path: &Path) -> Result<(), String> {
    let mut head = [0u8; 16];
    use std::io::Read;
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).map_err(|_| "That file is not a database")?;
    if &head != b"SQLite format 3\0" { return Err("That file is not an SQLite database".into()); }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|e| format!("Can't open the database: {e}"))?;
    let check: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0)).map_err(|e| format!("Integrity check failed: {e}"))?;
    if check != "ok" { return Err(format!("The database is damaged: {}", check.chars().take(200).collect::<String>())); }
    for table in REQUIRED_TABLES {
        let found: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)", [table], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if !found { return Err(format!("Not a Arnotes database (no `{table}` table)")); }
    }
    Ok(())
}

/// Checks `staged` and parks it as the pending restore, then restarts the server shortly after
/// the response went out.
fn park_and_restart(state: &AppState, staged: &Path, actor: i64, source: &str) -> Result<Json<Value>, ApiError> {
    if state.demo_enabled {
        let _ = std::fs::remove_file(staged);
        return Err(crate::bad_request("Restores are disabled on a demo instance (it is wiped on every start)"));
    }
    if let Err(message) = check_database(staged) {
        let _ = std::fs::remove_file(staged);
        return Err(crate::bad_request(&message));
    }
    std::fs::rename(staged, pending_path(state.db.path())).map_err(server_error)?;
    tracing::warn!(actor, source, "database restore scheduled: restarting");
    tokio::spawn(async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        crate::ops::request_restart();
    });
    Ok(Json(json!({"restarting": true})))
}

/// `POST /system/backups/{file}/restore`.
pub async fn restore_backup(State(state): State<AppState>, headers: HeaderMap, UrlPath(file): UrlPath<String>) -> ApiResult<Value> {
    let actor = require_admin(&state, &headers).await?;
    let source = backup_file(&state, &file)?;
    let staged = data_dir(state.db.path()).join(format!("arnotes-restore-upload-{}.db", crate::security::random_token()));
    let st = state.clone();
    tokio::task::spawn_blocking(move || {
        std::fs::copy(&source, &staged).map_err(server_error)?;
        park_and_restart(&st, &staged, actor, &file)
    }).await.map_err(server_error)?
}

/// `POST /system/restore` (multipart, field `file`).
pub async fn restore_upload(State(state): State<AppState>, headers: HeaderMap, mut multipart: Multipart) -> ApiResult<Value> {
    let actor = require_admin(&state, &headers).await?;
    let staged = data_dir(state.db.path()).join(format!("arnotes-restore-upload-{}.db", crate::security::random_token()));
    // Removes the file unless it was handed to `park_and_restart` (failed, too large, or the client went away).
    let mut partial = crate::attachments::Staged { paths: vec![staged.clone()], armed: true };
    let mut found = false;
    while let Some(mut field) = multipart.next_field().await.map_err(|_| crate::bad_request("Upload failed"))? {
        if field.name() != Some("file") { continue; }
        let mut out = tokio::fs::File::create(&staged).await.map_err(server_error)?;
        let mut written = 0usize;
        while let Some(chunk) = field.chunk().await.map_err(|_| crate::bad_request("Upload failed"))? {
            written += chunk.len();
            if written > MAX_RESTORE_BYTES {
                return Err(ApiError(StatusCode::PAYLOAD_TOO_LARGE, "That database is too large".into()));
            }
            tokio::io::AsyncWriteExt::write_all(&mut out, &chunk).await.map_err(server_error)?;
        }
        tokio::io::AsyncWriteExt::flush(&mut out).await.map_err(server_error)?;
        found = true;
        break;
    }
    if !found { return Err(crate::bad_request("Choose a database file")); }
    partial.armed = false;
    let st = state.clone();
    tokio::task::spawn_blocking(move || park_and_restart(&st, &staged, actor, "upload")).await.map_err(server_error)?
}

/// Startup (before the database is opened): applies a pending restore. The current database is
/// saved as `backups/arnotes-pre-restore-<stamp>.db` first; if that fails the restore is abandoned
/// (the pending file is renamed `arnotes-restore-failed-<stamp>.db`) and the current data stays.
pub fn apply_pending_restore(db_path: &str) {
    let db_path = Path::new(db_path);
    let pending = pending_path(db_path);
    if !pending.exists() { return; }
    let stamp = stamp();
    if db_path.exists() {
        let dir = backup::backup_dir(db_path);
        // Short random suffix: two restores within one second must not collide (VACUUM INTO won't overwrite).
        let target = dir.join(format!("arnotes-pre-restore-{stamp}-{}.db", &crate::security::random_token()[..6]));
        let saved = std::fs::create_dir_all(&dir).map_err(|e| e.to_string()).and_then(|_| {
            let conn = Connection::open(db_path).map_err(|e| e.to_string())?;
            conn.execute("VACUUM INTO ?", [target.to_string_lossy().as_ref()]).map_err(|e| e.to_string())
        });
        if let Err(e) = saved {
            tracing::error!(error = %e, "restore abandoned: could not save the current database first");
            let _ = std::fs::rename(&pending, data_dir(db_path).join(format!("arnotes-restore-failed-{stamp}.db")));
            return;
        }
        for suffix in ["", "-wal", "-shm"] {
            let file = PathBuf::from(format!("{}{suffix}", db_path.display()));
            if let Err(e) = std::fs::remove_file(&file) {
                if e.kind() != std::io::ErrorKind::NotFound { tracing::error!(file = %file.display(), error = %e, "could not remove old database file"); }
            }
        }
        tracing::warn!(saved_as = %target.display(), "current database saved before restore");
    }
    match std::fs::rename(&pending, db_path) {
        Ok(()) => tracing::warn!(db = %db_path.display(), "database restored from backup"),
        Err(e) => tracing::error!(error = %e, "could not move the restored database into place"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_restore_replaces_the_database_and_keeps_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("arnotes.db");
        let make = |path: &Path, name: &str| {
            let c = Connection::open(path).unwrap();
            c.execute_batch(&format!("CREATE TABLE members(id INTEGER PRIMARY KEY, name TEXT); INSERT INTO members(name) VALUES('{name}');")).unwrap();
        };
        make(&db, "current");
        make(&pending_path(&db), "restored");
        apply_pending_restore(db.to_str().unwrap());
        let name: String = Connection::open(&db).unwrap().query_row("SELECT name FROM members", [], |r| r.get(0)).unwrap();
        assert_eq!(name, "restored");
        assert!(!pending_path(&db).exists());
        // The integration tests point ARNOTES_BACKUP_DIR at a shared directory: find our copy there.
        let backups = backup::backup_dir(&db);
        let kept = std::fs::read_dir(&backups).unwrap().flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| backup::is_pre_restore(n) && backup::is_backup_name(n))
            .any(|n| Connection::open(backups.join(&n)).ok()
                .and_then(|c| c.query_row("SELECT name FROM members", [], |r| r.get::<_, String>(0)).ok())
                .is_some_and(|name| name == "current"));
        assert!(kept, "the replaced database is saved as a pre-restore backup");
    }

    #[test]
    fn only_healthy_arnotes_databases_are_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let junk = dir.path().join("junk.db");
        std::fs::write(&junk, b"definitely not sqlite, just some bytes").unwrap();
        assert!(check_database(&junk).unwrap_err().contains("not an SQLite"));
        let other = dir.path().join("other.db");
        Connection::open(&other).unwrap().execute_batch("CREATE TABLE members(id INTEGER);").unwrap();
        assert!(check_database(&other).unwrap_err().contains("Not a Arnotes database"));
        let good = dir.path().join("good.db");
        let c = Connection::open(&good).unwrap();
        for t in REQUIRED_TABLES { c.execute_batch(&format!("CREATE TABLE {t}(id INTEGER);")).unwrap(); }
        assert!(check_database(&good).is_ok());
    }
}
