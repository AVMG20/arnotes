// Task attachments: multipart uploads streamed to disk, authenticated downloads, deletion, and
// cleanup of files whose attachment row is gone.
//
// Storage: `ARNOTES_UPLOAD_DIR` (default `<dir of DATABASE_URL>/uploads`). Files are named by a
// random 32-hex key, never by the user's filename. Uploads are streamed to `<key>.part`, renamed
// to `<key>` and only then inserted, all-or-nothing per request.
//
// Note attachments (notes.rs) reuse the same storage, trash queue and download headers
// (`receive_field` / `commit_file` / `serve_file`); their table has the same trigger.
//
// Cleanup: an `AFTER DELETE` trigger on `attachments` (db.rs) records every removed row's key in
// `attachment_trash` — this also covers FK cascades from deleted tasks/projects. `drain_trash`
// deletes those files; it runs after every attachment delete and from a periodic sweeper. At startup,
// rows without a task and stray files not referenced by any row are removed as well.
//
// Permissions (project roles from access.rs): anyone who can see the task (viewer+, i.e. anyone
// who may comment, incl. workspace Clients) can list, download and upload; deleting requires being
// the uploader or project editor/admin (workspace Admins are project admins everywhere).
use axum::{
    body::Body,
    extract::{multipart::{Field, MultipartError}, Multipart, Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use rand_core::{OsRng, RngCore};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    env,
    path::{Path as FsPath, PathBuf},
    sync::OnceLock,
    time::Duration,
};
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;

use crate::{
    access::{self, ProjectRole},
    active_group, bad_request, not_found, ApiError, ApiResult, AppState, Db,
};

const DEFAULT_MAX_MB: u64 = 25;
const MAX_FILES_PER_REQUEST: usize = 20;
const MAX_FILENAME_CHARS: usize = 200;
/// Stray files younger than this survive the startup sweep (see `startup_sweep`).
const STRAY_MIN_AGE: Duration = Duration::from_secs(10 * 60);
/// Raster formats that may be rendered inline. Never SVG (scriptable) or anything else.
const SAFE_INLINE: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

pub(crate) struct Config { pub(crate) dir: PathBuf, pub(crate) max_bytes: u64 }
static CONFIG: OnceLock<Config> = OnceLock::new();

pub(crate) fn config() -> &'static Config {
    CONFIG.get().expect("attachments::configure must run at startup")
}

/// Resolves the upload directory and size limit from the environment and creates the directory.
/// Returns the directory for logging.
pub fn configure(db_path: &str) -> std::io::Result<PathBuf> {
    let dir = match env::var("ARNOTES_UPLOAD_DIR") {
        Ok(d) if !d.trim().is_empty() => PathBuf::from(d.trim()),
        _ => FsPath::new(db_path).parent().filter(|p| !p.as_os_str().is_empty())
            .map(FsPath::to_path_buf).unwrap_or_else(|| PathBuf::from(".")).join("uploads"),
    };
    std::fs::create_dir_all(&dir)?;
    let mb = env::var("ARNOTES_MAX_UPLOAD_MB").ok().and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|n| (1..=10_240).contains(n)).unwrap_or(DEFAULT_MAX_MB);
    let _ = CONFIG.set(Config { dir: dir.clone(), max_bytes: mb * 1024 * 1024 });
    Ok(dir)
}

/// Request body limit for the upload route (route-specific `DefaultBodyLimit`): one max-size file
/// plus multipart framing. Several files per request are fine as long as they fit together.
pub fn body_limit() -> usize { (config().max_bytes + 1024 * 1024) as usize }

pub(crate) fn max_mb() -> u64 { config().max_bytes / (1024 * 1024) }

// ---------------------------------------------------------------------------------------------
// Model
// ---------------------------------------------------------------------------------------------
#[derive(Debug, Serialize)]
pub struct Attachment {
    pub id: i64,
    pub task_id: i64,
    pub member_id: Option<i64>,
    pub filename: String,
    pub mime: String,
    pub size: i64,
    pub created_at: String,
}

const COLUMNS: &str = "id,task_id,member_id,filename,mime,size,created_at";
fn attachment_row(r: &rusqlite::Row) -> rusqlite::Result<Attachment> {
    Ok(Attachment { id: r.get(0)?, task_id: r.get(1)?, member_id: r.get(2)?, filename: r.get(3)?, mime: r.get(4)?, size: r.get(5)?, created_at: r.get(6)? })
}

fn get_attachment(db: &Connection, id: i64) -> Result<(Attachment, String), ApiError> {
    db.query_row(&format!("SELECT {COLUMNS},storage_key FROM attachments WHERE id=?"), [id], |r| Ok((attachment_row(r)?, r.get::<_, String>(7)?)))
        .optional()?.ok_or_else(not_found)
}

fn random_key() -> String {
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn is_key(name: &str) -> bool { name.len() == 32 && name.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) }

/// Strips any path, control / bidi-override characters and surrounding whitespace/dots, and caps
/// the length at 200 characters while keeping a short extension.
pub fn sanitize_filename(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base.chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{FEFF}'))
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').trim().to_string();
    if cleaned.is_empty() { return "file".into(); }
    if cleaned.chars().count() <= MAX_FILENAME_CHARS { return cleaned; }
    let (stem, ext) = match cleaned.rfind('.') {
        Some(i) if i > 0 && cleaned.len() - i <= 16 => (&cleaned[..i], &cleaned[i..]),
        _ => (cleaned.as_str(), ""),
    };
    let keep = MAX_FILENAME_CHARS - ext.chars().count();
    format!("{}{}", stem.chars().take(keep).collect::<String>().trim_end(), ext)
}

fn extension(filename: &str) -> String {
    filename.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

fn mime_for_extension(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" | "jfif" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "heic" => "image/heic",
        "avif" => "image/avif",
        "tif" | "tiff" => "image/tiff",
        "pdf" => "application/pdf",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "json" => "application/json",
        "xml" => "application/xml",
        "html" | "htm" => "text/html",
        "zip" => "application/zip",
        "gz" | "tgz" => "application/gzip",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "tar" => "application/x-tar",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "rtf" => "application/rtf",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "m4a" => "audio/mp4",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "fig" | "sketch" | "psd" | "ai" => "application/octet-stream",
        _ => "application/octet-stream",
    }
}

/// Magic-byte check for the formats we render inline.
fn sniff_image(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") { Some("image/png") }
    else if head.starts_with(&[0xFF, 0xD8, 0xFF]) { Some("image/jpeg") }
    else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") { Some("image/gif") }
    else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" { Some("image/webp") }
    else { None }
}

/// Extension decides the type; a claimed inline-safe image must also carry the right magic bytes
/// (else it is stored as octet-stream and never rendered inline).
fn detect_mime(filename: &str, head: &[u8]) -> String {
    let by_ext = mime_for_extension(&extension(filename));
    if SAFE_INLINE.contains(&by_ext) {
        return sniff_image(head).filter(|m| *m == by_ext).unwrap_or("application/octet-stream").into();
    }
    by_ext.into()
}

// ---------------------------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------------------------
/// `GET /tasks/{id}/attachments`. The per-file size limit is exposed in `X-Max-Upload-Bytes` so the
/// client can reject oversized files before uploading.
pub async fn list(State(state): State<AppState>, headers: HeaderMap, Path(task_id): Path<i64>) -> Result<Response, ApiError> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    let rows = state.read(move |db| {
        access::require_task(db, member.id, group_id, &role, task_id, ProjectRole::Viewer)?;
        Ok(db.prepare(&format!("SELECT {COLUMNS} FROM attachments WHERE task_id=? ORDER BY id"))?
            .query_map([task_id], attachment_row)?.collect::<rusqlite::Result<Vec<_>>>()?)
    }).await?;
    Ok(([(header::HeaderName::from_static("x-max-upload-bytes"), HeaderValue::from(config().max_bytes))], Json(rows)).into_response())
}

/// Removes staged files unless disarmed — also when the request future is dropped mid-upload
/// (client cancelled / disconnected).
pub(crate) struct Staged { pub(crate) paths: Vec<PathBuf>, pub(crate) armed: bool }
impl Drop for Staged {
    fn drop(&mut self) {
        if self.armed { for p in &self.paths { let _ = std::fs::remove_file(p); } }
    }
}

pub(crate) struct Incoming { pub(crate) key: String, pub(crate) filename: String, pub(crate) mime: String, pub(crate) size: u64 }

pub(crate) fn multipart_error(e: MultipartError) -> ApiError {
    let status = e.status();
    if status == StatusCode::PAYLOAD_TOO_LARGE {
        return ApiError(status, format!("Upload too large (max {} MB per request)", max_mb()));
    }
    ApiError(StatusCode::BAD_REQUEST, format!("Invalid upload: {}", e.body_text()))
}
fn io_error(e: std::io::Error) -> ApiError {
    tracing::error!(error = %e, "attachment storage error");
    ApiError(StatusCode::INTERNAL_SERVER_ERROR, "Could not store the file".into())
}

/// Streams one multipart file field to `<key>.part` in the upload dir (registered in `staged`, so
/// it is removed again unless the caller disarms it). Enforces the per-file size limit and
/// detects the stored MIME type. Shared by task and note attachments.
pub(crate) async fn receive_field(field: &mut Field<'_>, raw_name: &str, staged: &mut Staged) -> Result<Incoming, ApiError> {
    let cfg = config();
    let filename = sanitize_filename(raw_name);
    let key = random_key();
    let part = cfg.dir.join(format!("{key}.part"));
    let mut out = tokio::fs::File::create(&part).await.map_err(io_error)?;
    staged.paths.push(part);
    let mut size: u64 = 0;
    let mut head: Vec<u8> = Vec::with_capacity(16);
    while let Some(chunk) = field.chunk().await.map_err(multipart_error)? {
        size += chunk.len() as u64;
        if size > cfg.max_bytes {
            return Err(ApiError(StatusCode::PAYLOAD_TOO_LARGE, format!("\"{filename}\" is larger than {} MB", max_mb())));
        }
        if head.len() < 16 { head.extend_from_slice(&chunk[..chunk.len().min(16 - head.len())]); }
        out.write_all(&chunk).await.map_err(io_error)?;
    }
    out.flush().await.map_err(io_error)?;
    drop(out);
    let mime = detect_mime(&filename, &head);
    Ok(Incoming { key, filename, mime, size })
}

/// Moves a received `<key>.part` to its final name; the final path stays staged for rollback.
pub(crate) fn commit_file(key: &str, staged: &mut Staged) -> Result<(), ApiError> {
    let dir = &config().dir;
    let final_path = dir.join(key);
    std::fs::rename(dir.join(format!("{key}.part")), &final_path).map_err(io_error)?;
    staged.paths.push(final_path);
    Ok(())
}

pub async fn upload(State(state): State<AppState>, headers: HeaderMap, Path(task_id): Path<i64>, mut multipart: Multipart) -> ApiResult<Vec<Attachment>> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    {
        let role = role.clone();
        state.read(move |db| { access::require_task(db, member.id, group_id, &role, task_id, ProjectRole::Viewer)?; Ok(()) }).await?;
    }
    let mut staged = Staged { paths: Vec::new(), armed: true };
    let mut files: Vec<Incoming> = Vec::new();

    while let Some(mut field) = multipart.next_field().await.map_err(multipart_error)? {
        let Some(raw_name) = field.file_name().map(str::to_owned) else { continue }; // ignore plain form fields
        if files.len() >= MAX_FILES_PER_REQUEST {
            return Err(bad_request(&format!("At most {MAX_FILES_PER_REQUEST} files per upload")));
        }
        files.push(receive_field(&mut field, &raw_name, &mut staged).await?);
    }
    if files.is_empty() { return Err(bad_request("No files in upload")); }

    // Commit: move files into place and insert rows in one transaction (on the writer, off the
    // async workers). `staged` moves into the closure: an error drops it (removing the files) and
    // it is disarmed right after the commit, also if the request future is dropped meanwhile.
    let (task, out) = state.write(move |db| {
        let mut staged = staged;
        // Re-check: the task may have been deleted or access revoked while we were streaming.
        let (task, _) = access::require_task(db, member.id, group_id, &role, task_id, ProjectRole::Viewer)?;
        for f in &files { commit_file(&f.key, &mut staged)?; }
        let tx = db.transaction()?;
        let mut ids = Vec::with_capacity(files.len());
        for f in &files {
            tx.execute("INSERT INTO attachments(task_id,member_id,filename,mime,size,storage_key) VALUES(?,?,?,?,?,?)",
                params![task_id, member.id, f.filename, f.mime, f.size as i64, f.key])?;
            ids.push(tx.last_insert_rowid());
            tx.execute("INSERT INTO task_updates(task_id,member_id,kind,content) VALUES(?,?,'event',?)",
                params![task_id, member.id, format!("attached {}", f.filename)])?;
        }
        tx.commit()?;
        staged.armed = false;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids { out.push(get_attachment(db, id)?.0); }
        Ok((task, out))
    }).await?;
    state.emit(serde_json::json!({"type":"attachments_changed","group_id":group_id,"task_id":task_id,"project_id":task.project_id,"actor_id":member.id}));
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct DownloadQuery { #[serde(default)] download: Option<String> }

fn content_disposition(kind: &str, filename: &str) -> HeaderValue {
    let fallback: String = filename.chars()
        .map(|c| if c == ' ' || (c.is_ascii_graphic() && !matches!(c, '"' | '\\' | ';')) { c } else { '_' }).collect();
    let mut encoded = String::new();
    for b in filename.bytes() {
        if b.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&b) { encoded.push(b as char) } else { encoded.push_str(&format!("%{b:02X}")) }
    }
    HeaderValue::from_str(&format!("{kind}; filename=\"{fallback}\"; filename*=UTF-8''{encoded}"))
        .unwrap_or_else(|_| HeaderValue::from_static("attachment"))
}

pub async fn download(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>, Query(q): Query<DownloadQuery>) -> Result<Response, ApiError> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    let (att, key) = state.read(move |db| {
        let (att, key) = get_attachment(db, id)?;
        access::require_task(db, member.id, group_id, &role, att.task_id, ProjectRole::Viewer)?;
        Ok((att, key))
    }).await?;
    serve_file(&key, &att.filename, &att.mime, att.size, q.wants_download()).await
}

impl DownloadQuery {
    pub(crate) fn wants_download(&self) -> bool {
        self.download.as_deref().is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    }
}

/// Streams a stored file with the hardened download headers (shared by task and note
/// attachments): only vetted raster images are served inline with their type, everything else is
/// an `application/octet-stream` download; `nosniff`, a sandboxing CSP and same-origin CORP always.
pub(crate) async fn serve_file(key: &str, filename: &str, mime: &str, size: i64, force_download: bool) -> Result<Response, ApiError> {
    if !is_key(key) { return Err(not_found()); }
    let file = tokio::fs::File::open(config().dir.join(key)).await.map_err(|_| not_found())?;
    let len = file.metadata().await.map(|m| m.len()).unwrap_or(size as u64);

    let safe_image = SAFE_INLINE.contains(&mime);
    let inline = safe_image && !force_download;
    // Only vetted raster images keep their type; everything else is opaque bytes to the browser.
    let content_type = if safe_image { mime } else { "application/octet-stream" };

    let mut res = Body::from_stream(ReaderStream::new(file)).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_str(content_type).unwrap_or(HeaderValue::from_static("application/octet-stream")));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    h.insert(header::CONTENT_DISPOSITION, content_disposition(if inline { "inline" } else { "attachment" }, filename));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox; default-src 'none'; img-src 'self'; style-src 'unsafe-inline'"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=3600"));
    h.insert(header::HeaderName::from_static("cross-origin-resource-policy"), HeaderValue::from_static("same-origin"));
    Ok(res)
}

pub async fn delete(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    let (member, group_id, role) = active_group(&state, &headers)?;
    let event = state.write_tx(move |db| {
        let (att, _) = get_attachment(db, id)?;
        let (task, project_role) = access::require_task(db, member.id, group_id, &role, att.task_id, ProjectRole::Viewer)?;
        if att.member_id != Some(member.id) && project_role < ProjectRole::Editor {
            return Err(ApiError(StatusCode::FORBIDDEN, "Only the uploader or project editors can remove this file".into()));
        }
        db.execute("DELETE FROM attachments WHERE id=?", [id])?;
        db.execute("INSERT INTO task_updates(task_id,member_id,kind,content) VALUES(?,?,'event',?)",
            params![att.task_id, member.id, format!("removed attachment {}", att.filename)])?;
        Ok(serde_json::json!({"type":"attachments_changed","group_id":group_id,"task_id":att.task_id,"project_id":task.project_id,"actor_id":member.id}))
    }).await?;
    state.emit(event);
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || drain_trash(&db));
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------------------------
// Cleanup
// ---------------------------------------------------------------------------------------------
/// Unlinks the files of `keys`; returns the keys that need no further attempt.
fn unlink(cfg: &Config, keys: Vec<String>) -> Vec<String> {
    keys.into_iter().filter(|key| !is_key(key) || match std::fs::remove_file(cfg.dir.join(key)) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(e) => { tracing::warn!(key = %key, error = %e, "could not delete attachment file"); false }
    }).collect()
}
fn queued_keys(db: &Connection) -> rusqlite::Result<Vec<String>> {
    db.prepare("SELECT storage_key FROM attachment_trash")?.query_map([], |r| r.get(0))?.collect()
}
fn dequeue(db: &Connection, keys: &[String]) -> rusqlite::Result<()> {
    let tx = db.unchecked_transaction()?;
    for key in keys { tx.execute("DELETE FROM attachment_trash WHERE storage_key=?", [key])?; }
    tx.commit()
}

/// Deletes the files of every removed attachment recorded by the `*_trash` triggers. Blocking. Call
/// it after the delete has committed. The writer is only taken when there was something to delete,
/// and not while files are being unlinked (a queued key belongs to no row and is never reused).
pub fn drain_trash(db: &Db) {
    let Some(cfg) = CONFIG.get() else { return };
    let run = || -> Result<(), Box<dyn std::error::Error>> {
        let keys = queued_keys(&*db.reader()?)?;
        if keys.is_empty() { return Ok(()); }
        let gone = unlink(cfg, keys);
        Ok(dequeue(&db.writer(), &gone)?)
    };
    if let Err(e) = run() { tracing::error!(error = %e, "attachment cleanup failed"); }
}

/// Startup sweep: drops rows whose task or note is gone (only possible if FK enforcement was off),
/// drains the trash, then removes files in the upload dir that no row references
/// (leftovers of crashes) and `.part` files older than 10 minutes. Must run before the server
/// accepts requests.
pub fn startup_sweep(db: &Connection) {
    let Some(cfg) = CONFIG.get() else { return };
    let drained = db.execute_batch(
        "DELETE FROM attachments WHERE NOT EXISTS(SELECT 1 FROM tasks t WHERE t.id=attachments.task_id);
         DELETE FROM note_attachments WHERE NOT EXISTS(SELECT 1 FROM notes n WHERE n.id=note_attachments.note_id);")
        .and_then(|_| queued_keys(db)).and_then(|keys| dequeue(db, &unlink(cfg, keys)));
    if let Err(e) = drained { tracing::error!(error = %e, "attachment cleanup failed"); }
    // Task and note attachments (notes.rs) share the upload dir and the trash queue.
    let known: HashSet<String> = match db.prepare("SELECT storage_key FROM attachments UNION ALL SELECT storage_key FROM note_attachments")
        .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()) {
        Ok(k) => k,
        Err(e) => { tracing::warn!(error = %e, "attachment sweep skipped"); return; }
    };
    let Ok(entries) = std::fs::read_dir(&cfg.dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let stray = match name.strip_suffix(".part") {
            Some(k) => is_key(k),
            None => is_key(&name) && !known.contains(&name),
        };
        // Recent files may belong to an upload another process (e.g. the old container during a
        // rolling deploy on the same volume) is committing right now: leave them for a later sweep.
        let recent = entry.metadata().and_then(|m| m.modified()).ok()
            .and_then(|t| t.elapsed().ok()).is_none_or(|age| age < STRAY_MIN_AGE);
        if stray && !recent && entry.file_type().is_ok_and(|t| t.is_file()) { let _ = std::fs::remove_file(entry.path()); }
    }
}

/// Periodically removes files of attachments deleted via task/project cascades.
pub fn spawn_sweeper(db: Db) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(30));
        tick.tick().await;
        loop {
            tick.tick().await;
            let db = db.clone();
            let _ = tokio::task::spawn_blocking(move || drain_trash(&db)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_filenames() {
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename(r"C:\Users\me\report.pdf"), "report.pdf");
        assert_eq!(sanitize_filename("a\u{0}b\nc\td.txt"), "abcd.txt");
        assert_eq!(sanitize_filename("invoice\u{202E}fdp.exe"), "invoicefdp.exe");
        assert_eq!(sanitize_filename("  ..  "), "file");
        assert_eq!(sanitize_filename(""), "file");
        let long = format!("{}.tar.gz", "é".repeat(400));
        let s = sanitize_filename(&long);
        assert_eq!(s.chars().count(), MAX_FILENAME_CHARS);
        assert!(s.ends_with(".gz"));
    }

    #[test]
    fn detects_mime_by_extension_and_magic() {
        assert_eq!(detect_mime("a.png", b"\x89PNG\r\n\x1a\n...."), "image/png");
        assert_eq!(detect_mime("a.png", b"<html>"), "application/octet-stream");
        assert_eq!(detect_mime("a.JPG", &[0xFF, 0xD8, 0xFF, 0xE0]), "image/jpeg");
        assert_eq!(detect_mime("a.svg", b"<svg"), "image/svg+xml");
        assert_eq!(detect_mime("noext", b"\x89PNG\r\n\x1a\n"), "application/octet-stream");
    }

    #[test]
    fn content_disposition_is_safe() {
        let v = content_disposition("attachment", "we\"ird;näme.txt");
        let s = v.to_str().unwrap();
        assert!(s.starts_with("attachment; filename=\"we_ird_n_me.txt\"; filename*=UTF-8''we%22ird%3Bn%C3%A4me.txt"), "{s}");
    }
}
