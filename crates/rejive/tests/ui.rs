//! The real window, run headless: press and type at it, then check what reaches
//! the core and what's shown (spec §6, §10.5).

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use rejive::layout::MemoryLayoutStore;
use rejive::ui::{self, Ui};
use rejive::{Command, Commands};
use rejive_core::{EntryId, Message, PlayState, PlayerState, QueueEntry};
use rune::{Env, Runtime};

/// The window at its default size, light, with the core's messages caught.
fn window() -> (Runtime<Ui>, mpsc::Receiver<Message>) {
    window_with(MemoryLayoutStore::default())
}

/// The window, its layout loaded from and saved to `store`.
fn window_with(store: MemoryLayoutStore) -> (Runtime<Ui>, mpsc::Receiver<Message>) {
    let (rt, rx, _) = window_importing(store);
    (rt, rx)
}

/// The window, with the core's messages and the paths sent to import caught
/// separately.
fn window_importing(
    store: MemoryLayoutStore,
) -> (
    Runtime<Ui>,
    mpsc::Receiver<Message>,
    mpsc::Receiver<Vec<PathBuf>>,
) {
    let (tx, rx) = mpsc::channel();
    let (import_tx, imports) = mpsc::channel();
    let senders = std::sync::Mutex::new((tx, import_tx));
    let commands = Commands::new(move |command| {
        let senders = senders.lock().unwrap();
        let _ = match command {
            Command::Core(m) => senders.0.send(m).map_err(drop),
            Command::Import(paths) => senders.1.send(paths).map_err(drop),
        };
    });
    let mut rt = ui::app(Box::new(store)).headless_runtime((340.0, 480.0), Env::new(false, 1.0));
    rt.update(move |ui, _| ui.connect(commands, None));
    rt.frame(0.0);
    (rt, rx, imports)
}

fn press(rt: &mut Runtime<Ui>, key: &str) {
    let (x, y) = rt
        .find(key)
        .unwrap_or_else(|| panic!("no element keyed {key:?}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}

#[test]
fn pressing_play_tells_the_core() {
    let (mut rt, rx) = window();
    press(&mut rt, "play-pause");
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Message::Play]);
}

fn playing(title: &str) -> PlayerState {
    PlayerState {
        current: Some(QueueEntry::from_path(
            EntryId(1),
            PathBuf::from(format!("/music/{title}.flac")),
        )),
        play_state: PlayState::Playing,
        volume: 1.0,
        random: false,
    }
}

fn show(rt: &mut Runtime<Ui>, state: PlayerState) {
    rt.update(move |ui, _| {
        ui.player_changed(state);
    });
    rt.frame(0.0);
}

/// Every piece of text on screen, leaving out what's animating away.
fn texts(rt: &Runtime<Ui>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.text)
        .collect()
}

#[test]
fn the_player_shows_nothing_playing_until_there_is_a_current_track() {
    let (mut rt, _) = window();
    assert!(
        texts(&rt).contains(&"Nothing playing".to_string()),
        "{:?}",
        texts(&rt)
    );

    show(&mut rt, playing("Black Dog"));
    let shown = texts(&rt);
    assert!(shown.contains(&"Black Dog".to_string()), "{shown:?}");
    assert!(!shown.contains(&"Nothing playing".to_string()), "{shown:?}");
}

#[test]
fn the_window_is_titled_by_the_current_track() {
    assert_eq!(
        ui::window_title(&playing("Black Dog")),
        "Black Dog — Rejive"
    );
    let stopped = PlayerState {
        current: None,
        ..playing("x")
    };
    assert_eq!(ui::window_title(&stopped), "Rejive");
}

/// The window, connected to a clock stopped at `elapsed` into a Track `total` long.
fn window_at(elapsed: Duration, total: Duration) -> (Runtime<Ui>, mpsc::Receiver<Message>) {
    let (mut rt, rx) = window();
    let clock = rejive_audio::testing::fixed_clock(elapsed, Some(total));
    rt.update(move |ui, _| ui.set_clock(clock));
    show(&mut rt, playing("Black Dog"));
    (rt, rx)
}

/// An element's drawn rectangle: x, y, width, height.
fn rect(rt: &Runtime<Ui>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("no element keyed {key:?}"))
        .rect
}

#[test]
fn dragging_the_seek_bar_seeks_once_on_release() {
    let (mut rt, rx) = window_at(Duration::from_secs(10), Duration::from_secs(200));
    let [bx, by, bw, bh] = rect(&rt, "seek");
    let y = by + bh / 2.0;
    let (x, _) = rt.find("seek").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(bx + bw * 0.6, y);
    rt.frame(0.0);
    rt.pointer_move(bx + bw * 0.75, y);
    rt.frame(0.0);
    assert!(rx.try_recv().is_err(), "nothing is sent while dragging");

    rt.pointer_up(bx + bw * 0.75, y);
    rt.frame(0.0);
    let sent: Vec<_> = rx.try_iter().collect();
    let [Message::Seek(to)] = sent[..] else {
        panic!("expected one Seek, got {sent:?}");
    };
    // Three-quarters of 200 s, give or take the knob's width.
    assert!((140..=160).contains(&to.as_secs()), "sought to {to:?}");
}

/// The slider keyed `key`, as a screen reader steps it: arrow keys from focus.
fn step(rt: &mut Runtime<Ui>, key: &str, arrow: rune::Key) {
    let (x, y) = rt
        .find(key)
        .unwrap_or_else(|| panic!("no element keyed {key:?}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    rt.key(rune::KeyEvent {
        key: arrow,
        mods: Default::default(),
    });
    rt.frame(0.0);
}

#[test]
fn the_volume_slider_shows_the_volume_and_changes_it() {
    let (mut rt, rx) = window();
    show(
        &mut rt,
        PlayerState {
            volume: 0.5,
            ..playing("Black Dog")
        },
    );
    let volume = rt
        .elements()
        .into_iter()
        .find(|e| e.role == "slider" && e.label.as_deref() == Some("Volume"))
        .expect("a Volume slider");
    assert_eq!(volume.key.as_deref(), Some("volume"));

    step(&mut rt, "volume", rune::Key::Right);
    let sent: Vec<_> = rx.try_iter().collect();
    let Some(Message::SetVolume(v)) = sent.last() else {
        panic!("expected a volume change, got {sent:?}");
    };
    assert!(*v > 0.5, "Right turns it up from where it was: {v}");
}

#[test]
fn shuffle_and_random_reach_the_core() {
    let (mut rt, rx) = window();
    show(&mut rt, playing("Black Dog"));
    press(&mut rt, "shuffle");
    press(&mut rt, "random");
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        [Message::Shuffle, Message::SetRandom(true)]
    );

    show(
        &mut rt,
        PlayerState {
            random: true,
            ..playing("Black Dog")
        },
    );
    press(&mut rt, "random");
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        [Message::SetRandom(false)]
    );
}

const QUEUE_EMPTY: &str = "Drop music here, or find it in the Library";
const LIBRARY_EMPTY: &str = "Add a Library folder";

fn shows(rt: &Runtime<Ui>, text: &str) -> bool {
    texts(rt).iter().any(|t| t == text)
}

#[test]
fn rejive_opens_on_the_queue_tab() {
    let (mut rt, _) = window();
    assert!(shows(&rt, QUEUE_EMPTY), "{:?}", texts(&rt));
    assert!(!shows(&rt, LIBRARY_EMPTY));

    press(&mut rt, "tab-library");
    assert!(shows(&rt, LIBRARY_EMPTY), "{:?}", texts(&rt));
    assert!(!shows(&rt, QUEUE_EMPTY));
}

fn has(rt: &Runtime<Ui>, key: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| !e.exiting && e.key.as_deref() == Some(key))
}

#[test]
fn hiding_a_panel_lets_the_other_fill_and_hiding_both_leaves_the_mini_player() {
    let store = MemoryLayoutStore::default();
    let (mut rt, _) = window_with(store.clone());

    press(&mut rt, "toggle-library");
    assert!(shows(&rt, QUEUE_EMPTY));
    assert!(!has(&rt, "tab-queue"), "no tabs with one panel");
    assert!(!store.saved().unwrap().library, "the choice is saved");

    press(&mut rt, "toggle-queue");
    assert!(!has(&rt, "panels"), "the mini player: no panels");
    assert!(has(&rt, "player"));

    press(&mut rt, "toggle-library");
    assert!(shows(&rt, LIBRARY_EMPTY), "the Library fills the space");
}

#[test]
fn stacked_shows_both_panels_and_the_splitter_position_is_saved() {
    let store = MemoryLayoutStore::default();
    let (mut rt, _) = window_with(store.clone());
    press(&mut rt, "toggle-arrangement");
    assert!(
        shows(&rt, QUEUE_EMPTY) && shows(&rt, LIBRARY_EMPTY),
        "{:?}",
        texts(&rt)
    );
    assert!(!has(&rt, "tab-queue"), "no tabs when stacked");
    let [_, queue_y, _, _] = rect(&rt, "queue");
    let [_, library_y, _, _] = rect(&rt, "library");
    assert!(queue_y < library_y, "the Queue sits above the Library");

    let (x, y) = rt.find("splitter-handle").expect("a splitter");
    rt.pointer_down(x, y);
    rt.pointer_move(x, y + 30.0);
    rt.frame(0.0);
    rt.pointer_up(x, y + 30.0);
    rt.frame(0.0);
    let saved = store.saved().unwrap();
    assert!(
        saved.splitter > 0.5,
        "the Queue got taller: {}",
        saved.splitter
    );
}

#[test]
fn the_window_opens_laid_out_as_it_was_left() {
    let store = MemoryLayoutStore::default();
    {
        let (mut rt, _) = window_with(store.clone());
        press(&mut rt, "toggle-arrangement");
        press(&mut rt, "toggle-queue");
    }
    let (rt, _) = window_with(store);
    assert!(
        shows(&rt, LIBRARY_EMPTY) && !shows(&rt, QUEUE_EMPTY),
        "{:?}",
        texts(&rt)
    );
}

fn key(rt: &mut Runtime<Ui>, key: rune::Key, cmd: bool) {
    rt.key(rune::KeyEvent {
        key,
        mods: rune::Mods {
            cmd,
            ..Default::default()
        },
    });
    rt.frame(0.0);
}

#[test]
fn the_keyboard_shortcuts_drive_the_player_and_the_panels() {
    let (mut rt, rx) = window_at(Duration::from_secs(10), Duration::from_secs(200));
    key(&mut rt, rune::Key::Text(" ".into()), false);
    key(&mut rt, rune::Key::Right, false);
    key(&mut rt, rune::Key::Left, false);
    key(&mut rt, rune::Key::Right, true);
    key(&mut rt, rune::Key::Left, true);
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        [
            Message::Pause,
            Message::Seek(Duration::from_secs(15)),
            Message::Seek(Duration::from_secs(5)),
            Message::Next,
            Message::Previous,
        ]
    );

    key(&mut rt, rune::Key::Command('2'), true);
    assert!(
        !has(&rt, "library") && shows(&rt, QUEUE_EMPTY),
        "Mod+2 hides the Library"
    );
    key(&mut rt, rune::Key::Command('1'), true);
    assert!(!has(&rt, "panels"), "Mod+1 hides the Queue too");
}

#[test]
fn seeking_back_from_the_first_seconds_goes_to_the_top() {
    let (mut rt, rx) = window_at(Duration::from_secs(3), Duration::from_secs(200));
    key(&mut rt, rune::Key::Left, false);
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        [Message::Seek(Duration::ZERO)]
    );
}

#[test]
fn always_on_top_is_a_saved_toggle() {
    let store = MemoryLayoutStore::default();
    let (mut rt, _) = window_with(store.clone());
    press(&mut rt, "always-on-top");
    assert!(store.saved().unwrap().always_on_top);
    press(&mut rt, "always-on-top");
    assert!(!store.saved().unwrap().always_on_top);
}

#[test]
fn the_shortcuts_work_after_a_button_was_clicked() {
    let (mut rt, rx) = window_at(Duration::from_secs(10), Duration::from_secs(200));
    press(&mut rt, "toggle-library");
    key(&mut rt, rune::Key::Text(" ".into()), false);
    key(&mut rt, rune::Key::Right, false);
    assert!(
        !has(&rt, "library"),
        "Space must not press the focused toggle again"
    );
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        [Message::Pause, Message::Seek(Duration::from_secs(15))]
    );
}

#[test]
fn the_window_opens_at_its_saved_size_or_the_mini_players() {
    use rejive::layout::Placement;
    let placed = Some(Placement {
        x: 600.0,
        y: 680.0,
        width: 400.0,
        height: 725.0,
    });
    let mini = |placement| rejive::layout::Layout {
        queue: false,
        library: false,
        placement,
        ..Default::default()
    };
    assert_eq!(ui::launch_size(&Default::default()), (340.0, 480.0));
    assert_eq!(
        ui::launch_size(&rejive::layout::Layout {
            placement: placed,
            ..Default::default()
        }),
        (400.0, 725.0)
    );
    assert_eq!(ui::launch_size(&mini(placed)), (400.0, 296.0));
    assert_eq!(ui::launch_size(&mini(None)), (340.0, 296.0));
}

#[test]
fn the_mini_player_opens_with_its_own_minimum_so_it_is_never_made_taller_first() {
    let mini = rejive::layout::Layout {
        queue: false,
        library: false,
        ..Default::default()
    };
    assert_eq!(ui::launch_min_size(&mini), (340.0, 296.0));
    assert_eq!(ui::launch_min_size(&Default::default()), (340.0, 480.0));
}

#[test]
fn the_signal_path_shows_under_the_player_but_not_in_the_mini_player() {
    let (mut rt, _) = window();
    let path = rejive_core::SignalPath {
        format: "MP3".into(),
        quality: rejive_core::Quality::Lossy { kbps: Some(320) },
        rate: 44_100,
        output_rate: 48_000,
    };
    rt.update(move |ui, _| {
        ui.signal_path_changed(Some(path));
    });
    rt.frame(0.0);
    assert!(
        shows(&rt, "MP3 320 → 48 kHz (resampled)"),
        "{:?}",
        texts(&rt)
    );

    press(&mut rt, "toggle-queue");
    press(&mut rt, "toggle-library");
    assert!(!has(&rt, "signal-path"), "the mini player keeps its size");

    press(&mut rt, "toggle-queue");
    rt.update(|ui, _| {
        ui.signal_path_changed(None);
    });
    rt.frame(0.0);
    assert!(
        !shows(&rt, "MP3 320 → 48 kHz (resampled)"),
        "nothing playing"
    );
}
