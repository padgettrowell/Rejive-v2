//! The window, drawn with Rune (spec §6). Built by [`app`], so tests can run
//! it headless.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rejive_audio::PlayClock;
use rejive_core::{
    EntryId, Message, PlayState, PlayerState, QueueEntry, QueueView, SignalPath, StateSink,
};
use rune::tok::{self, radius, space, type_};
use rune::{
    App, AppHandle, AppSpec, Cx, El, GrowthSpec, Key, KeyEvent, MenuItem, ScrollSpec,
    SharedWindowSpec, Titlebar, Tx, WindowHandle, col, row, text,
};
use rune_kit::{Kit, Slider, SplitPane};

use crate::Commands;
use crate::layout::{
    Arrangement, Layout, LayoutStore, Placement, fit_on_screen, restore_placement,
};

/// The window, ready to run, laid out as `store` last saved it. Connect it to
/// the core with [`Ui::connect`].
pub fn app(store: Box<dyn LayoutStore>) -> App<Ui> {
    let layout = store.load().unwrap_or_default();
    let launch = layout.clone();
    let window = WindowSlot::default();
    let slot = window.clone();
    let size = launch_size(&layout);
    let mut app = App::new(AppSpec {
        poll: Some(poll),
        on_key: Some(on_key),
        min_size: Some(launch_min_size(&layout)),
        ..AppSpec::new("Rejive", size, Ui::default, view)
    });
    // Opened where it was left, so it never shows centred first. Whether that
    // spot is still on a screen can only be checked once the window exists.
    if let Some(p) = layout.placement {
        app = app.logical_position((p.x, p.y));
    }
    let app = app
        .init(move || Ui {
            // Opening as the mini player: showing a panel returns to the full size.
            full_size: layout
                .placement
                .filter(|_| layout.is_mini())
                .map(|p| (p.width as f32, p.height as f32)),
            layout,
            store: Some(store),
            window_size: size,
            window,
            ..Ui::default()
        })
        .on_key_capture(on_key_capture)
        .on_placement(placed)
        .titlebar(Titlebar::new(TITLEBAR_HEIGHT))
        .on_window(move |handle| {
            let first = slot.0.lock().unwrap().replace(handle.clone()).is_none();
            if first {
                place_at_launch(handle, &launch);
            }
        })
        .menu_item(
            MenuItem::new("Settings…", |_: &mut Ui, tx| open_settings(tx))
                .id("settings")
                .key_equivalent(shortcut("mod+,"))
                .keys_first(),
        )
        .menu_item(
            MenuItem::new("Queue", |ui: &mut Ui, tx| {
                ui.change_panels(|l| l.queue = !l.queue, tx)
            })
            .menu("View")
            .key_equivalent(shortcut("mod+1"))
            .keys_first(),
        )
        .menu_item(
            MenuItem::new("Library", |ui: &mut Ui, tx| {
                ui.change_panels(|l| l.library = !l.library, tx)
            })
            .menu("View")
            .key_equivalent(shortcut("mod+2"))
            .keys_first(),
        );
    // macOS: closing hides the window and playback carries on; the Dock icon
    // brings it back and Cmd+Q quits. Windows: closing quits (spec §6.9).
    if cfg!(target_os = "macos") {
        app.keep_running()
    } else {
        app
    }
}

fn shortcut(chord: &str) -> rune::Shortcut {
    chord.parse().expect("a valid shortcut")
}

/// The size the window opens at: as it was left, or the mini player's height
/// at that width.
pub fn launch_size(layout: &Layout) -> (f32, f32) {
    let (width, height) = layout
        .placement
        .map_or(DEFAULT_SIZE, |p| (p.width as f32, p.height as f32));
    if layout.is_mini() {
        (width, MINI_HEIGHT)
    } else {
        (width, height)
    }
}

/// The smallest the window may be as it opens. The mini player's own size, so
/// the OS never makes it taller first (and moves it up to fit); it's pinned
/// there once the window exists.
pub fn launch_min_size(layout: &Layout) -> (f32, f32) {
    if layout.is_mini() {
        launch_size(layout)
    } else {
        MIN_SIZE
    }
}

/// Once the window exists: on top if it was, the mini player pinned to its
/// size, and centred if the spot it was left in is no longer on a screen.
fn place_at_launch(window: &WindowHandle, layout: &Layout) {
    window.set_always_on_top(layout.always_on_top);
    if layout.is_mini() {
        let mini = launch_size(layout);
        window.set_size_limits(Some(mini), Some(mini));
    }
    let screens = screens(|d| (d.position, d.size));
    if layout.placement.is_some() && restore_placement(layout.placement, &screens).is_none() {
        window.center();
    }
}

/// Every screen, in logical points: the part of each that `area` picks.
fn screens(area: impl Fn(&rune::Display) -> ((i32, i32), (u32, u32))) -> Vec<Placement> {
    rune::displays()
        .iter()
        .map(|d| {
            let ((x, y), (width, height)) = area(d);
            Placement {
                x: f64::from(x) / d.scale,
                y: f64::from(y) / d.scale,
                width: f64::from(width) / d.scale,
                height: f64::from(height) / d.scale,
            }
        })
        .collect()
}

/// Open the Settings window, or bring it forward (spec §6.6).
fn open_settings(tx: &mut Tx) {
    tx.open_shared_window(
        SharedWindowSpec::new("settings", "Settings", (480.0, 420.0), settings_view).keep_running(),
    );
}

/// The Settings window's frame; each section is filled in by its own slice.
fn settings_view(_: &Ui, cx: &mut Cx<Ui>) -> El {
    let t = tok::theme(cx.system_dark());
    let section = |title: &'static str, note: &'static str| {
        col()
            .gap(space::S1)
            .child(text(title).font(type_::TITLE).color(t.text))
            .child(text(note).font(type_::LABEL).color(t.text_secondary))
    };
    col()
        .key("settings")
        .w_full()
        .h_full()
        .gap(space::S6)
        .padding(space::S6)
        .pt(TITLEBAR_HEIGHT)
        .fill(t.bg)
        .child(section(
            "Library folders",
            "Add the folders that hold your music.",
        ))
        .child(section(
            "Playback",
            "Bit-perfect mode and the output device.",
        ))
        .child(section("Appearance", "The accent colour."))
}

/// The main window, once it exists, for what only its handle can change.
#[derive(Clone, Default)]
struct WindowSlot(Arc<Mutex<Option<WindowHandle>>>);

/// The window moved or resized: remember where, for the next launch.
fn placed(ui: &mut Ui, placement: rune::WindowPlacement, _: &mut Tx) -> bool {
    let (x, y) = placement.logical_position();
    let (width, height) = placement.logical_content_size();
    ui.window_size = (width, height);
    ui.change_layout(|l| {
        l.moved_to(Placement {
            x,
            y,
            width: f64::from(width),
            height: f64::from(height),
        })
    });
    false
}

/// How far ← and → seek.
const SEEK_STEP: Duration = Duration::from_secs(5);

/// The window's shortcuts (spec §6.7).
/// Space and the Mod shortcuts belong to the window wherever focus is: a
/// clicked button keeps focus, and would otherwise take Space as a press.
/// A text field keeps its own typing keys.
fn on_key_capture(ui: &mut Ui, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if tx.text_focused() {
        return false;
    }
    match (&ev.key, ev.mods.primary()) {
        (Key::Text(t), false) if t == " " => {
            ui.send(if ui.playing() {
                Message::Pause
            } else {
                Message::Play
            });
        }
        (Key::Right, true) => ui.send(Message::Next),
        (Key::Left, true) => ui.send(Message::Previous),
        (Key::Command('1'), true) => ui.change_panels(|l| l.queue = !l.queue, tx),
        (Key::Command('2'), true) => ui.change_panels(|l| l.library = !l.library, tx),
        (Key::Command(','), true) => open_settings(tx),
        (Key::Command('a'), true) => ui.selected = ui.queue_ids(),
        (Key::Delete, false) => return ui.remove_selected(),
        (Key::Backspace, false) if cfg!(target_os = "macos") => return ui.remove_selected(),
        _ => return false,
    }
    true
}

/// Plain arrows seek, unless a focused control (a slider) uses them itself.
fn on_key(ui: &mut Ui, ev: &KeyEvent, _: &mut Tx) -> bool {
    let elapsed = ui.clock.as_ref().map_or(Duration::ZERO, |c| c.elapsed());
    match (&ev.key, ev.mods.primary()) {
        (Key::Right, false) => ui.send(Message::Seek(elapsed + SEEK_STEP)),
        (Key::Left, false) => ui.send(Message::Seek(elapsed.saturating_sub(SEEK_STEP))),
        // Enter on a selected Queue row plays it.
        (Key::Enter, false) => {
            let Some(id) = ui
                .queue_ids()
                .into_iter()
                .find(|id| ui.selected.contains(id))
            else {
                return false;
            };
            ui.send(Message::PlayEntry(id));
        }
        _ => return false,
    }
    true
}

/// A Queue row being dragged: which, and the gap between rows it would drop
/// into (0 is above the first row), once it has moved far enough to count.
#[derive(Clone, Copy, Debug)]
struct RowDrag {
    from: EntryId,
    gap: Option<usize>,
}

/// How far a row moves before it counts as dragged, not clicked.
const DRAG_START: f32 = 4.0;

/// The panel showing when they're tabbed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    /// Rejive always opens on the Queue (spec §5.5).
    #[default]
    Queue,
    Library,
}

/// The UI's own copy of the state it draws (spec §2.3).
#[derive(Default)]
pub struct Ui {
    player: Option<PlayerState>,
    queue: Option<QueueView>,
    /// The selected Queue entries, in no particular order. Entries, not rows,
    /// so the selection follows its Tracks as the Queue changes.
    selected: Vec<EntryId>,
    /// Where a Shift-click runs from.
    anchor: Option<EntryId>,
    /// A Queue row being dragged to a new place.
    drag: Option<RowDrag>,
    commands: Option<Commands>,
    clock: Option<PlayClock>,
    /// The clock's last reading, in whole seconds as drawn.
    elapsed_secs: u64,
    total_secs: Option<u64>,
    /// Where the seek bar is being dragged to, in seconds, until it's let go.
    seek_drag: Option<f32>,
    layout: Layout,
    store: Option<Box<dyn LayoutStore>>,
    tab: Tab,
    /// The window's size before it became the mini player.
    full_size: Option<(f32, f32)>,
    /// The window's size, as last placed.
    window_size: (f32, f32),
    window: WindowSlot,
    /// How the Track being heard reaches the device; `None` when nothing is.
    signal_path: Option<SignalPath>,
}

impl Ui {
    /// Hand the UI its way to the core and the play clock.
    pub fn connect(&mut self, commands: Commands, clock: Option<PlayClock>) {
        self.commands = Some(commands);
        self.clock = clock;
    }

    /// Read the play position from `clock`.
    pub fn set_clock(&mut self, clock: PlayClock) {
        self.clock = Some(clock);
    }

    /// Take a new Player state; returns whether anything shown changed.
    pub fn player_changed(&mut self, state: PlayerState) -> bool {
        let changed = self.player.as_ref() != Some(&state);
        self.player = Some(state);
        changed
    }

    /// Take a new Signal path; returns whether it changed.
    pub fn signal_path_changed(&mut self, path: Option<SignalPath>) -> bool {
        let changed = self.signal_path != path;
        self.signal_path = path;
        changed
    }

    /// Take a new Queue; returns whether it changed.
    pub fn queue_changed(&mut self, queue: QueueView) -> bool {
        let changed = self.queue.as_ref().map(|q| q.version) != Some(queue.version);
        let present = |id: &EntryId| queue.entries.iter().any(|e| e.id == *id);
        self.selected.retain(present);
        self.anchor = self.anchor.filter(present);
        self.queue = Some(queue);
        changed
    }

    /// The Queue's entry ids, in order.
    fn queue_ids(&self) -> Vec<EntryId> {
        self.queue
            .as_ref()
            .map_or(Vec::new(), |q| q.entries.iter().map(|e| e.id).collect())
    }

    /// A click on a row: select it alone, extend to it with Shift, or toggle
    /// it with Cmd/Ctrl (spec §6.3).
    fn click_row(&mut self, id: EntryId, mods: rune::Mods) {
        if mods.shift {
            let ids = self.queue_ids();
            let at = |x: EntryId| ids.iter().position(|&e| e == x);
            let from = self.anchor.and_then(at).or(at(id));
            if let (Some(a), Some(b)) = (from, at(id)) {
                self.selected = ids[a.min(b)..=a.max(b)].to_vec();
            }
            return;
        }
        if mods.primary() {
            if let Some(i) = self.selected.iter().position(|&e| e == id) {
                self.selected.remove(i);
            } else {
                self.selected.push(id);
            }
        } else {
            self.selected = vec![id];
        }
        self.anchor = Some(id);
    }

    /// Drag the row for `id` (spec §6.3): a selected row takes the whole
    /// selection with it, in Queue order. The drop goes in as a Move.
    fn drag_row(&mut self, id: EntryId, d: &rune::Drag) {
        let ids = self.queue_ids();
        match d.phase {
            rune::Phase::Down => {
                self.drag = Some(RowDrag {
                    from: id,
                    gap: None,
                })
            }
            rune::Phase::Move => {
                let (Some(drag), Some(from)) =
                    (self.drag.as_mut(), ids.iter().position(|&e| e == id))
                else {
                    return;
                };
                drag.gap = (d.dy.abs() >= DRAG_START).then(|| {
                    // Where the pointer is, in rows from the top of the Queue.
                    let at = from as f32 + (d.start_y + d.dy) / ROW_HEIGHT;
                    (at.round().max(0.0) as usize).min(ids.len())
                });
            }
            rune::Phase::Up => {
                let Some(RowDrag {
                    from,
                    gap: Some(gap),
                }) = self.drag.take()
                else {
                    return;
                };
                if d.cancelled() || from != id {
                    return;
                }
                let moving: Vec<EntryId> = if self.is_selected(id) {
                    ids.iter()
                        .copied()
                        .filter(|e| self.is_selected(*e))
                        .collect()
                } else {
                    vec![id]
                };
                self.selected = moving.clone();
                self.send(Message::Move {
                    entries: moving,
                    before: ids.get(gap).copied(),
                });
            }
        }
    }

    /// The gap a dragged row would drop into, if one is being dragged.
    fn drop_gap(&self) -> Option<usize> {
        self.drag.and_then(|d| d.gap)
    }

    fn is_selected(&self, id: EntryId) -> bool {
        self.selected.contains(&id)
    }

    /// Remove the selected Tracks from the Queue; returns whether any were.
    fn remove_selected(&mut self) -> bool {
        let ids: Vec<EntryId> = self
            .queue_ids()
            .into_iter()
            .filter(|id| self.selected.contains(id))
            .collect();
        if ids.is_empty() {
            return false;
        }
        self.selected.clear();
        self.send(Message::Remove(ids));
        true
    }

    /// The Queue entry at row `i`.
    fn queue_entry(&self, i: usize) -> &QueueEntry {
        &self
            .queue
            .as_ref()
            .expect("rows only while there's a Queue")
            .entries[i]
    }

    /// Files or folders dropped on the window: read and appended to the Queue,
    /// with the Queue tab brought to the front.
    fn drop_music(&mut self, paths: &[PathBuf], tx: &mut Tx) {
        if let Some(commands) = &self.commands {
            commands.import(paths.to_vec());
        }
        if !self.layout.queue {
            self.change_panels(|l| l.queue = true, tx);
        }
        self.tab = Tab::Queue;
    }

    /// Show the Library: its panel if hidden, and its tab.
    fn show_library(&mut self, tx: &mut Tx) {
        if !self.layout.library {
            self.change_panels(|l| l.library = true, tx);
        }
        self.tab = Tab::Library;
    }

    fn playing(&self) -> bool {
        self.player
            .as_ref()
            .is_some_and(|p| p.play_state == PlayState::Playing)
    }

    /// Show or hide panels, or rearrange them. Hiding the last panel shrinks
    /// the window to the mini player; showing one again gives the size back.
    fn change_panels(&mut self, change: fn(&mut Layout), tx: &mut Tx) {
        let size = self.window_size;
        let was_mini = self.layout.is_mini();
        self.change_layout(change);
        match (was_mini, self.layout.is_mini()) {
            (false, true) => {
                self.full_size = Some(size);
                // Pinning both limits stops the mini player being resized.
                let mini = (size.0, MINI_HEIGHT);
                tx.set_window_size_limits(Some(mini), Some(mini));
                tx.resize_window(mini);
            }
            (true, false) => {
                let full = self.full_size.take().unwrap_or(DEFAULT_SIZE);
                tx.set_window_size_limits(Some(MIN_SIZE), None);
                // Growing from the mini player docked low on the screen. macOS
                // keeps the bottom edge as a window grows, so it grows upward
                // and stays on screen by itself. Windows keeps the top edge, so
                // the window moves up first to keep it all on screen.
                if cfg!(windows)
                    && let Some(at) = self.layout.placement
                {
                    let grown = Placement {
                        width: f64::from(full.0),
                        height: f64::from(full.1),
                        ..at
                    };
                    let fitted = fit_on_screen(grown, &screens(|d| d.work_area()));
                    if fitted.y != at.y
                        && let Some(window) = self.window.0.lock().unwrap().as_ref()
                    {
                        window.set_logical_position((fitted.x, fitted.y));
                    }
                }
                tx.resize_window(full);
            }
            _ => {}
        }
    }

    fn toggle_always_on_top(&mut self) {
        self.change_layout(|l| l.always_on_top = !l.always_on_top);
        if let Some(window) = self.window.0.lock().unwrap().as_ref() {
            window.set_always_on_top(self.layout.always_on_top);
        }
    }

    /// Change the layout and save it.
    fn change_layout(&mut self, change: impl FnOnce(&mut Layout)) {
        change(&mut self.layout);
        if let Some(store) = self.store.as_mut() {
            store.save(&self.layout);
        }
    }

    fn send(&self, message: Message) {
        if let Some(commands) = &self.commands {
            commands.send(message);
        }
    }
}

/// How often the time is re-read while playing (spec §2.3).
const CLOCK_POLL: Duration = Duration::from_millis(100);

/// Read the play clock; while playing, ask to be woken again shortly. Paused,
/// the UI isn't woken at all.
fn poll(ui: &mut Ui, _: f64, tx: &mut Tx) -> bool {
    let Some(clock) = &ui.clock else {
        return false;
    };
    let elapsed = clock.elapsed().as_secs();
    let total = clock.total().map(|t| t.as_secs_f64().round() as u64);
    let changed = (elapsed, total) != (ui.elapsed_secs, ui.total_secs);
    ui.elapsed_secs = elapsed;
    ui.total_secs = total;
    if ui.playing() {
        tx.wake_after(CLOCK_POLL);
    }
    changed
}

fn clock_text(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// The window's title: the Current Track, then " — Rejive" (spec §6.1).
pub fn window_title(state: &PlayerState) -> String {
    match &state.current {
        Some(track) => format!("{} — Rejive", track.title),
        None => "Rejive".to_string(),
    }
}

/// Publishes Player states into the UI, waking it to redraw.
pub struct UiSink(pub AppHandle<Ui>);

impl StateSink for UiSink {
    fn player_changed(&mut self, state: &PlayerState) {
        let state = state.clone();
        self.0.update_if(move |ui, tx| {
            // Start the clock polling, or catch the time up after a change.
            tx.request_poll();
            tx.set_title(window_title(&state));
            ui.player_changed(state)
        });
    }

    fn queue_changed(&mut self, queue: &QueueView) {
        let queue = queue.clone();
        self.0.update_if(move |ui, _| ui.queue_changed(queue));
    }

    fn signal_path_changed(&mut self, path: Option<&SignalPath>) {
        let path = path.cloned();
        self.0.update_if(move |ui, _| ui.signal_path_changed(path));
    }
}

fn view(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let dark = cx.system_dark();
    let insets = cx.chrome_insets();
    let look = Look {
        t: tok::theme(dark),
        kit: Kit::neutral(dark),
        accent: cx.accent(),
        width: cx.window_size().0,
    };
    col()
        .key("window")
        .w_full()
        .h_full()
        .fill(look.t.bg)
        // Music dropped anywhere joins the Queue, which comes to the front
        // (spec §6.5).
        .on_drop_files(|ui: &mut Ui, paths: &[PathBuf], tx| ui.drop_music(paths, tx))
        .child(titlebar(ui, &look, insets))
        .child(player(ui, &look))
        // The mini player is the Player alone, at its fixed size.
        .children((ui.layout.queue || ui.layout.library).then(|| signal_path(ui, &look)))
        .children((ui.layout.queue || ui.layout.library).then(|| panels(ui, &look)))
}

/// The Signal path line under the Player (spec §3.4, §6.1). Empty while
/// nothing is playing, so the panels below don't move.
fn signal_path(ui: &Ui, look: &Look) -> El {
    let line = ui.signal_path.as_ref().map(ToString::to_string);
    row()
        .key("signal-path")
        .w_full()
        .h(SIGNAL_PATH_HEIGHT)
        .px(space::S3)
        .center_y()
        .children(line.map(|line| {
            text(line)
                .font(type_::LABEL)
                .color(look.t.text_secondary)
                .truncate()
        }))
}

/// The Signal path line's height.
const SIGNAL_PATH_HEIGHT: f32 = 20.0;

/// The band at the top: a drag area, with the panel toggles on the right
/// (spec §6.2).
fn titlebar(ui: &Ui, look: &Look, insets: rune::ChromeInsets) -> El {
    let layout = &ui.layout;
    let toggle = |key: &'static str, label: &'static str, on: bool, change: fn(&mut Layout)| {
        look.toggle(key, label, on)
            .on_press_tx(move |ui: &mut Ui, tx| ui.change_panels(change, tx))
    };
    row()
        .key("titlebar")
        .w_full()
        .h(TITLEBAR_HEIGHT)
        .px(space::S2)
        .gap(space::S1)
        .pl(space::S2 + insets.leading)
        .pr(space::S2 + insets.trailing)
        .window_drag()
        .child(rune::el().grow(1.0))
        .child(toggle("toggle-queue", "Queue", layout.queue, |l| {
            l.queue = !l.queue
        }))
        .child(toggle("toggle-library", "Library", layout.library, |l| {
            l.library = !l.library
        }))
        .child(toggle(
            "toggle-arrangement",
            "Stacked",
            layout.arrangement == Arrangement::Stacked,
            |l| {
                l.arrangement = match l.arrangement {
                    Arrangement::Tabbed => Arrangement::Stacked,
                    Arrangement::Stacked => Arrangement::Tabbed,
                }
            },
        ))
        // macOS has Rejive › Settings… in its menu bar; Windows gets a gear.
        .children(cfg!(not(target_os = "macos")).then(|| {
            look.toggle("settings-gear", "⚙", false)
                .label("Settings")
                .on_press_tx(|_: &mut Ui, tx| open_settings(tx))
        }))
}

/// The least a stacked panel shrinks to.
const PANEL_MIN_HEIGHT: f32 = 80.0;
/// The titlebar band's height.
const TITLEBAR_HEIGHT: f32 = 36.0;
/// The Player's height: fixed, so the mini player can be sized to it.
const PLAYER_HEIGHT: f32 = 260.0;
const COVER_SIZE: f32 = 64.0;
const VOLUME_WIDTH: f32 = 72.0;
/// The mini player: the titlebar band and the Player, nothing more.
const MINI_HEIGHT: f32 = TITLEBAR_HEIGHT + PLAYER_HEIGHT;
const DEFAULT_SIZE: (f32, f32) = (340.0, 480.0);
/// The smallest the window resizes to with a panel showing (spec §6.1).
const MIN_SIZE: (f32, f32) = (340.0, 480.0);

/// The Queue and Library panels, as the layout arranges them (spec §6.1).
fn panels(ui: &Ui, look: &Look) -> El {
    let t = &look.t;
    let tab = |key: &'static str, label: &'static str, which: Tab| {
        row()
            .key(key)
            .role("tab")
            .label(label)
            .focusable(true)
            .h(28.0)
            .px(space::S3)
            .center()
            .radius(radius::SM)
            .fill(if ui.tab == which { t.control_off } else { t.bg })
            .hover(t.hover)
            .on_press(move |ui: &mut Ui| ui.tab = which)
            .child(text(label).font(type_::LABEL).color(t.text))
    };
    let layout = &ui.layout;
    let panels = col().key("panels").w_full().grow(1.0);
    match (layout.queue, layout.library) {
        (true, false) => panels.child(queue_panel(ui, look)),
        (false, true) => panels.child(library_panel(look)),
        _ if layout.arrangement == Arrangement::Stacked => panels.child(
            SplitPane::vertical(layout.splitter, queue_panel(ui, look), library_panel(look))
                .key("splitter")
                .min_sizes(PANEL_MIN_HEIGHT, PANEL_MIN_HEIGHT)
                .on_change(|ui: &mut Ui, ratio: f32| ui.change_layout(|l| l.splitter = ratio))
                .build(&look.kit),
        ),
        _ => {
            let shown = match ui.tab {
                Tab::Queue => queue_panel(ui, look),
                Tab::Library => library_panel(look),
            };
            panels
                .child(
                    row()
                        .gap(space::S1)
                        .px(space::S3)
                        .child(tab("tab-queue", "Queue", Tab::Queue))
                        .child(tab("tab-library", "Library", Tab::Library)),
                )
                .child(shown)
        }
    }
}

/// The Queue panel (spec §6.3): one line per Track, or how to fill it.
fn queue_panel(ui: &Ui, look: &Look) -> El {
    let entries = ui.queue.as_ref().map_or(0, |q| q.entries.len());
    if entries == 0 {
        return col()
            .key("queue")
            .w_full()
            .grow(1.0)
            .center()
            .gap(space::S3)
            .child(
                text("Drop music here, or find it in the Library")
                    .font(type_::LABEL)
                    .color(look.t.text_secondary),
            )
            .child(
                look.toggle("open-library", "Open Library", false)
                    .h(32.0)
                    .px(space::S3)
                    .radius(radius::MD)
                    .on_press_tx(|ui: &mut Ui, tx| ui.show_library(tx)),
            );
    }
    let version = ui.queue.as_ref().map_or(0, |q| q.version);
    let (t, accent) = (look.t, look.accent);
    col()
        .key("queue")
        .w_full()
        .grow(1.0)
        .scroll(ScrollSpec::default())
        .child(
            col()
                .key("queue-rows")
                .w_full()
                .growth(GrowthSpec::default())
                .virtual_rows(
                    entries,
                    ROW_HEIGHT,
                    |ui: &Ui, i| row_key(ui.queue_entry(i).id).into(),
                    move |ui: &Ui, i| queue_row(ui, i, &t, accent),
                )
                .virtual_rows_version(version),
        )
}

/// A Queue row's height.
const ROW_HEIGHT: f32 = 22.0;

fn row_key(id: EntryId) -> String {
    format!("queue-row-{}", id.0)
}

/// One Queue row: the title, the artist in muted text, and the time, or
/// "Missing" (spec §6.3). The Current Track is marked with the accent.
fn queue_row(ui: &Ui, i: usize, t: &tok::Theme, accent: rune::Color) -> El {
    let entry = ui.queue_entry(i);
    let last = ui.queue.as_ref().map_or(0, |q| q.entries.len()) - 1;
    // A dragged row shows where it would land: a line above this row, or
    // below the last.
    let line = match ui.drop_gap() {
        Some(g) if g == i => [2.0, 0.0, 0.0, 0.0],
        Some(g) if g == i + 1 && i == last => [0.0, 0.0, 2.0, 0.0],
        _ => [0.0; 4],
    };
    let current = ui
        .player
        .as_ref()
        .and_then(|p| p.current.as_ref())
        .is_some_and(|c| c.id == entry.id);
    let time = if entry.missing {
        "Missing".to_owned()
    } else {
        entry
            .duration
            .map_or(String::new(), |d| clock_text(d.as_secs()))
    };
    let id = entry.id;
    row()
        .key(row_key(id))
        .role("row")
        .label(entry.title.clone())
        .w_full()
        .h(ROW_HEIGHT)
        .center_y()
        .px(space::S3)
        .gap(space::S2)
        .fill(if ui.is_selected(id) {
            t.control_off
        } else {
            rune::Color::TRANSPARENT
        })
        .hover(t.hover)
        .on_press_tx(move |ui: &mut Ui, tx| ui.click_row(id, tx.mods()))
        .on_double_press(move |ui: &mut Ui| ui.send(Message::PlayEntry(id)))
        .on_drag(move |ui: &mut Ui, d: &mut rune::Drag, _| ui.drag_row(id, d))
        .border_sides(line, accent)
        .child(
            rune::el()
                .size(3.0, 14.0)
                .radius(radius::SM)
                .fill(if current {
                    accent
                } else {
                    rune::Color::TRANSPARENT
                }),
        )
        .child(
            text(entry.title.clone())
                .font(type_::LABEL)
                .color(if current { accent } else { t.text })
                .truncate(),
        )
        .child(
            text(entry.artist.clone())
                .font(type_::LABEL)
                .color(t.text_secondary)
                .truncate()
                .grow(1.0),
        )
        .child(text(time).font(type_::LABEL).color(t.text_secondary))
}

/// The Library panel; browsing comes with the Library slices (spec §6.4).
fn library_panel(look: &Look) -> El {
    col().key("library").w_full().grow(1.0).center().child(
        text("Add a Library folder")
            .font(type_::LABEL)
            .color(look.t.text_secondary),
    )
}

/// What the view draws with: the theme, the kit, the accent and the width.
struct Look {
    t: tok::Theme,
    kit: Kit,
    accent: rune::Color,
    width: f32,
}

impl Look {
    /// A small toggle for the titlebar band, with no action of its own yet.
    fn toggle(&self, key: &'static str, label: &'static str, on: bool) -> El {
        let t = &self.t;
        row()
            .key(key)
            .role("button")
            .label(label)
            .focusable(true)
            .no_window_drag()
            .h(24.0)
            .px(space::S2)
            .center()
            .radius(radius::SM)
            .fill(if on { self.accent } else { t.control_off })
            .hover(t.hover)
            .child(text(label).font(type_::LABEL).color(t.text))
    }

    /// A text button; `on` marks a toggle that's switched on.
    fn button(&self, key: &'static str, label: &'static str, on: bool, message: Message) -> El {
        let t = &self.t;
        row()
            .key(key)
            .role("button")
            .label(label)
            .focusable(true)
            .h(32.0)
            .px(space::S3)
            .center()
            .radius(radius::MD)
            .fill(if on { self.accent } else { t.control_off })
            .hover(t.hover)
            .on_press(move |ui: &mut Ui| ui.send(message.clone()))
            .child(text(label).font(type_::LABEL).color(t.text))
    }
}

/// The Player: what's playing, where it is, and the transport (spec §6.1).
fn player(ui: &Ui, look: &Look) -> El {
    let t = &look.t;
    let state = ui.player.as_ref();
    let title = state
        .and_then(|p| p.current.as_ref())
        .map_or("Nothing playing", |track| track.title.as_str());
    let random = state.is_some_and(|p| p.random);
    let play_pause = if ui.playing() {
        look.button("play-pause", "Pause", false, Message::Pause)
    } else {
        look.button("play-pause", "Play", false, Message::Play)
    };
    let time = match ui.total_secs {
        Some(total) => format!("{} / {}", clock_text(ui.elapsed_secs), clock_text(total)),
        None => clock_text(ui.elapsed_secs),
    };
    let total = ui.total_secs.unwrap_or(0) as f32;
    let seek = Slider::new("seek", ui.seek_drag.unwrap_or(ui.elapsed_secs as f32))
        .range(0.0..=total.max(1.0))
        .label("Seek")
        .hide_label()
        .width(look.width - space::S6)
        .on_change(|ui: &mut Ui, secs: f32, done: bool| {
            if done {
                ui.seek_drag = None;
                ui.send(Message::Seek(Duration::from_secs_f32(secs.max(0.0))));
            } else {
                ui.seek_drag = Some(secs);
            }
        })
        .build(&look.kit);
    let volume = Slider::new("volume", state.map_or(1.0, |p| p.volume))
        .range(0.0..=1.0)
        .step(0.05)
        .label("Volume")
        .hide_label()
        .width(VOLUME_WIDTH)
        .on_change(|ui: &mut Ui, v: f32, _| ui.send(Message::SetVolume(v)))
        .build(&look.kit);
    col()
        .key("player")
        .w_full()
        .h(PLAYER_HEIGHT)
        .center()
        .gap(space::S3)
        .px(space::S3)
        .child(
            row()
                .w_full()
                .gap(space::S3)
                .child(
                    // Cover art comes with the Library slices (spec §4.6).
                    rune::el()
                        .key("cover-art")
                        .size(COVER_SIZE, COVER_SIZE)
                        .radius(radius::MD)
                        .fill(t.control_off),
                )
                .child(text(title).font(type_::TITLE).color(t.text).truncate()),
        )
        .child(seek)
        .child(text(time).font(type_::LABEL).color(t.text))
        .child(
            row()
                .gap(space::S2)
                .child(look.button("previous", "Previous", false, Message::Previous))
                .child(play_pause)
                .child(look.button("next", "Next", false, Message::Next))
                .child(volume),
        )
        .child(
            row()
                .gap(space::S2)
                .child(look.button("shuffle", "Shuffle", false, Message::Shuffle))
                .child(look.button("random", "Random", random, Message::SetRandom(!random)))
                .child(
                    look.toggle("always-on-top", "On top", ui.layout.always_on_top)
                        .h(32.0)
                        .px(space::S3)
                        .radius(radius::MD)
                        .on_press(|ui: &mut Ui| ui.toggle_always_on_top()),
                ),
        )
}
