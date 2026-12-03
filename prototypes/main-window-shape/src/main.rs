//! PROTOTYPE (throwaway): Main window shape, issue #9.
//!
//! Three structurally different main windows for Rejive v2, switchable from the floating pill at
//! the bottom (or `[` / `]`). Fake data, no audio, nothing persisted.
//!
//! - A "Compact": legacy-sized; Now Playing + transport on top, Queue below, Library as a tab.
//! - B "Browser": wide; transport bar on top, Artists | Albums | Tracks columns, Queue on the right.
//! - C "Queue-first": big Now Playing header, Queue fills the window, Library in a Cmd/Ctrl+F overlay.
//!
//! Run: `cargo run` (REJIVE_VARIANT=a|b|c picks the first variant and its window size).
//! Stills: `cargo run -- --snap a.png --scene a --size 380x620 --scale 2`.

use rune::tok::{self, Theme, radius, space, type_};
use rune::{App, AppSpec, Color, Cursor, Cx, El, Icon, Key, KeyEvent, Titlebar, Tx, col, el, icon, row, text};

const TITLEBAR_H: f32 = 32.0;
const NAMES: [&str; 4] = ["A · Compact", "B · Browser", "C · Queue-first", "A2 · Compact, settled"];
const SIZES: [(f32, f32); 4] = [(380.0, 620.0), (1180.0, 720.0), (860.0, 680.0), (400.0, 760.0)];
const N: usize = 4;

// ---------- fake data ----------

struct Album { title: &'static str, year: u16, hue: u8, tracks: &'static [(&'static str, u32)] }
struct Artist { name: &'static str, albums: &'static [Album] }

static LIBRARY: &[Artist] = &[
    Artist { name: "Boards of Canada", albums: &[
        Album { title: "Music Has the Right to Children", year: 1998, hue: 0, tracks: &[("Wildlife Analysis", 77), ("An Eagle in Your Mind", 383), ("The Color of the Fire", 105), ("Telephasic Workshop", 396), ("Triangles & Rhombuses", 111), ("Sixtyten", 348), ("Turquoise Hexagon Sun", 307), ("Kaini Industries", 61), ("Bocuma", 96), ("Roygbiv", 151), ("Rue the Whirl", 399), ("Aquarius", 349)] },
        Album { title: "Geogaddi", year: 2002, hue: 1, tracks: &[("Ready Lets Go", 60), ("Music Is Math", 321), ("Beware the Friendly Stranger", 37), ("Gyroscope", 214), ("Dandelion", 75), ("Sunshine Recorder", 373)] },
    ]},
    Artist { name: "Nils Frahm", albums: &[
        Album { title: "Spaces", year: 2013, hue: 2, tracks: &[("An Aborted Beginning", 152), ("Says", 499), ("Improvisation for Coughs and a Cell Phone", 158), ("Hammers", 297)] },
        Album { title: "All Melody", year: 2018, hue: 3, tracks: &[("The Whole Universe Wants to Be Touched", 177), ("Sunson", 549), ("A Place", 469), ("My Friend the Forest", 288)] },
    ]},
    Artist { name: "Khruangbin", albums: &[
        Album { title: "Con Todo El Mundo", year: 2018, hue: 4, tracks: &[("Cómo Me Quieres", 245), ("Lady and Man", 226), ("Maria También", 199), ("August 10", 270), ("Evan Finds the Third Room", 288)] },
    ]},
    Artist { name: "Radiohead", albums: &[
        Album { title: "In Rainbows", year: 2007, hue: 5, tracks: &[("15 Step", 237), ("Bodysnatchers", 242), ("Nude", 255), ("Weird Fishes/Arpeggi", 318), ("All I Need", 228), ("Reckoner", 290)] },
        Album { title: "Kid A", year: 2000, hue: 6, tracks: &[("Everything in Its Right Place", 251), ("Kid A", 284), ("The National Anthem", 351), ("How to Disappear Completely", 356)] },
    ]},
    Artist { name: "Tycho", albums: &[
        Album { title: "Dive", year: 2011, hue: 7, tracks: &[("A Walk", 314), ("Hours", 323), ("Daydream", 296), ("Dive", 498), ("Coastal Brake", 335)] },
    ]},
];

/// A Queue entry: (artist, album, track) indexes into LIBRARY; `None` artist means a dropped file
/// from outside the Library, and `missing` shows a Track whose file has gone.
#[derive(Clone, Copy)]
struct Entry { artist: usize, album: usize, track: usize, missing: bool }

fn queue() -> Vec<Entry> {
    let mut q = Vec::new();
    for t in 0..12 { q.push(Entry { artist: 0, album: 0, track: t, missing: false }); }
    for t in 0..6 { q.push(Entry { artist: 3, album: 0, track: t, missing: t == 4 }); }
    for t in 0..4 { q.push(Entry { artist: 1, album: 1, track: t, missing: false }); }
    q
}

fn album(e: &Entry) -> &'static Album { &LIBRARY[e.artist].albums[e.album] }
fn title(e: &Entry) -> &'static str { album(e).tracks[e.track].0 }
fn secs(e: &Entry) -> u32 { album(e).tracks[e.track].1 }
fn mmss(s: u32) -> String { format!("{}:{:02}", s / 60, s % 60) }

fn art_color(hue: u8) -> Color {
    const P: [(f32, f32, f32); 8] = [(0.80, 0.52, 0.30), (0.36, 0.55, 0.45), (0.30, 0.38, 0.62), (0.62, 0.42, 0.55), (0.85, 0.70, 0.35), (0.25, 0.50, 0.70), (0.55, 0.55, 0.58), (0.90, 0.55, 0.40)];
    let (r, g, b) = P[hue as usize % 8];
    Color { r, g, b, a: 1.0 }
}

// ---------- icons ----------

static PLAY: Icon = Icon { name: "p-play", view: 16.0, body: r#"<path d="M4.5 2.5L13 8L4.5 13.5Z" fill="currentColor"/>"# };
static PAUSE: Icon = Icon { name: "p-pause", view: 16.0, body: r#"<path d="M4 2.5H6.5V13.5H4ZM9.5 2.5H12V13.5H9.5Z" fill="currentColor"/>"# };
static NEXT: Icon = Icon { name: "p-next", view: 16.0, body: r#"<path d="M2.5 3L9.5 8L2.5 13ZM11 3H13V13H11Z" fill="currentColor"/>"# };
static PREV: Icon = Icon { name: "p-prev", view: 16.0, body: r#"<path d="M13.5 3L6.5 8L13.5 13ZM3 3H5V13H3Z" fill="currentColor"/>"# };
static SHUFFLE: Icon = Icon { name: "p-shuffle", view: 16.0, body: r#"<path d="M2 4.5H5L10 11.5H14M2 11.5H5L10 4.5H14M12 2.5L14 4.5L12 6.5M12 9.5L14 11.5L12 13.5" stroke="currentColor" stroke-width="1.3" fill="none"/>"# };
static RANDOM: Icon = Icon { name: "p-random", view: 16.0, body: r#"<rect x="2.5" y="2.5" width="11" height="11" rx="2.5" stroke="currentColor" stroke-width="1.3" fill="none"/><circle cx="5.5" cy="5.5" r="1.1" fill="currentColor"/><circle cx="8" cy="8" r="1.1" fill="currentColor"/><circle cx="10.5" cy="10.5" r="1.1" fill="currentColor"/>"# };
static PIN: Icon = Icon { name: "p-pin", view: 16.0, body: r#"<path d="M6 2.5H10L9.5 7L12 9.5H4L6.5 7ZM8 9.5V14" stroke="currentColor" stroke-width="1.3" fill="none"/>"# };
static VOLUME: Icon = Icon { name: "p-volume", view: 16.0, body: r#"<path d="M2.5 6H5L8.5 3V13L5 10H2.5Z" fill="currentColor"/><path d="M11 5.5C12 6.5 12 9.5 11 10.5M12.8 3.8C14.8 5.8 14.8 10.2 12.8 12.2" stroke="currentColor" stroke-width="1.3" fill="none"/>"# };
static SEARCH: Icon = Icon { name: "p-search", view: 16.0, body: r#"<path d="M14 14L10.3 10.3M6.9 11.8C9.6 11.8 11.8 9.6 11.8 6.9C11.8 4.2 9.6 2 6.9 2C4.2 2 2 4.2 2 6.9C2 9.6 4.2 11.8 6.9 11.8Z" stroke="currentColor" stroke-width="1.3" fill="none"/>"# };
static LEFT: Icon = Icon { name: "p-left", view: 16.0, body: r#"<path d="M10 3L5 8L10 13" stroke="currentColor" stroke-width="1.6" fill="none"/>"# };
static RIGHT: Icon = Icon { name: "p-right", view: 16.0, body: r#"<path d="M6 3L11 8L6 13" stroke="currentColor" stroke-width="1.6" fill="none"/>"# };

// ---------- state ----------

#[derive(PartialEq, Clone, Copy)]
enum Tab { Queue, Library }

struct State {
    variant: usize,
    queue: Vec<Entry>,
    current: usize,
    playing: bool,
    random: bool,
    on_top: bool,
    // A
    tab: Tab,
    // A and B
    artist: Option<usize>,
    album: Option<usize>,
    // C
    palette: bool,
    // A2
    show_queue: bool,
    show_library: bool,
    stacked: bool,
    query: &'static str,
}

fn state() -> State {
    let variant = match std::env::var("REJIVE_VARIANT").ok().as_deref() { Some("b") => 1, Some("c") => 2, Some("a") => 0, _ => 3 };
    State { variant, queue: queue(), current: 3, playing: true, random: false, on_top: false, tab: Tab::Queue, artist: Some(0), album: Some(0), palette: false, show_queue: true, show_library: true, stacked: false, query: "" }
}

// ---------- shared bits (small on purpose; each variant owns its layout) ----------

fn ibtn(key: String, ic: &'static Icon, size: f32, color: Color, label: &str, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    el().key(key).role("button").label(label.to_string()).focusable(true).cursor(Cursor::Pointer)
        .padding(space::S1).radius(radius::SM).center()
        .child(icon(ic, size).color(color))
        .on_press_tx(f)
}

fn toggle(key: &'static str, ic: &'static Icon, on: bool, t: &Theme, accent: Color, label: &str, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    ibtn(key.into(), ic, 15.0, if on { accent } else { t.text_secondary }, label, f)
}

fn art(hue: u8, size: f32) -> El {
    let c = art_color(hue);
    el().size(size, size).radius(if size > 80.0 { radius::LG } else { radius::SM }).fill(c)
        .child(el().pin(Some(size * 0.18), Some(size * 0.18), None, None).size(size * 0.64, size * 0.64).radius(size * 0.32).fill(Color { a: 0.25, ..Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 } }))
}

/// Played fraction as a bar, using grow weights so no width is needed.
fn seek(t: &Theme, accent: Color, frac: f32, h: f32) -> El {
    row().w_full().h(h).radius(h / 2.0).fill(t.control_track).clip_rounded(h / 2.0)
        .child(el().h_full().grow(frac).fill(accent))
        .child(el().h_full().grow(1.0 - frac))
}

fn signal_path(t: &Theme) -> El {
    text("FLAC 44.1 kHz / 16-bit  →  resampled to 48 kHz · Normal mode").font(type_::LABEL).color(t.text_secondary).truncate()
}

fn transport(s: &State, t: &Theme, accent: Color, big: f32) -> El {
    row().gap(space::S2).center_y()
        .child(ibtn("prev".into(), &PREV, big * 0.7, t.text, "Previous", |s, _| s.current = s.current.saturating_sub(1)))
        .child(el().key("play").role("button").label("Play/Pause").cursor(Cursor::Pointer).size(big * 1.6, big * 1.6).radius(big * 0.8).fill(accent).center()
            .child(icon(if s.playing { &PAUSE } else { &PLAY }, big * 0.8).color(Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }))
            .on_press_tx(|s: &mut State, _| s.playing = !s.playing))
        .child(ibtn("next".into(), &NEXT, big * 0.7, t.text, "Next", |s, _| s.current = (s.current + 1).min(s.queue.len() - 1)))
}

fn modes(s: &State, t: &Theme, accent: Color) -> El {
    row().gap(space::S1).center_y()
        .child(toggle("shuffle", &SHUFFLE, false, t, accent, "Shuffle the Queue", |_, _| {}))
        .child(toggle("random", &RANDOM, s.random, t, accent, "Random", |s, _| s.random = !s.random))
        .child(toggle("on-top", &PIN, s.on_top, t, accent, "Always on top", |s, _| s.on_top = !s.on_top))
}

fn volume(t: &Theme, accent: Color, w: f32) -> El {
    row().gap(space::S2).center_y().child(icon(&VOLUME, 14.0).color(t.text_secondary)).child(el().w(w).child(seek(t, accent, 0.7, 4.0)))
}

fn search_box(t: &Theme, placeholder: &str, w: Option<f32>) -> El {
    let b = row().key("search").h(30.0).px(space::S2).gap(space::S2).center_y().radius(radius::MD).fill(t.card).border(1.0, t.card_border)
        .child(icon(&SEARCH, 13.0).color(t.text_secondary))
        .child(text(placeholder).font(type_::BODY).color(t.text_secondary));
    match w { Some(w) => b.w(w), None => b.w_full() }
}

fn queue_row(s: &State, i: usize, t: &Theme, accent: Color, dense: bool) -> El {
    let e = &s.queue[i];
    let cur = i == s.current;
    let name_color = if e.missing { t.text_secondary } else if cur { accent } else { t.text };
    let mut r = row().key(format!("q{i}")).w_full().h(if dense { 26.0 } else { 40.0 }).px(space::S2).gap(space::S2).center_y().radius(radius::SM)
        .cursor(Cursor::Pointer).on_press_tx(move |s: &mut State, _| { s.current = i; s.playing = true; });
    if cur { r = r.fill(accent.alpha(0.12)); }
    r = r.child(el().w(14.0).center().child(if cur { icon(if s.playing { &PLAY } else { &PAUSE }, 10.0).color(accent) } else { text(format!("{}", i + 1)).font(type_::LABEL).color(t.text_secondary) }));
    if dense {
        r.child(text(title(e)).font(type_::BODY).color(name_color).truncate().grow(1.0))
            .child(if e.missing { text("Missing").font(type_::LABEL).color(Color { r: 0.85, g: 0.45, b: 0.35, a: 1.0 }) } else { text(mmss(secs(e))).font(type_::LABEL).color(t.text_secondary) })
    } else {
        r.child(col().grow(1.0).min_w(0.0)
                .child(text(title(e)).font(type_::BODY).color(name_color).truncate())
                .child(text(format!("{} · {}", LIBRARY[e.artist].name, album(e).title)).font(type_::LABEL).color(t.text_secondary).truncate()))
            .child(if e.missing { text("Missing").font(type_::LABEL).color(Color { r: 0.85, g: 0.45, b: 0.35, a: 1.0 }) } else { text(mmss(secs(e))).font(type_::LABEL).color(t.text_secondary) })
    }
}

fn queue_list(s: &State, t: &Theme, accent: Color, dense: bool) -> El {
    col().key("queue").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec::default()).gap(1.0)
        .children((0..s.queue.len()).map(|i| queue_row(s, i, t, accent, dense)))
}

fn queue_footer(s: &State, t: &Theme) -> El {
    let total: u32 = s.queue.iter().map(secs).sum();
    text(format!("{} Tracks · {} · 1 Missing", s.queue.len(), mmss(total))).font(type_::LABEL).color(t.text_secondary)
}

fn titlebar(cx: &mut Cx<State>, t: &Theme, label: &str) -> El {
    let insets = cx.chrome_insets();
    row().key("titlebar").w_full().h(TITLEBAR_H).center_y().window_drag()
        .pl(insets.leading + space::S3).pr(insets.trailing + space::S3)
        .child(text(label).font(type_::LABEL).color(t.text_secondary))
}

fn section(t: &Theme, label: &str) -> El { text(label).font(type_::SECTION).color(t.text_secondary) }

// ---------- A: Compact ----------

fn variant_a(s: &State, cx: &mut Cx<State>, t: &Theme, accent: Color) -> El {
    let e = &s.queue[s.current];
    let now = col().w_full().px(space::S3).gap(space::S2)
        .child(row().w_full().gap(space::S3).center_y()
            .child(art(album(e).hue, 64.0))
            .child(col().grow(1.0).min_w(0.0).gap(2.0)
                .child(text(title(e)).font(type_::TITLE).color(t.text).truncate())
                .child(text(LIBRARY[e.artist].name).font(type_::BODY).color(t.text_secondary).truncate())
                .child(text(album(e).title).font(type_::LABEL).color(t.text_secondary).truncate())))
        .child(seek(t, accent, 0.38, 4.0))
        .child(row().w_full().child(text("2:23").font(type_::LABEL).color(t.text_secondary)).child(el().grow(1.0)).child(text(mmss(secs(e))).font(type_::LABEL).color(t.text_secondary)))
        .child(row().w_full().center_y().child(modes(s, t, accent)).child(el().grow(1.0)).child(transport(s, t, accent, 14.0)).child(el().grow(1.0)).child(volume(t, accent, 50.0)))
        .child(signal_path(t));

    let tab = |key: &'static str, label: &str, which: Tab| {
        let on = s.tab == which;
        el().key(key).role("tab").grow(1.0).py(6.0).center().radius(radius::SM).cursor(Cursor::Pointer)
            .fill(if on { t.card } else { Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 } })
            .child(text(label).font(type_::LABEL).color(if on { t.text } else { t.text_secondary }))
            .on_press_tx(move |s: &mut State, _| s.tab = which)
    };
    let tabs = row().w_full().padding(3.0).radius(radius::MD).fill(t.control_track)
        .child(tab("tab-queue", "Queue", Tab::Queue)).child(tab("tab-library", "Library", Tab::Library));

    let body = match s.tab {
        Tab::Queue => col().w_full().grow(1.0).min_h(0.0).gap(space::S1).child(queue_list(s, t, accent, true)).child(queue_footer(s, t)),
        Tab::Library => library_drill(s, t, accent),
    };

    col().w_full().h_full().fill(t.bg)
        .child(titlebar(cx, t, "Rejive"))
        .child(now)
        .child(col().w_full().grow(1.0).min_h(0.0).padding(space::S3).gap(space::S2).child(tabs).child(body))
}

/// Narrow Library: search, then one level at a time (Artists → Albums → Tracks).
fn library_drill(s: &State, t: &Theme, accent: Color) -> El {
    let mut c = col().w_full().grow(1.0).min_h(0.0).gap(space::S2).child(search_box(t, "Search title, artist, album", None));
    let crumb = |label: String, f: fn(&mut State)| text(label).font(type_::LABEL).color(accent).cursor(Cursor::Pointer).on_press_tx(move |s: &mut State, _| f(s));
    let mut list = col().w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec::default()).gap(1.0);
    match (s.artist, s.album) {
        (Some(a), Some(al)) => {
            let alb = &LIBRARY[a].albums[al];
            c = c.child(row().gap(space::S2).child(crumb("Artists".into(), |s| { s.artist = None; s.album = None; })).child(text("›").color(t.text_secondary)).child(crumb(LIBRARY[a].name.into(), |s| s.album = None)));
            list = list.child(row().w_full().gap(space::S3).py(space::S2).center_y().child(art(alb.hue, 48.0))
                .child(col().grow(1.0).min_w(0.0).child(text(alb.title).font(type_::TITLE).color(t.text).truncate()).child(text(format!("{} · {} Tracks", alb.year, alb.tracks.len())).font(type_::LABEL).color(t.text_secondary)))
                .child(pill_btn(t, "Play")).child(pill_btn(t, "Add")));
            for (i, (name, d)) in alb.tracks.iter().enumerate() {
                list = list.child(row().key(format!("lt{i}")).w_full().h(26.0).px(space::S2).gap(space::S2).center_y()
                    .child(text(format!("{}", i + 1)).font(type_::LABEL).color(t.text_secondary).w(18.0))
                    .child(text(*name).font(type_::BODY).color(t.text).truncate().grow(1.0))
                    .child(text(mmss(*d)).font(type_::LABEL).color(t.text_secondary)));
            }
        }
        (Some(a), None) => {
            c = c.child(row().gap(space::S2).child(crumb("Artists".into(), |s| s.artist = None)).child(text("›").color(t.text_secondary)).child(text(LIBRARY[a].name).font(type_::LABEL).color(t.text)));
            for (i, alb) in LIBRARY[a].albums.iter().enumerate() {
                list = list.child(row().key(format!("al{i}")).w_full().gap(space::S3).py(space::S1).center_y().cursor(Cursor::Pointer)
                    .child(art(alb.hue, 40.0)).child(col().child(text(alb.title).font(type_::BODY).color(t.text)).child(text(format!("{}", alb.year)).font(type_::LABEL).color(t.text_secondary)))
                    .on_press_tx(move |s: &mut State, _| s.album = Some(i)));
            }
        }
        _ => {
            c = c.child(section(t, "ARTISTS"));
            for (i, ar) in LIBRARY.iter().enumerate() {
                list = list.child(row().key(format!("ar{i}")).w_full().h(30.0).px(space::S2).center_y().cursor(Cursor::Pointer)
                    .child(text(ar.name).font(type_::BODY).color(t.text).grow(1.0)).child(text(format!("{}", ar.albums.len())).font(type_::LABEL).color(t.text_secondary))
                    .on_press_tx(move |s: &mut State, _| { s.artist = Some(i); s.album = None; }));
            }
        }
    }
    c.child(list)
}

fn pill_btn(t: &Theme, label: &str) -> El {
    el().role("button").label(label.to_string()).px(space::S3).py(4.0).radius(radius::LG).fill(t.card).border(1.0, t.card_border).cursor(Cursor::Pointer)
        .child(text(label).font(type_::LABEL).color(t.text))
}

// ---------- B: Browser ----------

fn variant_b(s: &State, cx: &mut Cx<State>, t: &Theme, accent: Color) -> El {
    let e = &s.queue[s.current];
    let insets = cx.chrome_insets();
    // The transport bar *is* the titlebar.
    let bar = row().key("titlebar").w_full().h(64.0).window_drag().center_y().gap(space::S6)
        .pl(insets.leading + space::S3).pr(insets.trailing + space::S3)
        .child(transport(s, t, accent, 13.0))
        .child(row().grow(1.0).min_w(0.0).gap(space::S3).center_y()
            .child(art(album(e).hue, 44.0))
            .child(col().grow(1.0).min_w(0.0).gap(3.0)
                .child(row().w_full().gap(space::S2).child(text(title(e)).font(type_::TITLE).color(t.text).truncate()).child(text(format!("{} — {}", LIBRARY[e.artist].name, album(e).title)).font(type_::BODY).color(t.text_secondary).truncate()))
                .child(row().w_full().gap(space::S2).center_y().child(text("2:23").font(type_::LABEL).color(t.text_secondary)).child(el().grow(1.0).child(seek(t, accent, 0.38, 4.0))).child(text(mmss(secs(e))).font(type_::LABEL).color(t.text_secondary)))
                .child(signal_path(t))))
        .child(modes(s, t, accent))
        .child(volume(t, accent, 80.0));

    let column = |key: &'static str, head: &str, w: Option<f32>, body: El| {
        let c = col().key(key).h_full().min_h(0.0).gap(space::S2).padding(space::S2).child(section(t, head)).child(body.scroll(rune::ScrollSpec::default()).grow(1.0).min_h(0.0));
        match w { Some(w) => c.w(w), None => c.grow(1.0).min_w(0.0) }
    };
    let pick = |on: bool| if on { accent.alpha(0.16) } else { Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 } };
    let artists = col().w_full().gap(1.0).children(LIBRARY.iter().enumerate().map(|(i, ar)| {
        row().key(format!("ar{i}")).w_full().h(28.0).px(space::S2).center_y().radius(radius::SM).fill(pick(s.artist == Some(i))).cursor(Cursor::Pointer)
            .child(text(ar.name).font(type_::BODY).color(t.text).truncate())
            .on_press_tx(move |s: &mut State, _| { s.artist = Some(i); s.album = Some(0); })
    }));
    let a = s.artist.unwrap_or(0);
    let albums = col().w_full().gap(space::S1).children(LIBRARY[a].albums.iter().enumerate().map(|(i, alb)| {
        row().key(format!("al{i}")).w_full().gap(space::S2).padding(space::S1).center_y().radius(radius::SM).fill(pick(s.album == Some(i))).cursor(Cursor::Pointer)
            .child(art(alb.hue, 40.0)).child(col().min_w(0.0).child(text(alb.title).font(type_::BODY).color(t.text).truncate()).child(text(format!("{}", alb.year)).font(type_::LABEL).color(t.text_secondary)))
            .on_press_tx(move |s: &mut State, _| s.album = Some(i))
    }));
    let alb = &LIBRARY[a].albums[s.album.unwrap_or(0).min(LIBRARY[a].albums.len() - 1)];
    let tracks = col().w_full().gap(1.0).children(alb.tracks.iter().enumerate().map(|(i, (name, d))| {
        row().key(format!("tr{i}")).w_full().h(26.0).px(space::S2).gap(space::S2).center_y()
            .child(text(format!("{}", i + 1)).font(type_::LABEL).color(t.text_secondary).w(18.0))
            .child(text(*name).font(type_::BODY).color(t.text).truncate().grow(1.0))
            .child(text(mmss(*d)).font(type_::LABEL).color(t.text_secondary))
    }));

    let library = col().grow(1.0).min_w(0.0).h_full().min_h(0.0)
        .child(row().w_full().padding(space::S2).gap(space::S2).center_y().child(search_box(t, "Search title, artist, album", Some(320.0))).child(el().grow(1.0)).child(pill_btn(t, "Play album")).child(pill_btn(t, "Add to Queue")))
        .child(row().w_full().grow(1.0).min_h(0.0)
            .child(column("artists", "ARTISTS", Some(200.0), artists))
            .child(el().w(1.0).h_full().fill(t.separator))
            .child(column("albums", "ALBUMS", Some(260.0), albums))
            .child(el().w(1.0).h_full().fill(t.separator))
            .child(column("tracks", "TRACKS", None, tracks)));

    let queue = col().key("queue-pane").w(340.0).h_full().min_h(0.0).padding(space::S2).gap(space::S2).fill(t.card)
        .child(row().w_full().center_y().child(section(t, "QUEUE")).child(el().grow(1.0)).child(queue_footer(s, t)))
        .child(queue_list(s, t, accent, false));

    col().w_full().h_full().fill(t.bg)
        .child(bar)
        .child(el().w_full().h(1.0).fill(t.separator))
        .child(row().w_full().grow(1.0).min_h(0.0).child(library).child(el().w(1.0).h_full().fill(t.separator)).child(queue))
}

// ---------- C: Queue-first ----------

fn variant_c(s: &State, cx: &mut Cx<State>, t: &Theme, accent: Color) -> El {
    let e = &s.queue[s.current];
    let header = row().w_full().px(space::S6).pb(space::S3).gap(space::S6).center_y()
        .child(art(album(e).hue, 150.0))
        .child(col().grow(1.0).min_w(0.0).gap(space::S2)
            .child(text(title(e)).font(rune::TextStyle::new(24.0, 650.0)).color(t.text).truncate())
            .child(text(format!("{} — {} ({})", LIBRARY[e.artist].name, album(e).title, album(e).year)).font(type_::BODY).color(t.text_secondary).truncate())
            .child(el().h(space::S2))
            .child(row().w_full().gap(space::S2).center_y().child(text("2:23").font(type_::LABEL).color(t.text_secondary)).child(el().grow(1.0).child(seek(t, accent, 0.38, 6.0))).child(text(mmss(secs(e))).font(type_::LABEL).color(t.text_secondary)))
            .child(row().w_full().center_y().child(transport(s, t, accent, 16.0)).child(el().grow(1.0)).child(modes(s, t, accent)).child(el().w(space::S3)).child(volume(t, accent, 80.0)))
            .child(signal_path(t)));

    let queue_head = row().w_full().px(space::S6).py(space::S2).center_y().gap(space::S3)
        .child(text("Queue").font(type_::TITLE).color(t.text))
        .child(queue_footer(s, t))
        .child(el().grow(1.0))
        .child(row().key("open-library").role("button").label("Find in Library").gap(space::S2).px(space::S3).py(5.0).radius(radius::LG).fill(t.card).border(1.0, t.card_border).cursor(Cursor::Pointer).center_y()
            .child(icon(&SEARCH, 12.0).color(t.text_secondary)).child(text("Find in Library").font(type_::LABEL).color(t.text)).child(text("⌘F").font(type_::LABEL).color(t.text_secondary))
            .on_press_tx(|s: &mut State, _| s.palette = true));

    let mut root = el().w_full().h_full().fill(t.bg).child(col().w_full().h_full()
        .child(titlebar(cx, t, ""))
        .child(header)
        .child(el().w_full().h(1.0).fill(t.separator))
        .child(queue_head)
        .child(col().w_full().grow(1.0).min_h(0.0).px(space::S6).child(queue_list(s, t, accent, false))));
    if s.palette { root = root.child(palette(t, accent)); }
    root
}

/// The Library as an overlay: type to search; results grouped; Enter plays, Shift+Enter adds.
fn palette(t: &Theme, accent: Color) -> El {
    let scrim = el().key("scrim").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).fill(Color { r: 0.0, g: 0.0, b: 0.0, a: 0.35 })
        .on_press_tx(|s: &mut State, _| s.palette = false);
    let hit = |key: String, top: &str, sub: String, hue: Option<u8>, sel: bool| {
        let mut r = row().key(key).w_full().h(40.0).px(space::S2).gap(space::S3).center_y().radius(radius::SM);
        if sel { r = r.fill(accent.alpha(0.16)); }
        if let Some(h) = hue { r = r.child(art(h, 30.0)); }
        r.child(col().grow(1.0).min_w(0.0).child(text(top).font(type_::BODY).color(t.text).truncate()).child(text(sub).font(type_::LABEL).color(t.text_secondary).truncate()))
    };
    let panel = col().key("palette").w(560.0).padding(space::S3).gap(space::S2).radius(radius::LG).fill(t.bg).border(1.0, t.card_border).shadow(12.0, 40.0, t.shadow)
        .child(row().w_full().h(36.0).px(space::S2).gap(space::S2).center_y().radius(radius::MD).fill(t.card).border(1.0, accent)
            .child(icon(&SEARCH, 14.0).color(t.text_secondary)).child(text("rad").font(type_::BODY).color(t.text)).child(el().w(1.5).h(16.0).fill(accent)))
        .child(section(t, "ARTISTS"))
        .child(hit("h0".into(), "Radiohead", "2 Albums".into(), None, true))
        .child(section(t, "ALBUMS"))
        .child(hit("h1".into(), "In Rainbows", "Radiohead · 2007".into(), Some(5), false))
        .child(hit("h2".into(), "Kid A", "Radiohead · 2000".into(), Some(6), false))
        .child(section(t, "TRACKS"))
        .child(hit("h3".into(), "Weird Fishes/Arpeggi", "Radiohead · In Rainbows".into(), None, false))
        .child(hit("h4".into(), "Everything in Its Right Place", "Radiohead · Kid A".into(), None, false))
        .child(row().w_full().pt(space::S1).gap(space::S3)
            .child(text("↵ Play").font(type_::LABEL).color(t.text_secondary))
            .child(text("⇧↵ Add to Queue").font(type_::LABEL).color(t.text_secondary))
            .child(text("→ Open artist/album").font(type_::LABEL).color(t.text_secondary))
            .child(el().grow(1.0))
            .child(text("Esc").font(type_::LABEL).color(t.text_secondary)));
    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .child(scrim)
        .child(row().pin(Some(0.0), Some(90.0), Some(0.0), None).w_full().center().child(panel))
}

// ---------- A2: Compact, as settled in Main window shape ----------

static QUEUE_IC: Icon = Icon { name: "p-queue", view: 16.0, body: r#"<path d="M2.5 4H13.5M2.5 8H13.5M2.5 12H9.5" stroke="currentColor" stroke-width="1.4" fill="none"/>"# };
static LIBRARY_IC: Icon = Icon { name: "p-library", view: 16.0, body: r#"<path d="M3 2.5V13.5M6 2.5V13.5M9 3L12.5 13" stroke="currentColor" stroke-width="1.4" fill="none"/>"# };
static STACKED_IC: Icon = Icon { name: "p-stacked", view: 16.0, body: r#"<rect x="2.5" y="2.5" width="11" height="4.5" rx="1" stroke="currentColor" stroke-width="1.3" fill="none"/><rect x="2.5" y="9" width="11" height="4.5" rx="1" stroke="currentColor" stroke-width="1.3" fill="none"/>"# };
static TABBED_IC: Icon = Icon { name: "p-tabbed", view: 16.0, body: r#"<path d="M2.5 13.5V4.5H7.5V2.5H13.5V13.5Z M2.5 4.5H13.5" stroke="currentColor" stroke-width="1.3" fill="none"/>"# };
static GEAR: Icon = Icon { name: "p-gear", view: 16.0, body: r#"<circle cx="8" cy="8" r="2.2" stroke="currentColor" stroke-width="1.3" fill="none"/><path d="M8 1.5V3.5M8 12.5V14.5M1.5 8H3.5M12.5 8H14.5M3.4 3.4L4.8 4.8M11.2 11.2L12.6 12.6M3.4 12.6L4.8 11.2M11.2 4.8L12.6 3.4" stroke="currentColor" stroke-width="1.3"/>"# };

static PLAYLISTS: &[(&str, usize)] = &[("Sunday morning", 14), ("Late night", 9), ("Running", 31)];

fn variant_a2(s: &State, cx: &mut Cx<State>, t: &Theme, accent: Color) -> El {
    let insets = cx.chrome_insets();
    // Titlebar band: drag area only. Windows gets a Settings gear; macOS uses Rejive › Settings….
    let mut band = row().key("titlebar").w_full().h(TITLEBAR_H).center_y().window_drag().pl(insets.leading + space::S3).pr(insets.trailing + space::S2).child(el().grow(1.0));
    if cfg!(target_os = "windows") {
        band = band.child(ibtn("settings".into(), &GEAR, 14.0, t.text_secondary, "Settings", |_, _| {}));
    }

    let player = if s.queue.is_empty() {
        col().w_full().px(space::S3).gap(space::S2)
            .child(row().w_full().gap(space::S3).center_y().child(el().size(64.0, 64.0).radius(radius::SM).fill(t.card).border(1.0, t.card_border))
                .child(text("Nothing playing").font(type_::TITLE).color(t.text_secondary)))
            .child(seek(t, accent, 0.0, 4.0))
            .child(row().w_full().center_y().child(modes(s, t, accent)).child(el().grow(1.0)).child(transport(s, t, accent, 14.0)).child(el().grow(1.0)).child(volume(t, accent, 50.0)))
            .child(row().w_full().center_y().child(el().grow(1.0)).child(panel_toggles(s, t, accent)))
    } else {
        let e = &s.queue[s.current];
        col().w_full().px(space::S3).gap(space::S2)
            .child(row().w_full().gap(space::S3).center_y()
                .child(art(album(e).hue, 64.0))
                .child(col().grow(1.0).min_w(0.0).gap(2.0)
                    .child(text(title(e)).font(type_::TITLE).color(t.text).truncate())
                    .child(text(LIBRARY[e.artist].name).font(type_::BODY).color(t.text_secondary).truncate())
                    .child(text(album(e).title).font(type_::LABEL).color(t.text_secondary).truncate())))
            .child(seek(t, accent, 0.38, 4.0))
            .child(row().w_full().child(text("2:23").font(type_::LABEL).color(t.text_secondary)).child(el().grow(1.0)).child(text(mmss(secs(e))).font(type_::LABEL).color(t.text_secondary)))
            .child(row().w_full().center_y().child(modes(s, t, accent)).child(el().grow(1.0)).child(transport(s, t, accent, 14.0)).child(el().grow(1.0)).child(volume(t, accent, 50.0)))
            .child(row().w_full().center_y().gap(space::S2).child(el().grow(1.0).min_w(0.0).child(signal_path(t))).child(panel_toggles(s, t, accent)))
    };

    let mut root = col().w_full().h_full().fill(t.bg).child(band).child(player.pb(space::S2));
    match (s.show_queue, s.show_library) {
        (false, false) => root = root.child(el().w_full().grow(1.0).center().child(text("Mini player: the window shrinks to here and can't be resized").font(type_::LABEL).color(t.text_secondary))),
        (true, false) => root = root.child(panel(t, "QUEUE", a2_queue(s, t, accent))),
        (false, true) => root = root.child(panel(t, "LIBRARY", a2_library(s, t, accent))),
        (true, true) if s.stacked => {
            root = root.child(panel(t, "QUEUE", a2_queue(s, t, accent)))
                .child(row().key("splitter").w_full().h(8.0).center().cursor(Cursor::Pointer).child(el().w(36.0).h(3.0).radius(1.5).fill(t.separator)))
                .child(panel(t, "LIBRARY", a2_library(s, t, accent)));
        }
        (true, true) => {
            let tab = |key: &'static str, label: &str, which: Tab| {
                let on = s.tab == which;
                el().key(key).role("tab").grow(1.0).py(6.0).center().radius(radius::SM).cursor(Cursor::Pointer)
                    .fill(if on { t.card } else { Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 } })
                    .child(text(label).font(type_::LABEL).color(if on { t.text } else { t.text_secondary }))
                    .on_press_tx(move |s: &mut State, _| s.tab = which)
            };
            let tabs = row().w_full().padding(3.0).radius(radius::MD).fill(t.control_track)
                .child(tab("tab-queue", "Queue", Tab::Queue)).child(tab("tab-library", "Library", Tab::Library));
            let body = if s.tab == Tab::Queue { a2_queue(s, t, accent) } else { a2_library(s, t, accent) };
            root = root.child(col().w_full().grow(1.0).min_h(0.0).px(space::S3).pb(space::S3).gap(space::S2).child(tabs).child(body));
        }
    }
    root
}

fn panel_toggles(s: &State, t: &Theme, accent: Color) -> El {
    row().gap(2.0).center_y()
        .child(toggle("show-queue", &QUEUE_IC, s.show_queue, t, accent, "Show Queue (⌘1)", |s, _| s.show_queue = !s.show_queue))
        .child(toggle("show-library", &LIBRARY_IC, s.show_library, t, accent, "Show Library (⌘2)", |s, _| s.show_library = !s.show_library))
        .child(ibtn("arrangement".into(), if s.stacked { &STACKED_IC } else { &TABBED_IC }, 15.0, t.text_secondary, "Tabbed or stacked", |s, _| s.stacked = !s.stacked))
}

/// A stacked panel: a small header, then its body. Each takes an equal share (the splitter would move it).
fn panel(t: &Theme, label: &str, body: El) -> El {
    col().w_full().grow(1.0).min_h(0.0).px(space::S3).pb(space::S2).gap(space::S1)
        .child(row().w_full().h(22.0).center_y().child(section(t, label)))
        .child(body)
}

fn a2_queue(s: &State, t: &Theme, accent: Color) -> El {
    if s.queue.is_empty() {
        return col().w_full().grow(1.0).center().gap(space::S3).border(1.0, t.card_border).radius(radius::LG)
            .child(text("Drop music here, or find it in the Library").font(type_::BODY).color(t.text_secondary))
            .child(pill_btn(t, "Open Library").on_press_tx(|s: &mut State, _| { s.show_library = true; s.tab = Tab::Library; }));
    }
    let rows = (0..s.queue.len()).map(|i| {
        let e = &s.queue[i];
        let cur = i == s.current;
        let name_color = if e.missing { t.text_secondary } else if cur { accent } else { t.text };
        let mut r = row().key(format!("q{i}")).w_full().h(26.0).px(space::S2).gap(space::S2).center_y().radius(radius::SM).cursor(Cursor::Pointer)
            .on_press_tx(move |s: &mut State, _| { s.current = i; s.playing = true; });
        if cur { r = r.fill(accent.alpha(0.12)); }
        r.child(el().w(16.0).center().child(if cur { icon(if s.playing { &PLAY } else { &PAUSE }, 10.0).color(accent) } else { text(format!("{}", i + 1)).font(type_::LABEL).color(t.text_secondary) }))
            .child(text(title(e)).font(type_::BODY).color(name_color).truncate().shrink().min_w(0.0))
            .child(text(LIBRARY[e.artist].name).font(type_::BODY).color(t.text_secondary).truncate().grow(1.0).shrink().min_w(0.0))
            .child(if e.missing { text("Missing").font(type_::LABEL).color(Color { r: 0.85, g: 0.45, b: 0.35, a: 1.0 }) } else { text(mmss(secs(e))).font(type_::LABEL).color(t.text_secondary) })
    });
    col().w_full().grow(1.0).min_h(0.0).gap(space::S1)
        .child(col().key("queue").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec::default()).gap(1.0).children(rows))
        .child(queue_footer(s, t))
}

fn a2_library(s: &State, t: &Theme, accent: Color) -> El {
    // Below the top level, the original A drill-down (Artists › Artist › Album), which has its own search box.
    if s.query.is_empty() && s.artist.is_some() { return library_drill(s, t, accent); }
    let search = if s.query.is_empty() {
        search_box(t, "Search title, artist, album", None)
    } else {
        row().key("search").w_full().h(30.0).px(space::S2).gap(space::S2).center_y().radius(radius::MD).fill(t.card).border(1.0, accent)
            .child(icon(&SEARCH, 13.0).color(t.text_secondary)).child(text(s.query).font(type_::BODY).color(t.text)).child(el().w(1.5).h(14.0).fill(accent))
    };
    let mut c = col().w_full().grow(1.0).min_h(0.0).gap(space::S2).child(search);
    if !s.query.is_empty() {
        let hit = |top: &str, sub: &str, hue: Option<u8>| {
            let mut r = row().w_full().h(38.0).px(space::S2).gap(space::S3).center_y().radius(radius::SM);
            if let Some(h) = hue { r = r.child(art(h, 28.0)); }
            r.child(col().grow(1.0).min_w(0.0).child(text(top).font(type_::BODY).color(t.text).truncate()).child(text(sub).font(type_::LABEL).color(t.text_secondary).truncate()))
        };
        return c.child(col().w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec::default()).gap(2.0)
            .child(section(t, "ARTISTS")).child(hit("Radiohead", "2 Albums", None))
            .child(section(t, "ALBUMS")).child(hit("In Rainbows", "Radiohead · 2007", Some(5))).child(hit("Kid A", "Radiohead · 2000", Some(6)))
            .child(section(t, "TRACKS")).child(hit("Weird Fishes/Arpeggi", "Radiohead · In Rainbows", None)).child(hit("Everything in Its Right Place", "Radiohead · Kid A", None)));
    }
    {
        // Top level: Playlists first, then Artists. Rescan progress would show as a thin line here.
        let mut list = col().w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec::default()).gap(1.0).child(section(t, "PLAYLISTS"));
        for (i, (name, n)) in PLAYLISTS.iter().enumerate() {
            list = list.child(row().key(format!("pl{i}")).w_full().h(30.0).px(space::S2).center_y().cursor(Cursor::Pointer)
                .child(text(*name).font(type_::BODY).color(t.text).grow(1.0)).child(text(format!("{n} Tracks")).font(type_::LABEL).color(t.text_secondary)));
        }
        list = list.child(el().h(space::S2)).child(section(t, "ARTISTS"));
        for (i, ar) in LIBRARY.iter().enumerate() {
            list = list.child(row().key(format!("ar{i}")).w_full().h(30.0).px(space::S2).center_y().cursor(Cursor::Pointer)
                .child(text(ar.name).font(type_::BODY).color(t.text).grow(1.0)).child(text(format!("{}", ar.albums.len())).font(type_::LABEL).color(t.text_secondary))
                .on_press_tx(move |s: &mut State, _| { s.artist = Some(i); s.album = None; }));
        }
        c = c.child(list);
    }
    c
}

// ---------- switcher + root ----------

fn switcher(s: &State) -> El {
    let ink = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    let pill = row().key("switcher").gap(space::S2).px(space::S2).py(6.0).radius(18.0).center_y()
        .fill(Color { r: 0.93, g: 0.25, b: 0.55, a: 0.95 }).shadow(4.0, 16.0, Color { r: 0.0, g: 0.0, b: 0.0, a: 0.35 })
        .child(ibtn("sw-prev".into(), &LEFT, 14.0, ink, "Previous variant", |s, _| s.variant = (s.variant + N - 1) % N))
        .child(text(format!("PROTOTYPE  {}", NAMES[s.variant])).font(type_::LABEL).color(ink))
        .child(ibtn("sw-next".into(), &RIGHT, 14.0, ink, "Next variant", |s, _| s.variant = (s.variant + 1) % N));
    row().pin(None, None, Some(16.0), Some(16.0)).child(pill)
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = cx.system_dark();
    let t = tok::theme(dark);
    let accent = cx.accent();
    let body = match s.variant {
        1 => variant_b(s, cx, &t, accent),
        2 => variant_c(s, cx, &t, accent),
        3 => variant_a2(s, cx, &t, accent),
        _ => variant_a(s, cx, &t, accent),
    };
    el().w_full().h_full().child(body).child(switcher(s))
}

fn on_key(s: &mut State, ev: &KeyEvent, _: &mut Tx) -> bool {
    let primary = ev.mods.cmd || ev.mods.ctrl;
    match &ev.key {
        Key::Text(k) if k == "]" => { s.variant = (s.variant + 1) % N; true }
        Key::Text(k) if k == "[" => { s.variant = (s.variant + N - 1) % N; true }
        Key::Text(k) if primary && k.eq_ignore_ascii_case("f") => {
            match s.variant { 0 => s.tab = Tab::Library, 2 => s.palette = true, 3 => { s.show_library = true; s.tab = Tab::Library; s.query = "rad"; } _ => {} }
            true
        }
        Key::Text(k) if primary && k == "1" && s.variant == 3 => { s.show_queue = !s.show_queue; true }
        Key::Text(k) if primary && k == "2" && s.variant == 3 => { s.show_library = !s.show_library; true }
        Key::Text(k) if k == " " => { s.playing = !s.playing; true }
        Key::Escape => { s.palette = false; true }
        _ => false,
    }
}

fn main() {
    let first = state().variant;
    App::new(AppSpec::<State> {
        scenes: &[
            ("a", |s| s.variant = 0),
            ("a-library", |s| { s.variant = 0; s.tab = Tab::Library; s.artist = Some(3); s.album = Some(0); }),
            ("b", |s| { s.variant = 1; s.artist = Some(3); s.album = Some(0); }),
            ("c", |s| s.variant = 2),
            ("c-palette", |s| { s.variant = 2; s.palette = true; }),
            ("a2-tabbed", |s| { s.variant = 3; }),
            ("a2-stacked", |s| { s.variant = 3; s.stacked = true; s.artist = None; s.album = None; }),
            ("a2-search", |s| { s.variant = 3; s.tab = Tab::Library; s.query = "rad"; }),
            ("a2-library-top", |s| { s.variant = 3; s.tab = Tab::Library; s.artist = None; s.album = None; }),
            ("a2-mini", |s| { s.variant = 3; s.show_queue = false; s.show_library = false; }),
            ("a2-empty", |s| { s.variant = 3; s.queue.clear(); s.current = 0; }),
        ],
        on_key: Some(on_key),
        ..AppSpec::new("Rejive", SIZES[first], state, view)
    })
    .titlebar(Titlebar::new(TITLEBAR_H))
    .run();
}
