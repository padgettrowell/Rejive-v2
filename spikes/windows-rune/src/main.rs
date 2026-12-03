//! Throwaway Windows Rune spike for Rejive v2 (Windows Rune spike, issue #12).
//!
//! One window exercising what Rejive needs from Rune on Windows:
//! - a custom titlebar (`App::titlebar`) that should drag, Aero Snap and resize from its edges;
//! - a drop zone that lists dropped files and folders;
//! - a native folder picker and a runtime always-on-top toggle;
//! - a 10,000-row virtualised `rune_kit::Table`.
//!
//! Not the start of the app: nothing here is meant to survive.

use std::borrow::Cow;
use std::cell::RefCell;
use std::path::PathBuf;

use rune::tok::{self, radius, space, type_};
use rune::{App, AppSpec, Cursor, Cx, El, FileDialogOptions, Titlebar, Tx, WindowHandle, col, el, row, text};
use rune_kit::{Cell, Kit, SortDir, Table, TableColumn, TableState};

const TITLEBAR_H: f32 = 36.0;
const ROWS: usize = 10_000;

thread_local! {
    /// The main window, captured when it's created, so the toggle can reach `set_always_on_top`.
    static WINDOW: RefCell<Option<WindowHandle>> = const { RefCell::new(None) };
}

struct Track {
    id: String,
    title: String,
    artist: String,
    album: String,
    secs: u32,
}

struct State {
    tracks: Vec<Track>,
    table: TableState,
    drop_over: bool,
    dropped: Vec<(PathBuf, bool)>,
    folder: String,
    on_top: bool,
}

fn state() -> State {
    let mut x: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let tracks = (0..ROWS)
        .map(|i| {
            let r = next();
            Track {
                id: format!("t{i}"),
                title: format!("Track {i}"),
                artist: format!("Artist {}", r % 400),
                album: format!("Album {}", (r >> 9) % 900),
                secs: 90 + ((r >> 20) % 400) as u32,
            }
        })
        .collect();
    State {
        tracks,
        table: TableState::new().multi_select(true),
        drop_over: false,
        dropped: Vec::new(),
        folder: "No folder picked".into(),
        on_top: false,
    }
}

fn sort(s: &mut State, col: &str, dir: SortDir) {
    let by = |a: &Track, b: &Track| match col {
        "title" => rune_kit::natural_cmp(&a.title, &b.title),
        "artist" => rune_kit::natural_cmp(&a.artist, &b.artist),
        "album" => rune_kit::natural_cmp(&a.album, &b.album),
        _ => a.secs.cmp(&b.secs),
    };
    s.tracks.sort_by(|a, b| dir.apply(by(a, b)));
}

fn button(key: &'static str, label: String, dark: bool, on_press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let t = tok::theme(dark);
    el().key(key).role("button").label(label.clone()).focusable(true).cursor(Cursor::Pointer)
        .px(space::S3).py(space::S2).radius(radius::MD)
        .fill(t.card).border(1.0, t.card_border)
        .child(text(label).font(type_::LABEL).color(t.text))
        .on_press_tx(on_press)
}

fn pick_folder(s: &mut State, tx: &mut Tx) {
    s.folder = "Picking…".into();
    let options = FileDialogOptions { title: "Choose a Library folder".into(), ..Default::default() };
    tx.open_folder(options, |s: &mut State, result, _| {
        s.folder = match result {
            Ok(Some(p)) => format!("Picked: {}", p.display()),
            Ok(None) => "Folder picker cancelled".into(),
            Err(e) => format!("Folder picker failed: {e}"),
        };
    });
}

fn toggle_on_top(s: &mut State, _: &mut Tx) {
    s.on_top = !s.on_top;
    let on = s.on_top;
    WINDOW.with(|w| {
        if let Some(handle) = w.borrow().as_ref() {
            handle.set_always_on_top(on);
        }
    });
}

fn side_panel(s: &State, dark: bool) -> El {
    let t = tok::theme(dark);
    let accent = t.accent;
    let zone = col().key("drop-zone").w_full().h(160.0).padding(space::S3).gap(space::S1).radius(radius::LG).center()
        .fill(if s.drop_over { accent.alpha(0.18) } else { t.card })
        .border(if s.drop_over { 2.0 } else { 1.0 }, if s.drop_over { accent } else { t.card_border })
        .child(text("Drop files or folders here").font(type_::TITLE).color(t.text))
        .child(text("from Explorer").font(type_::LABEL).color(t.text_secondary))
        .on_drop_files(|s: &mut State, files, _| {
            s.dropped = files.iter().map(|p| (p.clone(), p.is_dir())).collect();
        })
        .on_drop_hover(|s: &mut State, over, _| s.drop_over = over);

    let mut dropped = col().key("dropped").w_full().gap(2.0);
    if s.dropped.is_empty() {
        dropped = dropped.child(text("Nothing dropped yet").font(type_::LABEL).color(t.text_secondary));
    } else {
        dropped = dropped.child(text(format!("Dropped {} item(s):", s.dropped.len())).font(type_::LABEL).color(t.text));
        for (path, is_dir) in s.dropped.iter().take(12) {
            let kind = if *is_dir { "folder" } else { "file" };
            dropped = dropped.child(text(format!("[{kind}] {}", path.display())).font(type_::LABEL).color(t.text_secondary));
        }
    }

    col().key("side").w(320.0).h_full().padding(space::S3).gap(space::S3)
        .child(zone)
        .child(dropped)
        .child(button("pick-folder", "Pick a folder…".into(), dark, pick_folder))
        .child(text(&s.folder).font(type_::LABEL).color(t.text_secondary))
        .child(button("on-top", format!("Always on top: {}", if s.on_top { "ON" } else { "off" }), dark, toggle_on_top))
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = cx.system_dark();
    let t = tok::theme(dark);
    let k = Kit::neutral(dark);
    let insets = cx.chrome_insets();

    let titlebar = row().key("titlebar").w_full().h(TITLEBAR_H).center_y().window_drag()
        .padding_left(insets.leading + space::S3).padding_right(insets.trailing + space::S3)
        .child(text("Rejive Rune spike: drag me, snap me, resize my edges").font(type_::LABEL).color(t.text));

    let table = Table::new(|s: &State| &s.table, |s: &mut State| &mut s.table, |s: &State| s.tracks.len(), |s: &State, i| Cow::Borrowed(s.tracks[i].id.as_str()))
        .name("Tracks")
        .column(TableColumn::new("title", "Title").flex(2.0).min(140.0).sortable())
        .column(TableColumn::new("artist", "Artist").flex(1.0).min(110.0).sortable())
        .column(TableColumn::new("album", "Album").flex(1.0).min(110.0).sortable())
        .column(TableColumn::new("time", "Time").width(70.0).sortable())
        .cell(|s: &State, i, col| {
            let tr = &s.tracks[i];
            match col {
                "title" => Cell::text(&tr.title),
                "artist" => Cell::text(&tr.artist).muted(),
                "album" => Cell::text(&tr.album).muted(),
                _ => Cell::text(format!("{}:{:02}", tr.secs / 60, tr.secs % 60)).mono(),
            }
        })
        .on_sort(|s: &mut State, col, dir, _| sort(s, col, dir))
        .zebra(true)
        .scroll_bar(true)
        .build(s, &k)
        .grow(1.0)
        .min_h(0.0);

    col().w_full().h_full().fill(k.c.page)
        .child(titlebar)
        .child(row().w_full().grow(1.0).min_h(0.0)
            .child(side_panel(s, dark))
            .child(col().grow(1.0).h_full().min_h(0.0).padding(space::S3).child(table)))
}

fn main() {
    App::new(AppSpec::new("Rejive Rune spike", (1000.0, 640.0), state, view))
        .titlebar(Titlebar::new(TITLEBAR_H))
        .on_window(|handle| WINDOW.with(|w| *w.borrow_mut() = Some(handle.clone())))
        .run();
}
