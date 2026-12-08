//! The window layout kept in the database's `setting` rows (spec §5.3, §5.5).

use std::path::Path;

use rejive::layout::{Arrangement, Layout, LayoutStore, Placement, SettingsLayoutStore};
use rejive_library::Database;

/// The store as Rejive builds it at launch, and the writer to close it with.
fn store(dir: &Path) -> (SettingsLayoutStore, rejive_library::Writer) {
    let database = Database::open(dir).unwrap().database;
    let settings = database.settings().unwrap();
    let writer = database.into_writer(|e| panic!("write failed: {e}"));
    (SettingsLayoutStore::new(&settings, writer.saver()), writer)
}

#[test]
fn a_new_database_has_no_saved_layout() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(store(dir.path()).0.load(), None);
}

#[test]
fn the_layout_saved_is_the_layout_loaded_next_launch() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout {
        queue: false,
        library: true,
        arrangement: Arrangement::Stacked,
        splitter: 0.3,
        always_on_top: true,
        placement: Some(Placement {
            x: -1200.5,
            y: 40.0,
            width: 420.0,
            height: 700.25,
        }),
    };
    let (mut first, writer) = store(dir.path());
    first.save(&Layout::default());
    first.save(&layout);
    drop(writer);

    assert_eq!(store(dir.path()).0.load(), Some(layout));
}

#[test]
fn a_layout_never_placed_stays_unplaced() {
    let dir = tempfile::tempdir().unwrap();
    let (mut first, writer) = store(dir.path());
    first.save(&Layout::default());
    drop(writer);
    assert_eq!(store(dir.path()).0.load(), Some(Layout::default()));
}

#[test]
fn closing_the_writer_saves_what_a_store_still_holding_it_sent() {
    let dir = tempfile::tempdir().unwrap();
    let (mut first, writer) = store(dir.path());
    first.save(&Layout {
        queue: false,
        ..Layout::default()
    });
    drop(writer); // `first` is still alive, as the UI's store is at quit
    drop(first);
    assert_eq!(store(dir.path()).0.load().map(|l| l.queue), Some(false));
}
