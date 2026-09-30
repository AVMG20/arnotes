// Online SQLite backups: `VACUUM INTO '<dir>/arnotes-YYYYMMDD-HHMM.db'` (a consistent, compacted
// snapshot taken on a separate connection while the app keeps running).
//
//   ARNOTES_BACKUP_DIR             default `<dir of DATABASE_URL>/backups` (Docker: /data/backups)
//   ARNOTES_BACKUP_INTERVAL_HOURS  default 24; 0 disables scheduled backups (manual still works)
//   ARNOTES_BACKUP_KEEP            default 7 most recent `arnotes-*.db` files; 0 = never prune
//   ARNOTES_ADMIN_EMAILS           comma-separated instance admins allowed to POST /api/admin/backup;
//                                unset = the first account on the instance (lowest member id)
//
// Off-site: with ARNOTES_BACKUP_S3_* set (s3.rs) every snapshot is also uploaded to an S3-compatible
// bucket (Backblaze B2, R2, …); a failed upload is logged and never fails the local backup.
//
// Attachment files (`ARNOTES_UPLOAD_DIR`, /data/uploads) are NOT inside the snapshot — back that
// directory up alongside (see DEPLOY.md → "Backups and restore").
use axum::{extract::State, http::{HeaderMap, StatusCode}, Json};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use std::{
    env,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use crate::{pool::Database, ApiError, ApiResult, AppState, Db};

fn env_u64(name: &str, default: u64) -> u64 {
    env::var(name).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(default)
}

pub fn backup_dir(db_path: &Path) -> PathBuf {
    match env::var("ARNOTES_BACKUP_DIR") {
        Ok(d) if !d.trim().is_empty() => PathBuf::from(d.trim()),
        _ => db_path.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(".")).join("backups"),
    }
}

pub(crate) fn is_backup_name(name: &str) -> bool {
    name.starts_with("arnotes-") && name.ends_with(".db") && name.len() <= 80
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.') && !name.contains("..")
}
/// Safety copies taken right before a restore (system.rs): listed, never pruned.
pub(crate) fn is_pre_restore(name: &str) -> bool { name.starts_with("arnotes-pre-restore-") }

/// Existing backups, oldest first.
pub(crate) fn list_backups(dir: &Path) -> Vec<(PathBuf, SystemTime)> {
    let mut files: Vec<(PathBuf, SystemTime)> = std::fs::read_dir(dir).into_iter().flatten().flatten()
        .filter(|e| is_backup_name(&e.file_name().to_string_lossy()) && e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| (e.path(), e.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH)))
        .collect();
    files.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    files
}

#[derive(Serialize)]
pub struct BackupInfo {
    pub file: String, pub bytes: u64, pub pruned: usize,
    /// Off-site copy: `true` uploaded, `false` failed (see log); absent when S3 isn't configured.
    #[serde(skip_serializing_if = "Option::is_none")] pub uploaded: Option<bool>,
}

/// Takes a snapshot now and prunes old ones. Blocking: call from `spawn_blocking`.
pub fn run_backup(db: &Database) -> Result<BackupInfo, String> {
    let dir = backup_dir(db.path());
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let conn = Connection::open_with_flags(db.path(), OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|e| e.to_string())?;
    conn.busy_timeout(Duration::from_secs(30)).map_err(|e| e.to_string())?;
    let stamp: String = conn.query_row("SELECT strftime('%Y%m%d-%H%M','now')", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    let mut target = dir.join(format!("arnotes-{stamp}.db"));
    if target.exists() {
        let precise: String = conn.query_row("SELECT strftime('%Y%m%d-%H%M%S','now')", [], |r| r.get(0)).map_err(|e| e.to_string())?;
        target = dir.join(format!("arnotes-{precise}.db"));
    }
    if target.exists() { return Err("a backup was just taken; try again in a second".into()); }
    let target_str = target.to_str().ok_or("backup path is not valid UTF-8")?.to_string();
    if let Err(e) = conn.execute("VACUUM INTO ?", [&target_str]) {
        let _ = std::fs::remove_file(&target);
        return Err(format!("VACUUM INTO failed: {e}"));
    }
    let bytes = std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
    let keep = env_u64("ARNOTES_BACKUP_KEEP", 7) as usize;
    let mut pruned = 0;
    if keep > 0 {
        let files: Vec<_> = list_backups(&dir).into_iter()
            .filter(|(p, _)| !p.file_name().is_some_and(|n| is_pre_restore(&n.to_string_lossy()))).collect();
        for (path, _) in files.iter().take(files.len().saturating_sub(keep)) {
            match std::fs::remove_file(path) {
                Ok(()) => pruned += 1,
                Err(e) => tracing::warn!(file = %path.display(), error = %e, "could not prune old backup"),
            }
        }
    }
    let file = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    tracing::info!(file = %target.display(), bytes, pruned, "database backup written");
    Ok(BackupInfo { file, bytes, pruned, uploaded: None })
}

/// Local snapshot, then the off-site copy when configured.
pub(crate) async fn backup_now(db: Db) -> Result<BackupInfo, String> {
    let dir = backup_dir(db.path());
    let mut info = tokio::task::spawn_blocking(move || run_backup(&db)).await.map_err(|e| e.to_string())??;
    if let Some(target) = crate::s3::target() {
        let uploaded = match tokio::fs::read(dir.join(&info.file)).await {
            Ok(body) => crate::s3::upload(target, &info.file, body).await
                .inspect(|key| tracing::info!(key = %key, "database backup uploaded to S3"))
                .inspect_err(|e| tracing::error!(error = %e, file = %info.file, "S3 backup upload failed")),
            Err(e) => { tracing::error!(error = %e, file = %info.file, "could not read backup for S3 upload"); Err(e.to_string()) }
        };
        info.uploaded = Some(uploaded.is_ok());
    }
    Ok(info)
}

/// Scheduled backups every ARNOTES_BACKUP_INTERVAL_HOURS. The schedule survives restarts: the first
/// run waits until the newest existing backup is one interval old (at least one minute).
pub fn spawn_scheduler(db: Db) {
    let hours = env_u64("ARNOTES_BACKUP_INTERVAL_HOURS", 24);
    if hours == 0 { tracing::info!("scheduled backups disabled (ARNOTES_BACKUP_INTERVAL_HOURS=0)"); return; }
    let interval = Duration::from_secs(hours.saturating_mul(3600));
    let dir = backup_dir(db.path());
    tracing::info!(dir = %dir.display(), every_hours = hours, keep = env_u64("ARNOTES_BACKUP_KEEP", 7), "scheduled backups enabled");
    tokio::spawn(async move {
        let age = list_backups(&dir).last().and_then(|(_, t)| t.elapsed().ok());
        let first = age.map_or(Duration::from_secs(60), |a| interval.saturating_sub(a).max(Duration::from_secs(60)));
        tokio::time::sleep(first).await;
        loop {
            if crate::realtime::shutting_down() { return; }
            if let Err(e) = backup_now(db.clone()).await { tracing::error!(error = %e, "scheduled backup failed"); }
            tokio::time::sleep(interval).await;
        }
    });
}

/// Instance operators: ARNOTES_ADMIN_EMAILS, else the first account created on this instance.
pub(crate) fn is_instance_admin(db: &Connection, member_id: i64, email: &str) -> rusqlite::Result<bool> {
    let configured: Vec<String> = env::var("ARNOTES_ADMIN_EMAILS").unwrap_or_default()
        .split(',').map(crate::security::normalize_email).filter(|e| !e.is_empty()).collect();
    if !configured.is_empty() { return Ok(configured.iter().any(|e| *e == crate::security::normalize_email(email))); }
    let first: Option<i64> = db.query_row("SELECT MIN(id) FROM members", [], |r| r.get(0))?;
    Ok(first == Some(member_id))
}

/// `POST /api/admin/backup` (instance admin): takes a backup now. Rate limited instance-wide (burst 3, then 1/min) so old backups cannot be rotated out quickly.
pub async fn trigger(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<BackupInfo> {
    let member = crate::session_member(&state, &headers)?;
    let (id, email) = (member.id, member.email.clone());
    if !state.read(move |db| Ok(is_instance_admin(db, id, &email)?)).await? {
        return Err(ApiError(StatusCode::FORBIDDEN, "Instance admins only".into()));
    }
    crate::security::limiter().hit("backup", 3.0, 1.0 / 60.0).map_err(crate::security::too_many)?;
    backup_now(state.db.clone()).await.map(Json).map_err(|e| {
        tracing::error!(error = %e, "manual backup failed");
        ApiError(StatusCode::INTERNAL_SERVER_ERROR, "Backup failed (see server log)".into())
    })
}
