// Database handle: ONE writer connection (serialised behind a mutex) + a pool of read-only
// connections. SQLite in WAL mode lets readers run concurrently with the single writer, so reads
// never queue behind writes, and a single writer means no SQLITE_BUSY between our own writers.
//
// Handlers should run DB work off the async worker threads through the `AppState` helpers
// (main.rs), which execute the closure on tokio's blocking pool:
//
//   state.read(move |db| { ... Ok(value) }).await?      // SELECT-only work on a pooled reader
//   state.write(move |db| { ... Ok(value) }).await?     // anything that writes (db: &mut Connection)
//   state.write_tx(move |db| { ... Ok(value) }).await?  // same, inside one IMMEDIATE transaction
//
// Reader connections are `PRAGMA query_only`, so an accidental write through `read` fails loudly
// ("attempt to write a readonly database") instead of racing the writer. Inside the closure use
// the handler's own clone of `AppState` for `emit` (e.g. `state.clone().write(move |db| { ...
// state.emit(..) })`). The deprecated, now unused `lock(&state.db)` returned the writer guard synchronously;
// always use the async helpers.
use r2d2::{Pool, PooledConnection};
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::Connection;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

pub type Reader = PooledConnection<SqliteConnectionManager>;

pub struct Database {
    writer: Mutex<Connection>,
    readers: Pool<SqliteConnectionManager>,
    path: PathBuf,
}

pub type Db = Arc<Database>;

/// Per-connection settings shared by the writer and every reader (journal_mode=WAL is persistent
/// and set once on the file by `db::init`).
pub fn configure(conn: &Connection) -> rusqlite::Result<()> { crate::security::configure_connection(conn) }

impl Database {
    /// Wraps an already initialised (schema + WAL) writer connection and opens the reader pool on
    /// the same file. `readers` = max pooled read connections.
    pub fn new(writer: Connection, path: impl AsRef<Path>, readers: u32) -> Result<Db, r2d2::Error> {
        let path = path.as_ref().to_path_buf();
        let manager = SqliteConnectionManager::file(&path).with_init(|c| {
            configure(c)?;
            c.execute_batch("PRAGMA query_only = ON;")
        });
        let readers = Pool::builder()
            .max_size(readers.max(1))
            .min_idle(Some(1))
            .connection_timeout(Duration::from_secs(10))
            .build(manager)?;
        Ok(Arc::new(Database { writer: Mutex::new(writer), readers, path }))
    }

    /// The writer connection. A panic while holding it must not take the whole API down, so a
    /// poisoned guard is recovered (rusqlite rolls back an open Transaction on drop).
    pub fn writer(&self) -> MutexGuard<'_, Connection> {
        self.writer.lock().unwrap_or_else(|poisoned| { self.writer.clear_poison(); poisoned.into_inner() })
    }

    /// A pooled read-only connection (blocks while all readers are busy, up to 10 s).
    pub fn reader(&self) -> Result<Reader, r2d2::Error> { self.readers.get() }

    pub fn path(&self) -> &Path { &self.path }

    /// Folds the WAL back into the main file (used on shutdown so the DB file is self-contained).
    pub fn checkpoint(&self) -> rusqlite::Result<()> {
        self.writer().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
    }
}
