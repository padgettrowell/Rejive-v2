//! The Queue panel, run headless (spec §6.3, §6.5): rows, selection, removing,
//! reordering, and music dropped on the window.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use rejive::layout::MemoryLayoutStore;
use rejive::ui::{self, Ui};
use rejive::{Command, Commands};
use rejive_core::{EntryId, Message, PlayState, PlayerState, QueueEntry, QueueView, Track};
use rune::{Env, Runtime};

struct Window {
    rt: Runtime<Ui>,
    messages: mpsc::Receiver<Message>,
    imports: mpsc::Receiver<Vec<PathBuf>>,
}

impl Window {
    fn new() -> Self {
        let (tx, messages) = mpsc::channel();
        let (import_tx, imports) = mpsc::channel();
        let senders = std::sync::Mutex::new((tx, import_tx));
        let commands = Commands::new(move |command| {
            let senders = senders.lock().unwrap();
            let _ = match command {
                Command::Core(m) => senders.0.send(m).map_err(drop),
                Command::Import(paths) => senders.1.send(paths).map_err(drop),
            };
        });
        let mut rt = ui::app(Box::new(MemoryLayoutStore::default()))
            .headless_runtime((340.0, 720.0), Env::new(false, 1.0));
        rt.update(move |ui, _| ui.connect(commands, None));
        rt.frame(0.0);
        Window {
            rt,
            messages,
            imports,
        }
    }

    /// The window showing this Queue, the first entry current and paused.
    fn with(entries: Vec<QueueEntry>) -> Self {
        let mut w = Window::new();
        let current = entries.first().cloned();
        let view = QueueView {
            entries: entries.into(),
            version: 1,
        };
        w.rt.update(move |ui, _| {
            ui.queue_changed(view);
            ui.player_changed(PlayerState {
                current,
                play_state: PlayState::Paused,
                volume: 1.0,
                random: false,
            });
        });
        w.rt.frame(0.0);
        w
    }

    fn texts(&self) -> Vec<String> {
        self.rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    fn sent(&self) -> Vec<Message> {
        self.messages.try_iter().collect()
    }
}

fn entry(id: u64, title: &str, artist: &str, secs: Option<u64>) -> QueueEntry {
    QueueEntry::new(
        EntryId(id),
        Track {
            title: title.into(),
            artist: artist.into(),
            album: "Album".into(),
            duration: secs.map(Duration::from_secs),
            path: PathBuf::from(format!("/m/{title}.flac")),
        },
    )
}

/// Four rows: One to Four, ids 1 to 4.
fn four() -> Vec<QueueEntry> {
    ["One", "Two", "Three", "Four"]
        .iter()
        .enumerate()
        .map(|(i, t)| entry(i as u64 + 1, t, "Band", Some(60)))
        .collect()
}

#[test]
fn each_row_shows_the_title_the_artist_and_the_time_or_missing() {
    let mut gone = entry(2, "Gone", "Somebody", Some(10));
    gone.missing = true;
    let w = Window::with(vec![
        entry(1, "Song", "Band", Some(205)),
        gone,
        entry(3, "Odd", "", None),
    ]);
    let texts = w.texts();
    for expected in ["Song", "Band", "3:25", "Gone", "Somebody", "Missing", "Odd"] {
        assert!(
            texts.iter().any(|t| t == expected),
            "{expected:?} in {texts:?}"
        );
    }
    assert!(
        !texts.iter().any(|t| t == "0:10"),
        "a Missing row shows Missing, not its time"
    );
    assert!(
        !texts
            .iter()
            .any(|t| t == "Drop music here, or find it in the Library")
    );
}

impl Window {
    /// Click the row for entry `id`, holding `mods`.
    fn click(&mut self, id: u64, mods: rune::Mods) {
        let key = format!("queue-row-{id}");
        let (x, y) = self.rt.find(&key).unwrap_or_else(|| panic!("no row {key}"));
        self.rt.physical_input(rune::PhysicalInput::Modifiers(mods));
        self.rt.pointer_down(x, y);
        self.rt.pointer_up(x, y);
        // The press is handled as the frame is drawn, so let go after it.
        self.rt.frame(0.0);
        self.rt
            .physical_input(rune::PhysicalInput::Modifiers(rune::Mods::default()));
    }

    fn key(&mut self, key: rune::Key, mods: rune::Mods) {
        self.rt.key(rune::KeyEvent { key, mods });
        self.rt.frame(0.0);
    }
}

const PLAIN: rune::Mods = rune::Mods {
    shift: false,
    ctrl: false,
    alt: false,
    cmd: false,
    logo: false,
};
/// Cmd on macOS, Ctrl on Windows: both held, so the test runs on either.
const MOD: rune::Mods = rune::Mods {
    shift: false,
    ctrl: true,
    alt: false,
    cmd: true,
    logo: false,
};
const SHIFT: rune::Mods = rune::Mods {
    shift: true,
    ctrl: false,
    alt: false,
    cmd: false,
    logo: false,
};

fn removed(w: &Window) -> Vec<Vec<u64>> {
    w.sent()
        .into_iter()
        .filter_map(|m| match m {
            Message::Remove(ids) => Some(ids.into_iter().map(|e| e.0).collect()),
            _ => None,
        })
        .collect()
}

#[test]
fn click_selects_a_row_and_delete_removes_it() {
    let mut w = Window::with(four());
    w.key(rune::Key::Delete, PLAIN);
    assert!(removed(&w).is_empty(), "nothing selected, nothing removed");
    w.click(2, PLAIN);
    w.click(3, PLAIN);
    w.key(rune::Key::Delete, PLAIN);
    assert_eq!(
        removed(&w),
        [vec![3]],
        "a plain click replaces the selection"
    );
}

#[test]
fn shift_click_selects_a_run_and_mod_click_toggles_one() {
    let mut w = Window::with(four());
    w.click(1, PLAIN);
    w.click(3, SHIFT);
    w.key(rune::Key::Delete, PLAIN);
    assert_eq!(removed(&w), [vec![1, 2, 3]]);

    w.click(1, PLAIN);
    w.click(4, MOD);
    w.click(2, MOD);
    w.click(1, MOD);
    w.key(rune::Key::Delete, PLAIN);
    assert_eq!(removed(&w), [vec![2, 4]], "in Queue order");
}

#[test]
fn mod_a_selects_every_row() {
    let mut w = Window::with(four());
    w.key(rune::Key::Command('a'), MOD);
    w.key(rune::Key::Delete, PLAIN);
    assert_eq!(removed(&w), [vec![1, 2, 3, 4]]);
}

#[cfg(target_os = "macos")]
#[test]
fn backspace_removes_the_selection_on_macos() {
    let mut w = Window::with(four());
    w.click(2, PLAIN);
    w.key(rune::Key::Backspace, PLAIN);
    assert_eq!(removed(&w), [vec![2]]);
}

fn played(w: &Window) -> Vec<u64> {
    w.sent()
        .into_iter()
        .filter_map(|m| match m {
            Message::PlayEntry(id) => Some(id.0),
            _ => None,
        })
        .collect()
}

#[test]
fn double_clicking_a_row_plays_it() {
    let mut w = Window::with(four());
    w.click(3, PLAIN);
    w.click(3, PLAIN);
    assert_eq!(played(&w), [3]);
}

#[test]
fn enter_plays_the_selected_row() {
    let mut w = Window::with(four());
    w.key(rune::Key::Enter, PLAIN);
    assert!(played(&w).is_empty(), "nothing selected");
    w.click(2, PLAIN);
    w.key(rune::Key::Enter, PLAIN);
    assert_eq!(played(&w), [2]);
}

impl Window {
    fn press(&mut self, key: &str) {
        let (x, y) = self
            .rt
            .find(key)
            .unwrap_or_else(|| panic!("no element keyed {key:?}"));
        self.rt.pointer_down(x, y);
        self.rt.pointer_up(x, y);
        self.rt.frame(0.0);
    }

    fn shows(&self, text: &str) -> bool {
        self.texts().iter().any(|t| t == text)
    }
}

const QUEUE_EMPTY: &str = "Drop music here, or find it in the Library";
const LIBRARY_EMPTY: &str = "Add a Library folder";

#[test]
fn music_dropped_on_the_window_is_imported_and_the_queue_tab_shown() {
    let mut w = Window::new();
    w.press("tab-library");
    assert!(w.shows(LIBRARY_EMPTY));

    let dropped = vec![
        PathBuf::from("/music/Album"),
        PathBuf::from("/music/song.flac"),
    ];
    w.rt.drop_files(dropped.clone(), Some((170.0, 100.0)));
    w.rt.frame(0.0);
    assert_eq!(w.imports.try_iter().collect::<Vec<_>>(), [dropped]);
    assert!(w.shows(QUEUE_EMPTY), "{:?}", w.texts());
}

#[test]
fn the_empty_queues_button_opens_the_library() {
    let mut w = Window::new();
    w.press("toggle-library"); // hide the Library
    assert!(w.shows(QUEUE_EMPTY) && !w.shows(LIBRARY_EMPTY));
    w.press("open-library");
    assert!(w.shows(LIBRARY_EMPTY), "{:?}", w.texts());
}

#[test]
fn music_dropped_while_the_queue_is_hidden_shows_it() {
    let mut w = Window::new();
    w.press("toggle-queue");
    assert!(!w.shows(QUEUE_EMPTY));
    w.rt.drop_files(
        vec![PathBuf::from("/music/song.flac")],
        Some((170.0, 100.0)),
    );
    w.rt.frame(0.0);
    assert!(w.shows(QUEUE_EMPTY), "{:?}", w.texts());
}

impl Window {
    /// Drag the row for entry `from` to a quarter of the way down the row
    /// for entry `to`.
    fn drag(&mut self, from: u64, to: u64, quarter: f32) {
        let (x, y) = self.rt.find(&format!("queue-row-{from}")).unwrap();
        let [_, top, _, h] = self
            .rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(format!("queue-row-{to}").as_str()))
            .unwrap()
            .rect;
        let target = top + h * quarter;
        self.rt.pointer_down(x, y);
        self.rt.frame(0.0);
        for step in 1..=4 {
            self.rt
                .pointer_move(x, y + (target - y) * step as f32 / 4.0);
            self.rt.frame(0.0);
        }
        self.rt.pointer_up(x, target);
        self.rt.frame(0.0);
    }
}

fn moves(w: &Window) -> Vec<(Vec<u64>, Option<u64>)> {
    w.sent()
        .into_iter()
        .filter_map(|m| match m {
            Message::Move { entries, before } => Some((
                entries.into_iter().map(|e| e.0).collect(),
                before.map(|b| b.0),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn dragging_a_row_moves_it_to_where_it_is_dropped() {
    let mut w = Window::with(four());
    w.drag(1, 3, 0.75); // into the lower half of Three: after it
    assert_eq!(moves(&w), [(vec![1], Some(4))]);
    w.drag(4, 2, 0.25); // into the upper half of Two: before it
    assert_eq!(moves(&w), [(vec![4], Some(2))]);
    w.drag(2, 4, 0.75); // after the last row
    assert_eq!(moves(&w), [(vec![2], None)]);
}

#[test]
fn dragging_a_selected_row_moves_the_whole_selection() {
    let mut w = Window::with(four());
    w.click(3, PLAIN);
    w.click(4, SHIFT);
    w.drag(4, 1, 0.25);
    assert_eq!(moves(&w), [(vec![3, 4], Some(1))]);
}

#[test]
fn a_click_without_a_drag_moves_nothing() {
    let mut w = Window::with(four());
    w.click(2, PLAIN);
    assert!(moves(&w).is_empty());
}
