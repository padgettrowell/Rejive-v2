//! Opening, migrating and writing Rejive's database (spec §5), on real files.

use std::path::Path;

use rejive_core::Track;
use rejive_library::{Database, MIGRATIONS, Migration, Notice, OpenError, Opened};

fn open(dir: &Path) -> Opened {
    Database::open(dir).expect("the database opens")
}

#[test]
fn a_setting_saved_through_the_writer_is_there_after_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let writer = open(dir.path())
        .database
        .into_writer(|e| panic!("write failed: {e}"));
    writer.set_setting("volume", "0.8");
    drop(writer);

    let settings = open(dir.path()).database.settings().unwrap();
    assert_eq!(settings.get("volume").map(String::as_str), Some("0.8"));
}

fn add_note(tx: &rusqlite::Transaction) -> rusqlite::Result<()> {
    tx.execute_batch("CREATE TABLE note (text TEXT)")
}

fn with(extra: Migration) -> Vec<Migration> {
    let mut all = MIGRATIONS.to_vec();
    all.push(extra);
    all
}

#[test]
fn a_database_from_a_newer_rejive_is_refused_and_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    drop(Database::open_with(dir.path(), &with(add_note)).unwrap());
    let before = std::fs::read(dir.path().join("rejive.db")).unwrap();

    match Database::open(dir.path()) {
        Err(OpenError::TooNew { found, supported }) => {
            assert_eq!(
                (found, supported),
                (MIGRATIONS.len() as i64 + 1, MIGRATIONS.len() as i64)
            );
        }
        Err(e) => panic!("wrong error: {e}"),
        Ok(_) => panic!("a newer database opened"),
    }
    assert_eq!(std::fs::read(dir.path().join("rejive.db")).unwrap(), before);
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| !n.ends_with("-wal") && !n.ends_with("-shm"))
        .collect();
    names.sort();
    names
}

/// The settings in a copy of a database file, opened as Rejive would.
fn settings_in(file: &Path) -> std::collections::HashMap<String, String> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(file, dir.path().join("rejive.db")).unwrap();
    open(dir.path()).database.settings().unwrap()
}

#[test]
fn the_database_is_backed_up_before_it_is_migrated() {
    let dir = tempfile::tempdir().unwrap();
    let writer = open(dir.path()).database.into_writer(|e| panic!("{e}"));
    assert_eq!(
        files(dir.path()),
        ["rejive.db"],
        "a new database has nothing to back up"
    );
    writer.set_setting("accent", "teal");
    drop(writer);

    drop(Database::open_with(dir.path(), &with(add_note)).unwrap());
    let backup = format!("rejive.db.bak-v{}", MIGRATIONS.len());
    assert_eq!(
        files(dir.path()),
        [String::from("rejive.db"), backup.clone()]
    );
    assert_eq!(settings_in(&dir.path().join(backup))["accent"], "teal");
}

fn broken(tx: &rusqlite::Transaction) -> rusqlite::Result<()> {
    tx.execute_batch("CREATE TABLE nonsense (")
}

#[test]
fn a_failed_migration_leaves_the_database_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let writer = open(dir.path()).database.into_writer(|e| panic!("{e}"));
    writer.set_setting("accent", "teal");
    drop(writer);

    let mut migrations = with(add_note);
    migrations.push(broken);
    assert!(matches!(
        Database::open_with(dir.path(), &migrations),
        Err(OpenError::Sqlite(_))
    ));

    // Still at this Rejive's version (not refused as newer), with its data.
    let settings = open(dir.path()).database.settings().unwrap();
    assert_eq!(settings["accent"], "teal");
    // And the half-run migration left nothing behind: it runs again cleanly.
    drop(Database::open_with(dir.path(), &with(add_note)).unwrap());
}

fn kept_as(opened: &Opened) -> &Path {
    match &opened.notice {
        Some(Notice::Corrupt { kept_as }) => kept_as,
        None => panic!("no corruption notice"),
    }
}

#[test]
fn an_unreadable_database_is_kept_aside_and_a_fresh_one_started_and_the_user_told_once() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("rejive.db"),
        b"this is not a database at all",
    )
    .unwrap();

    let opened = open(dir.path());
    let kept = kept_as(&opened).to_path_buf();
    let name = kept.file_name().unwrap().to_str().unwrap();
    assert!(name.starts_with("rejive.db.corrupt-"), "{name}");
    assert_eq!(
        std::fs::read(&kept).unwrap(),
        b"this is not a database at all"
    );
    assert!(
        opened.database.settings().unwrap().is_empty(),
        "a fresh database"
    );
    drop(opened);

    assert!(open(dir.path()).notice.is_none(), "told once");
}

#[test]
fn a_damaged_database_that_fails_its_check_is_kept_aside() {
    let dir = tempfile::tempdir().unwrap();
    let writer = open(dir.path()).database.into_writer(|e| panic!("{e}"));
    for i in 0..2000 {
        writer.set_setting(&format!("key {i}"), &"x".repeat(100));
    }
    drop(writer);
    let file = dir.path().join("rejive.db");
    let mut bytes = std::fs::read(&file).unwrap();
    let len = bytes.len();
    // Scribble over the pages after the header, as a bad disk might.
    for b in &mut bytes[len / 2..len / 2 + 8192] {
        *b = 0xA5;
    }
    std::fs::write(&file, &bytes).unwrap();

    let opened = open(dir.path());
    assert_eq!(std::fs::read(kept_as(&opened)).unwrap(), bytes);
    assert!(opened.database.settings().unwrap().is_empty());
}

fn refuse_settings(tx: &rusqlite::Transaction) -> rusqlite::Result<()> {
    tx.execute_batch(
        "CREATE TRIGGER refuse BEFORE INSERT ON setting
         BEGIN SELECT RAISE(ABORT, 'disk on fire'); END",
    )
}

#[test]
fn a_failed_write_comes_back_as_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let writer = Database::open_with(dir.path(), &with(refuse_settings))
        .unwrap()
        .database
        .into_writer(move |e| tx.send(e).unwrap());
    writer.set_setting("volume", "0.8");
    drop(writer);

    let errors: Vec<String> = rx.try_iter().collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("disk on fire"), "{errors:?}");
}

fn entry(path: &str, title: &str) -> Track {
    Track {
        artist: format!("{title} artist"),
        album: format!("{title} album"),
        duration: Some(std::time::Duration::from_millis(1234)),
        path: std::path::PathBuf::from(path),
        title: title.into(),
    }
}

#[test]
fn a_saved_queue_reads_back_in_order_and_a_later_save_replaces_it() {
    let dir = tempfile::tempdir().unwrap();
    let writer = open(dir.path()).database.into_writer(|e| panic!("{e}"));
    let saver = writer.saver();
    saver.save_queue(vec![
        entry("/m/a.flac", "A"),
        entry("/m/b.flac", "B"),
        entry("/m/c.flac", "C"),
    ]);
    saver.save_queue(vec![entry("/m/c.flac", "C"), entry("/m/a.flac", "A")]);
    drop(writer);

    assert_eq!(
        open(dir.path()).database.queue().unwrap(),
        [entry("/m/c.flac", "C"), entry("/m/a.flac", "A")]
    );
}

#[test]
fn a_new_database_has_an_empty_queue() {
    let dir = tempfile::tempdir().unwrap();
    assert!(open(dir.path()).database.queue().unwrap().is_empty());
}
