//! The window's layout, restored at launch (spec §5.5): where the window is,
//! which panels show and how they're arranged.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use rejive_library::Saver;

/// How the Queue and Library panels share the space below the Player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Arrangement {
    /// One at a time, with tabs.
    #[default]
    Tabbed,
    /// The Queue above the Library, with a splitter between them.
    Stacked,
}

/// The window's frame, in logical points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub queue: bool,
    pub library: bool,
    pub arrangement: Arrangement,
    /// Stacked: the Queue's share of the panels' height, 0.0 to 1.0.
    pub splitter: f32,
    pub always_on_top: bool,
    /// Where the window was; `None` until it's first moved or resized.
    pub placement: Option<Placement>,
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            queue: true,
            library: true,
            arrangement: Arrangement::Tabbed,
            splitter: 0.5,
            always_on_top: false,
            placement: None,
        }
    }
}

impl Layout {
    /// Both panels hidden: the window is just the Player.
    pub fn is_mini(&self) -> bool {
        !self.queue && !self.library
    }

    /// The window was moved or resized to `frame`. The mini player's own
    /// height isn't kept: the window returns to its full height when a panel
    /// is shown, including after a relaunch.
    pub fn moved_to(&mut self, frame: Placement) {
        let full_height = self.placement.map(|p| p.height);
        self.placement = Some(match full_height {
            Some(height) if self.is_mini() => Placement { height, ..frame },
            _ => frame,
        });
    }
}

/// Where the layout is kept between launches: the database
/// ([`SettingsLayoutStore`]), or memory in tests ([`MemoryLayoutStore`]).
pub trait LayoutStore: Send {
    fn load(&self) -> Option<Layout>;
    fn save(&mut self, layout: &Layout);
}

/// A layout kept in memory. Clones share it, so a test can read what was saved.
#[derive(Clone, Default)]
pub struct MemoryLayoutStore(Arc<Mutex<Option<Layout>>>);

impl MemoryLayoutStore {
    /// The layout last saved.
    pub fn saved(&self) -> Option<Layout> {
        self.0.lock().unwrap().clone()
    }
}

impl LayoutStore for MemoryLayoutStore {
    fn load(&self) -> Option<Layout> {
        self.saved()
    }

    fn save(&mut self, layout: &Layout) {
        *self.0.lock().unwrap() = Some(layout.clone());
    }
}

/// The layout as `setting` rows (spec §5.3), read once at launch and saved
/// through the writer as it changes.
pub struct SettingsLayoutStore {
    loaded: Option<Layout>,
    saver: Saver,
}

const QUEUE: &str = "window.queue";
const LIBRARY: &str = "window.library";
const ARRANGEMENT: &str = "window.arrangement";
const SPLITTER: &str = "window.splitter";
const ALWAYS_ON_TOP: &str = "always_on_top";
const X: &str = "window.x";
const Y: &str = "window.y";
const WIDTH: &str = "window.width";
const HEIGHT: &str = "window.height";

impl SettingsLayoutStore {
    /// The store over `settings`, as read at launch. A row that's missing or
    /// unreadable falls back to its default.
    pub fn new(settings: &HashMap<String, String>, saver: Saver) -> Self {
        fn parse<T: FromStr>(settings: &HashMap<String, String>, key: &str) -> Option<T> {
            settings.get(key)?.parse().ok()
        }
        let read = |key: &str| settings.get(key).map(String::as_str);
        let parse_or = |key: &str, default: bool| parse(settings, key).unwrap_or(default);
        let float = |key: &str| parse::<f64>(settings, key);
        let defaults = Layout::default();
        let loaded = read(QUEUE).map(|_| Layout {
            queue: parse_or(QUEUE, defaults.queue),
            library: parse_or(LIBRARY, defaults.library),
            arrangement: match read(ARRANGEMENT) {
                Some("stacked") => Arrangement::Stacked,
                _ => Arrangement::Tabbed,
            },
            splitter: parse::<f32>(settings, SPLITTER)
                .filter(|s| (0.0..=1.0).contains(s))
                .unwrap_or(defaults.splitter),
            always_on_top: parse_or(ALWAYS_ON_TOP, defaults.always_on_top),
            placement: (|| {
                Some(Placement {
                    x: float(X)?,
                    y: float(Y)?,
                    width: float(WIDTH)?,
                    height: float(HEIGHT)?,
                })
            })(),
        });
        SettingsLayoutStore { loaded, saver }
    }
}

impl LayoutStore for SettingsLayoutStore {
    fn load(&self) -> Option<Layout> {
        self.loaded.clone()
    }

    fn save(&mut self, layout: &Layout) {
        let arrangement = match layout.arrangement {
            Arrangement::Tabbed => "tabbed",
            Arrangement::Stacked => "stacked",
        };
        let mut rows = vec![
            (QUEUE, layout.queue.to_string()),
            (LIBRARY, layout.library.to_string()),
            (ARRANGEMENT, arrangement.to_string()),
            (SPLITTER, layout.splitter.to_string()),
            (ALWAYS_ON_TOP, layout.always_on_top.to_string()),
        ];
        if let Some(p) = layout.placement {
            rows.extend([
                (X, p.x.to_string()),
                (Y, p.y.to_string()),
                (WIDTH, p.width.to_string()),
                (HEIGHT, p.height.to_string()),
            ]);
        }
        self.saver
            .set_settings(rows.iter().map(|(k, v)| (*k, v.as_str())));
        self.loaded = Some(layout.clone());
    }
}

/// How much of the window's top edge must be on a screen for it to be restored
/// there: enough to see it and drag it back.
const GRAB_WIDTH: f64 = 100.0;
const GRAB_HEIGHT: f64 = 30.0;

/// The saved placement, if the window would still be on a connected screen
/// (spec §5.5); otherwise `None`, and the window opens centred. Its top band is
/// what counts: a window can hang off the edge while that can still be grabbed.
pub fn restore_placement(saved: Option<Placement>, screens: &[Placement]) -> Option<Placement> {
    let saved = saved?;
    let band = Placement {
        height: GRAB_HEIGHT,
        ..saved
    };
    screens
        .iter()
        .any(|screen| {
            let w = overlap(band.x, band.width, screen.x, screen.width);
            let h = overlap(band.y, band.height, screen.y, screen.height);
            w >= GRAB_WIDTH && h >= GRAB_HEIGHT
        })
        .then_some(saved)
}

/// How far two spans, each a start and a length, overlap.
fn overlap(a: f64, a_len: f64, b: f64, b_len: f64) -> f64 {
    ((a + a_len).min(b + b_len) - a.max(b)).max(0.0)
}

/// `frame` moved up, if need be, so its bottom is on the screen it's on (the
/// one its top band overlaps most); a window taller than that screen keeps its
/// top on it. `screens` are the usable areas, without the Dock or taskbar.
pub fn fit_on_screen(frame: Placement, screens: &[Placement]) -> Placement {
    let band_overlap = |s: &Placement| {
        overlap(frame.x, frame.width, s.x, s.width) * overlap(frame.y, GRAB_HEIGHT, s.y, s.height)
    };
    let Some(screen) = screens
        .iter()
        .filter(|s| band_overlap(s) > 0.0)
        .max_by(|a, b| band_overlap(a).total_cmp(&band_overlap(b)))
    else {
        return frame;
    };
    let bottom = screen.y + screen.height;
    if frame.y + frame.height <= bottom {
        return frame;
    }
    Placement {
        y: (bottom - frame.height).max(screen.y),
        ..frame
    }
}
