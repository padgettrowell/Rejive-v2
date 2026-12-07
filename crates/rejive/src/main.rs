//! The Rejive binary: starts the threads (see `lib.rs`) and draws the UI with Rune.
//!
//! For now the window shows the Current Track's title and a Play/Pause button.
//! `rejive some.flac` puts the file in the Queue, paused: Rejive never autoplays.

use std::path::PathBuf;

use rejive::{Commands, log};
use rejive_audio::DeviceOutput;
use rejive_core::{Message, PlayState, PlayerState, StateSink};
use rune::tok::{self, radius, space, type_};
use rune::{App, AppHandle, AppSpec, Cx, El, col, row, text};

/// The UI's own copy of the state it draws (spec §2.3).
#[derive(Default)]
struct Ui {
    player: Option<PlayerState>,
    commands: Option<Commands>,
}

/// Publishes Player states into the UI, waking it to redraw.
struct UiSink(AppHandle<Ui>);

impl StateSink for UiSink {
    fn player_changed(&mut self, state: &PlayerState) {
        let state = state.clone();
        self.0.update_if(move |ui, _| {
            let changed = ui.player.as_ref() != Some(&state);
            ui.player = Some(state);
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
        }) => (track.title.as_str(), *play_state),
        _ => ("Nothing playing", PlayState::Stopped),
    };
    let playing = play_state == PlayState::Playing;
    let button = row()
        .key("play-pause")
        .role("button")
        .label(if playing { "Pause" } else { "Play" })
        .focusable(true)
        .h(32.0)
        .px(space::S3)
        .center()
        .radius(radius::MD)
        .fill(t.control_off)
        .hover(t.hover)
        .on_press(move |ui: &mut Ui| {
            if let Some(commands) = &ui.commands {
                commands.send(if playing {
                    Message::Pause
                } else {
                    Message::Play
                });
            }
        })
        .child(
            text(if playing { "Pause" } else { "Play" })
                .font(type_::LABEL)
                .color(t.text),
        );
    col()
        .w_full()
        .h_full()
        .center()
        .gap(space::S3)
        .fill(t.bg)
        .child(text(title).font(type_::TITLE).color(t.text))
        .child(button)
}

fn main() {
    log::init();
    let paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();

    let window = App::new(AppSpec::new("Rejive", (340.0, 480.0), Ui::default, view));
    let output = match DeviceOutput::default_device() {
        Ok(output) => output,
        Err(e) => {
            log::write(&format!("no audio output: {e}"));
            std::process::exit(1);
        }
    };
    let app = rejive::start(Box::new(output), UiSink(window.handle()));
    let commands = app.commands();
    window
        .handle()
        .update(move |ui, _| ui.commands = Some(commands));
    if !paths.is_empty() {
        app.send(Message::Enqueue(paths));
    }

    window.run();
    app.quit();
}
