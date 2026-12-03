//! Throwaway Platform-integration spike for Rejive v2 (issue #15).
//!
//! A bare Rune window with a fake player (three Tracks, no audio) wired to the OS media session
//! through a `MediaSession` seam over souvlaki. Checks that media keys reach the app, and what
//! Control Center (macOS) or the media flyout (Windows) shows for an unpackaged binary.
//!
//! Windows launch flags (they change how the shell names the app):
//!   (none)        no AppUserModelID: the baseline
//!   --aumid       set an explicit AppUserModelID only
//!   --registry    --aumid plus HKCU\Software\Classes\AppUserModelId\<id> (name + icon)
//!   --shortcut    --aumid plus a Start-menu shortcut carrying the id
//!   --cleanup     remove the registry key and the shortcut, then exit
//!
//! Not the start of the app: nothing here is meant to survive.

mod session;
#[cfg(windows)]
mod identity;

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use rune::tok::{self, radius, space, type_};
use rune::{App, AppSpec, Cursor, Cx, El, Tx, col, el, row, text};
use session::{Command, MediaSession, NowPlaying};

struct Track {
    title: &'static str,
    artist: &'static str,
    album: &'static str,
    secs: u64,
    cover: &'static str,
}

const TRACKS: [Track; 3] = [
    Track { title: "Red Spike Track", artist: "The Spikers", album: "Platform Tests", secs: 185, cover: "cover1.png" },
    Track { title: "Green Spike Track", artist: "The Spikers", album: "Platform Tests", secs: 242, cover: "cover2.png" },
    Track { title: "Blue Spike Track", artist: "Another Artist", album: "Second Album", secs: 131, cover: "cover3.png" },
];

const COVERS: [(&str, &[u8]); 5] = [
    ("cover1.png", include_bytes!("../assets/cover1.png")),
    ("cover2.png", include_bytes!("../assets/cover2.png")),
    ("cover3.png", include_bytes!("../assets/cover3.png")),
    ("icon.png", include_bytes!("../assets/icon.png")),
    ("icon.ico", include_bytes!("../assets/icon.ico")),
];

static ASSETS: OnceLock<PathBuf> = OnceLock::new();
static MODE: OnceLock<Vec<String>> = OnceLock::new();

thread_local! {
    static SESSION: RefCell<Option<MediaSession>> = const { RefCell::new(None) };
}

struct State {
    current: usize,
    playing: bool,
    /// Position when playback last started or paused.
    base: Duration,
    since: Option<Instant>,
    log: Vec<String>,
    events: u32,
    session: String,
    start: Instant,
    _tick: u64,
}

impl State {
    fn position(&self) -> Duration {
        let p = self.base + self.since.map_or(Duration::ZERO, |t| t.elapsed());
        p.min(Duration::from_secs(TRACKS[self.current].secs))
    }
}

fn init() -> State {
    State {
        current: 0,
        playing: false,
        base: Duration::ZERO,
        since: None,
        log: Vec::new(),
        events: 0,
        session: "not created yet".into(),
        start: Instant::now(),
        _tick: 0,
    }
}

fn cover_path(t: &Track) -> Option<PathBuf> {
    ASSETS.get().map(|d| d.join(t.cover))
}

/// Push the whole now-playing state to the OS.
fn sync(s: &mut State, track_changed: bool) {
    let pos = s.position();
    let playing = s.playing;
    let t = &TRACKS[s.current];
    let result = SESSION.with(|cell| {
        let mut cell = cell.borrow_mut();
        let Some(session) = cell.as_mut() else { return Err("no session".to_string()) };
        if track_changed {
            let cover = cover_path(t);
            session.set_track(&NowPlaying { title: t.title, artist: t.artist, album: t.album, duration: Duration::from_secs(t.secs), cover: cover.as_deref() })?;
        }
        session.set_state(playing, pos)
    });
    if let Err(e) = result {
        s.log.insert(0, format!("sync error: {e}"));
    }
}

fn apply(s: &mut State, cmd: Command, from: &str) {
    s.events += 1;
    let at = s.start.elapsed().as_secs_f64();
    s.log.insert(0, format!("#{:<3} {at:>8.3}s  {from:<6} {cmd:?}", s.events));
    s.log.truncate(40);
    let mut changed = false;
    match cmd {
        Command::Play => set_playing(s, true),
        Command::Pause | Command::Stop => set_playing(s, false),
        Command::Toggle => set_playing(s, !s.playing),
        Command::Next => {
            s.current = (s.current + 1) % TRACKS.len();
            changed = true;
        }
        Command::Previous => {
            s.current = (s.current + TRACKS.len() - 1) % TRACKS.len();
            changed = true;
        }
        Command::Other(_) => {}
    }
    if changed {
        s.base = Duration::ZERO;
        s.since = s.playing.then(Instant::now);
    }
    sync(s, changed);
}

fn set_playing(s: &mut State, on: bool) {
    if on == s.playing {
        return;
    }
    s.base = s.position();
    s.playing = on;
    s.since = on.then(Instant::now);
}

fn button(key: &'static str, label: &str, dark: bool, on_press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let t = tok::theme(dark);
    el().key(key).role("button").label(label.to_string()).focusable(true).cursor(Cursor::Pointer)
        .px(space::S3).py(space::S2).radius(radius::MD)
        .fill(t.card).border(1.0, t.card_border)
        .child(text(label.to_string()).font(type_::LABEL).color(t.text))
        .on_press_tx(on_press)
}

fn mmss(d: Duration) -> String {
    format!("{}:{:02}", d.as_secs() / 60, d.as_secs() % 60)
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = cx.system_dark();
    let t = tok::theme(dark);
    let tr = &TRACKS[s.current];
    let line = |txt: String| text(txt).font(type_::LABEL).color(t.text_secondary);

    let mut info = col().gap(2.0)
        .child(text("How this process is identified").font(type_::TITLE).color(t.text));
    for m in MODE.get().into_iter().flatten() {
        info = info.child(line(m.clone()));
    }
    info = info.child(line(format!("media session: {}", s.session)));

    let player = col().gap(space::S2)
        .child(text(format!("{} — {}", tr.title, tr.artist)).font(type_::TITLE).color(t.text))
        .child(line(format!("{}  ·  {} / {}  ·  {}", tr.album, mmss(s.position()), mmss(Duration::from_secs(tr.secs)), if s.playing { "PLAYING" } else { "paused" })))
        .child(row().gap(space::S2)
            .child(button("prev", "⏮ Previous", dark, |s, _| apply(s, Command::Previous, "button")))
            .child(button("toggle", if s.playing { "⏸ Pause" } else { "▶ Play" }, dark, |s, _| apply(s, Command::Toggle, "button")))
            .child(button("next", "Next ⏭", dark, |s, _| apply(s, Command::Next, "button"))));

    let mut log = col().gap(1.0)
        .child(text(format!("Commands received ({}), newest first. One key press should add exactly one line.", s.events)).font(type_::LABEL).color(t.text));
    if s.log.is_empty() {
        log = log.child(line("none yet — press a media key".into()));
    }
    for l in &s.log {
        log = log.child(text(l.clone()).font(type_::LABEL).color(t.text_secondary));
    }

    col().w_full().h_full().padding(space::S6).gap(space::S6).fill(t.bg)
        .child(info)
        .child(player)
        .child(log)
}

fn prepare_assets() -> PathBuf {
    let dir = std::env::temp_dir().join("rejive-platform-spike");
    let _ = std::fs::create_dir_all(&dir);
    for (name, bytes) in COVERS {
        let _ = std::fs::write(dir.join(name), bytes);
    }
    dir
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let dir = prepare_assets();
    let _ = ASSETS.set(dir.clone());
    let mut mode = Vec::new();
    mode.push(format!("exe: {}", std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()));

    #[cfg(windows)]
    {
        if flag("--cleanup") {
            for l in identity::cleanup() {
                println!("{l}");
            }
            return;
        }
        let want_id = flag("--aumid") || flag("--registry") || flag("--shortcut");
        if flag("--registry") {
            mode.push(format!("wrote registry name + icon: {:?}", identity::write_registry(&dir.join("icon.png"))));
        }
        if flag("--shortcut") {
            mode.push(format!("wrote Start-menu shortcut: {:?}", identity::write_shortcut()));
        }
        if want_id {
            mode.push(format!("explicit AppUserModelID {}: {:?}", identity::AUMID, identity::set_process_id()));
        } else {
            mode.push("no explicit AppUserModelID (baseline)".into());
        }
        mode.push(format!(
            "registry key present: {}; shortcut present: {}",
            identity::registry_present(),
            identity::shortcut_path().is_some_and(|p| p.exists())
        ));
    }
    #[cfg(target_os = "macos")]
    {
        let exe = std::env::current_exe().unwrap_or_default();
        let bundled = exe.to_string_lossy().contains(".app/Contents/MacOS/");
        mode.push(if bundled { "running from a .app bundle".into() } else { "running as a bare binary (no .app bundle)".to_string() });
    }
    let _ = flag;
    let _ = MODE.set(mode);

    let app = App::new(AppSpec::new("Rejive Platform Spike", (620.0, 720.0), init, view));
    let handle = app.handle();

    // Repaint once a second so the position moves.
    let ticker = app.handle();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        ticker.update(|s, _| s._tick += 1);
    });

    app.on_window(move |window| {
        let hwnd = window
            .with_raw_handle(|h| match h.as_raw() {
                rune::raw_window_handle::RawWindowHandle::Win32(w) => Some(w.hwnd.get() as *mut std::ffi::c_void),
                _ => None,
            })
            .ok()
            .flatten();
        let to_app = handle.clone();
        let created = MediaSession::new(hwnd, move |cmd| {
            to_app.update(move |s, _| apply(s, cmd, "OS"));
        });
        let status = match created {
            Ok(session) => {
                SESSION.with(|c| *c.borrow_mut() = Some(session));
                format!("created (hwnd {})", if hwnd.is_some() { "given" } else { "none" })
            }
            Err(e) => format!("FAILED: {e}"),
        };
        handle.update(move |s, _| {
            s.session = status;
            sync(s, true);
        });
    })
    .on_window_released(|_| SESSION.with(|c| *c.borrow_mut() = None))
    .run();
}
