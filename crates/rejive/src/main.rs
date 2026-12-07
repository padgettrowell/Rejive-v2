//! The Rejive binary: starts the threads (see `lib.rs`) and draws the UI with Rune.
//!
//! For now the window shows the Current Track's title, its elapsed and total
//! time, and Previous, Play/Pause and Next buttons.
//! `rejive some.flac` puts the file in the Queue, paused: Rejive never autoplays.

use std::path::PathBuf;
use std::time::Duration;

use rejive::{Commands, log};
use rejive_audio::{DeviceOutput, PlayClock};
use rejive_core::{Message, PlayState, PlayerState, StateSink};
use rune::tok::{self, radius, space, type_};
use rune::{App, AppHandle, AppSpec, Cx, El, Tx, col, row, text};

/// The UI's own copy of the state it draws (spec §2.3).
#[derive(Default)]
struct Ui {
    player: Option<PlayerState>,
    commands: Option<Commands>,
    clock: Option<PlayClock>,
    /// The clock's last reading, in whole seconds as drawn.
    elapsed_secs: u64,
    total_secs: Option<u64>,
}

impl Ui {
    fn playing(&self) -> bool {
        self.player
            .as_ref()
            .is_some_and(|p| p.play_state == PlayState::Playing)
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

/// Publishes Player states into the UI, waking it to redraw.
struct UiSink(AppHandle<Ui>);

impl StateSink for UiSink {
    fn player_changed(&mut self, state: &PlayerState) {
        let state = state.clone();
        self.0.update_if(move |ui, tx| {
            let changed = ui.player.as_ref() != Some(&state);
            ui.player = Some(state);
            // Start the clock polling, or catch the time up after a change.
            tx.request_poll();
            changed
        });
    }
}

fn view(ui: &Ui, _: &mut Cx<Ui>) -> El {
    let t = tok::theme(true);
    let (title, play_state) = match &ui.player {
        Some(PlayerState {
            current: Some(track),
            play_state,
            ..
        }) => (track.title.as_str(), *play_state),
        _ => ("Nothing playing", PlayState::Stopped),
    };
    let playing = play_state == PlayState::Playing;
    let button = |key: &'static str, label: &'static str, message: fn() -> Message| {
        row()
            .key(key)
            .role("button")
            .label(label)
            .focusable(true)
            .h(32.0)
            .px(space::S3)
            .center()
            .radius(radius::MD)
            .fill(t.control_off)
            .hover(t.hover)
            .on_press(move |ui: &mut Ui| ui.send(message()))
            .child(text(label).font(type_::LABEL).color(t.text))
    };
    let play_pause = if playing {
        button("play-pause", "Pause", || Message::Pause)
    } else {
        button("play-pause", "Play", || Message::Play)
    };
    let time = match ui.total_secs {
        Some(total) => format!("{} / {}", clock_text(ui.elapsed_secs), clock_text(total)),
        None => clock_text(ui.elapsed_secs),
    };
    col()
        .w_full()
        .h_full()
        .center()
        .gap(space::S3)
        .fill(t.bg)
        .child(text(title).font(type_::TITLE).color(t.text))
        .child(text(time).font(type_::LABEL).color(t.text))
        .child(
            row()
                .gap(space::S2)
                .child(button("previous", "Previous", || Message::Previous))
                .child(play_pause)
                .child(button("next", "Next", || Message::Next)),
        )
}

fn main() {
    log::init();
    let paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();

    let window = App::new(AppSpec {
        poll: Some(poll),
        ..AppSpec::new("Rejive", (340.0, 480.0), Ui::default, view)
    });
    let output = match DeviceOutput::default_device() {
        Ok(output) => output,
        Err(e) => {
            log::write(&format!("no audio output: {e}"));
            std::process::exit(1);
        }
    };
    let app = rejive::start(Box::new(output), UiSink(window.handle()));
    let commands = app.commands();
    let clock = app.clock();
    window.handle().update(move |ui, _| {
        ui.commands = Some(commands);
        ui.clock = Some(clock);
    });
    if !paths.is_empty() {
        app.send(Message::Enqueue(paths));
    }

    window.run();
    app.quit();
}
