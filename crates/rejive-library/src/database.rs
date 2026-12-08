//! Rejive's SQLite database (spec §5): opening it, migrating it, and the
//! writer thread that saves changes without the caller waiting (spec §2.3).

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crossbeam_channel::Sender;
use rejive_core::Track;
use rusqlite::{Connection, params};

/// The database's file name inside the data folder.
pub const FILE_NAME: &str = "rejive.db";

/// A schema change. Migration N takes the database from version N-1 to N.
pub type Migration = fn(&rusqlite::Transaction) -> rusqlite::Result<()>;

/// Migration 1: the v1 schema (spec §5.3).
fn schema_v1(tx: &rusqlite::Transaction) -> rusqlite::Result<()> {
    tx.execute_batch(
        "CREATE TABLE library_folder (
            id INTEGER PRIMARY KEY,
            path TEXT UNIQUE NOT NULL,
            added_at INTEGER
        );
        CREATE TABLE track (
            id INTEGER PRIMARY KEY,
            folder_id INTEGER NOT NULL REFERENCES library_folder(id) ON DELETE CASCADE,
            path TEXT UNIQUE NOT NULL,
            size INTEGER NOT NULL,
            mtime INTEGER NOT NULL,
            title TEXT, artist TEXT, album_artist TEXT, album TEXT, genre TEXT,
            track_no INTEGER, disc_no INTEGER, year INTEGER,
            duration_ms INTEGER,
            format TEXT,
            sample_rate INTEGER, bit_depth INTEGER, channels INTEGER,
            has_embedded_art INTEGER
        );
        CREATE TABLE playlist (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            created_at INTEGER,
            updated_at INTEGER
        );
        CREATE TABLE playlist_entry (
            playlist_id INTEGER NOT NULL REFERENCES playlist(id) ON DELETE CASCADE,
            position INTEGER NOT NULL,
            path TEXT NOT NULL,
            title TEXT, artist TEXT, album TEXT,
            duration_ms INTEGER,
            PRIMARY KEY (playlist_id, position)
        );
        CREATE TABLE queue_entry (
            position INTEGER PRIMARY KEY,
            path TEXT NOT NULL,
            title TEXT, artist TEXT, album TEXT,
            duration_ms INTEGER
        );
        CREATE TABLE setting (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );",
    )
}

/// The migrations built into this Rejive, in order.
pub const MIGRATIONS: &[Migration] = &[schema_v1];

/// Why the database couldn't be opened.
#[derive(Debug)]
pub enum OpenError {
    /// Written by a newer Rejive; opening it could lose what that one saved.
    TooNew {
        found: i64,
        supported: i64,
    },
    Io(std::io::Error),
    Sqlite(rusqlite::Error),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::TooNew { found, supported } => write!(
                f,
                "this database was written by a newer Rejive (schema version {found}; \
                 this Rejive understands up to {supported}). Update Rejive to open it."
            ),
            OpenError::Io(e) => write!(f, "{e}"),
            OpenError::Sqlite(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for OpenError {}

impl From<std::io::Error> for OpenError {
    fn from(e: std::io::Error) -> Self {
        OpenError::Io(e)
    }
}

impl From<rusqlite::Error> for OpenError {
    fn from(e: rusqlite::Error) -> Self {
        OpenError::Sqlite(e)
    }
}

/// An open database, migrated to the latest schema.
pub struct Database {
    conn: Connection,
}

/// Copy the database to `to` as it stands, including anything still in the
/// WAL file. An older backup of the same version is replaced.
fn back_up(conn: &Connection, to: &Path) -> Result<(), OpenError> {
    if to.exists() {
        std::fs::remove_file(to)?;
    }
    conn.execute("VACUUM INTO ?1", params![to.to_string_lossy()])?;
    Ok(())
}

/// Open the file and check it's sound (spec §5.7).
fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    let check: String = conn.pragma_query_value(None, "quick_check", |r| r.get(0))?;
    if check != "ok" {
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
            Some(check),
        ));
    }
    conn.pragma_update(None, "foreign_keys", true)?;
    Ok(conn)
}

/// Whether `e` says the file is damaged, rather than that it couldn't be
/// reached (locked, read-only, no permission), which renaming wouldn't fix.
fn is_corrupt(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase)
    )
}

/// Rename a damaged database to `rejive.db.corrupt-<unix seconds>`, with its
/// WAL and shared-memory files, so a fresh one can start. Nothing is deleted.
fn set_aside(path: &Path) -> std::io::Result<PathBuf> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let kept_as = path.with_file_name(format!("{FILE_NAME}.corrupt-{stamp}"));
    std::fs::rename(path, &kept_as)?;
    for side in ["-wal", "-shm"] {
        let from = path.with_file_name(format!("{FILE_NAME}{side}"));
        if from.exists() {
            std::fs::rename(
                &from,
                path.with_file_name(format!("{FILE_NAME}.corrupt-{stamp}{side}")),
            )?;
        }
    }
    Ok(kept_as)
}

/// Something the user should be told once, at launch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// The database couldn't be read. It was renamed to `kept_as` and a fresh
    /// one started.
    Corrupt { kept_as: PathBuf },
}

/// What [`Database::open`] gives back.
pub struct Opened {
    pub database: Database,
    pub notice: Option<Notice>,
}

impl Database {
    /// Open (or create) `rejive.db` in `dir`, migrated to the latest schema.
    pub fn open(dir: &Path) -> Result<Opened, OpenError> {
        Self::open_with(dir, MIGRATIONS)
    }

    /// [`Database::open`] with its own migrations, for testing the rules every
    /// migration follows.
    #[doc(hidden)]
    pub fn open_with(dir: &Path, migrations: &[Migration]) -> Result<Opened, OpenError> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(FILE_NAME);
        let (mut conn, notice) = match connect(&path) {
            Ok(conn) => (conn, None),
            Err(e) if is_corrupt(&e) => {
                let kept_as = set_aside(&path)?;
                (connect(&path)?, Some(Notice::Corrupt { kept_as }))
            }
            Err(e) => return Err(e.into()),
        };
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let latest = migrations.len() as i64;
        if version > latest {
            return Err(OpenError::TooNew {
                found: version,
                supported: latest,
            });
        }
        if version > 0 && version < latest {
            back_up(&conn, &dir.join(format!("{FILE_NAME}.bak-v{version}")))?;
        }
        let tx = conn.transaction()?;
        for (i, migrate) in migrations.iter().enumerate().skip(version as usize) {
            migrate(&tx)?;
            tx.pragma_update(None, "user_version", i as i64 + 1)?;
        }
        tx.commit()?;
        Ok(Opened {
            database: Database { conn },
            notice,
        })
    }

    /// Every `setting` row, read once at launch.
    pub fn settings(&self) -> rusqlite::Result<HashMap<String, String>> {
        let mut stmt = self.conn.prepare("SELECT key, value FROM setting")?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }

    /// The saved Queue, in order, read once at launch.
    pub fn queue(&self) -> rusqlite::Result<Vec<Track>> {
        let mut stmt = self.conn.prepare(
            "SELECT path, title, artist, album, duration_ms FROM queue_entry ORDER BY position",
        )?;
        stmt.query_map([], |r| {
            let path: String = r.get(0)?;
            let duration: Option<i64> = r.get(4)?;
            Ok(Track {
                path: PathBuf::from(path),
                title: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                artist: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                album: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                duration: duration.map(|ms| Duration::from_millis(ms.max(0) as u64)),
            })
        })?
        .collect()
    }

    /// Hand the connection to a writer thread. A failed write is passed to
    /// `on_error` on that thread.
    pub fn into_writer(self, on_error: impl Fn(String) + Send + 'static) -> Writer {
        let (tx, rx) = crossbeam_channel::unbounded::<Write>();
        let mut conn = self.conn;
        let thread = thread::Builder::new()
            .name("sqlite writer".into())
            .spawn(move || {
                for write in rx {
                    let saved = match write {
                        Write::Settings(rows) => save_settings(&mut conn, &rows),
                        Write::Queue(entries) => save_queue(&mut conn, &entries),
                        Write::Close => break,
                    };
                    if let Err(e) = saved {
                        on_error(e.to_string());
                    }
                }
            })
            .expect("the writer thread starts");
        Writer {
            saver: Saver(tx),
            thread: Some(thread),
        }
    }
}

/// One change for the writer to save, in its own transaction (spec §5.4).
enum Write {
    Settings(Vec<(String, String)>),
    /// The whole Queue, replacing what was saved.
    Queue(Vec<Track>),
    /// Everything sent before this is saved; stop.
    Close,
}

fn save_settings(conn: &mut Connection, rows: &[(String, String)]) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    for (key, value) in rows {
        tx.execute(
            "INSERT INTO setting (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
    }
    tx.commit()
}

fn save_queue(conn: &mut Connection, entries: &[Track]) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM queue_entry", [])?;
    {
        let mut insert = tx.prepare(
            "INSERT INTO queue_entry (position, path, title, artist, album, duration_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for (position, track) in entries.iter().enumerate() {
            insert.execute(params![
                position as i64,
                track.path.to_string_lossy(),
                track.title,
                track.artist,
                track.album,
                track.duration.map(|d| d.as_millis() as i64),
            ])?;
        }
    }
    tx.commit()
}

/// A way to send changes to the writer, for whoever makes them. The caller
/// never waits. Changes sent after the [`Writer`] has closed are dropped.
#[derive(Clone)]
pub struct Saver(Sender<Write>);

impl Saver {
    pub fn set_setting(&self, key: &str, value: &str) {
        self.set_settings([(key, value)]);
    }

    /// The whole Queue, in order, replacing what was saved (spec §5.4).
    pub fn save_queue(&self, entries: Vec<Track>) {
        let _ = self.0.send(Write::Queue(entries));
    }

    /// Several settings saved together, in one transaction.
    pub fn set_settings<'a>(&self, rows: impl IntoIterator<Item = (&'a str, &'a str)>) {
        let rows = rows
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        let _ = self.0.send(Write::Settings(rows));
    }
}

/// The writer thread. Dropping it saves every change already sent, from any
/// [`Saver`], then closes the database (spec §2.3, quit step 4).
pub struct Writer {
    saver: Saver,
    thread: Option<thread::JoinHandle<()>>,
}

impl Writer {
    pub fn saver(&self) -> Saver {
        self.saver.clone()
    }

    pub fn set_setting(&self, key: &str, value: &str) {
        self.saver.set_setting(key, value);
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let _ = self.saver.0.send(Write::Close);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
