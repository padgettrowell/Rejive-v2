//! A committed database at each schema version (spec §10.4). Every later
//! Rejive must open each one and carry forward the Queue, Playlists, settings
//! and Library folders (spec §5.6). The `track` table may be dropped by a
//! migration, so it isn't checked.
//!
//! These read the tables with SQL: the file is the interface a migration has
//! to honour, and the Library, Queue and Playlist reads come in later slices.
//!
//! Regenerate a fixture only when adding a new schema version:
//! `cargo test -p rejive-library --test fixtures_db -- --ignored`

use std::path::{Path, PathBuf};

use rejive_library::Database;
use rusqlite::Connection;

fn fixture(version: u32) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../testdata/db/v{version}.db"))
}

/// What every fixture holds, whatever its version.
const FOLDER: &str = "/Music";
const QUEUE: &[(&str, &str)] = &[("/Music/A/one.flac", "One"), ("/elsewhere/two.mp3", "Two")];
const PLAYLIST: &str = "Road trip";
const SETTING: (&str, &str) = ("accent", "teal");

#[test]
#[ignore = "writes testdata/db/v1.db; run by hand when the schema version changes"]
fn write_fixture_v1() {
    let dir = tempfile::tempdir().unwrap();
    drop(Database::open(dir.path()).unwrap());
    let conn = Connection::open(dir.path().join("rejive.db")).unwrap();
    conn.execute_batch(&format!(
        "INSERT INTO library_folder (id, path, added_at) VALUES (1, '{FOLDER}', 1700000000);
         INSERT INTO track (folder_id, path, size, mtime, title)
             VALUES (1, '{FOLDER}/A/one.flac', 1000, 1700000000, 'One');
         INSERT INTO queue_entry (position, path, title, artist, album, duration_ms)
             VALUES (0, '{}', '{}', 'Artist', 'A', 1000), (1, '{}', '{}', NULL, NULL, 2000);
         INSERT INTO playlist (id, name, created_at, updated_at) VALUES (1, '{PLAYLIST}', 1, 1);
         INSERT INTO playlist_entry (playlist_id, position, path, title)
             VALUES (1, 0, '{}', '{}');
         INSERT INTO setting (key, value) VALUES ('{}', '{}');",
        QUEUE[0].0,
        QUEUE[0].1,
        QUEUE[1].0,
        QUEUE[1].1,
        QUEUE[0].0,
        QUEUE[0].1,
        SETTING.0,
        SETTING.1,
    ))
    .unwrap();
    let out = fixture(1);
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&out);
    conn.execute("VACUUM INTO ?1", [out.to_string_lossy()])
        .unwrap();
}

/// Open a copy of `fixture` as Rejive would, then hand back the migrated file.
fn opened(fixture: &Path) -> (tempfile::TempDir, Connection) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(fixture, dir.path().join("rejive.db")).unwrap();
    let opened = Database::open(dir.path()).expect("the fixture opens");
    assert!(opened.notice.is_none(), "the fixture isn't corrupt");
    drop(opened);
    let conn = Connection::open(dir.path().join("rejive.db")).unwrap();
    (dir, conn)
}

fn strings(conn: &Connection, sql: &str) -> Vec<String> {
    let mut stmt = conn.prepare(sql).unwrap();
    stmt.query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn every_committed_database_carries_its_data_forward() {
    let mut checked = 0;
    for version in 1.. {
        let path = fixture(version);
        if !path.exists() {
            break;
        }
        let (_dir, conn) = opened(&path);
        let at = format!("fixture v{version}");
        assert_eq!(
            strings(&conn, "SELECT path FROM library_folder"),
            [FOLDER],
            "{at}"
        );
        assert_eq!(
            strings(&conn, "SELECT path FROM queue_entry ORDER BY position"),
            QUEUE.iter().map(|q| q.0).collect::<Vec<_>>(),
            "{at}"
        );
        assert_eq!(
            strings(&conn, "SELECT title FROM queue_entry ORDER BY position"),
            ["One", "Two"],
            "{at}"
        );
        assert_eq!(
            strings(&conn, "SELECT name FROM playlist"),
            [PLAYLIST],
            "{at}"
        );
        assert_eq!(
            strings(&conn, "SELECT path FROM playlist_entry"),
            [QUEUE[0].0],
            "{at}"
        );
        assert_eq!(
            strings(
                &conn,
                &format!("SELECT value FROM setting WHERE key = '{}'", SETTING.0)
            ),
            [SETTING.1],
            "{at}"
        );
        checked += 1;
    }
    assert_eq!(
        checked,
        rejive_library::MIGRATIONS.len(),
        "a committed database for every schema version"
    );
}
