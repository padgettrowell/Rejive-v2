//! The window's layout, restored at launch (spec §5.5): where the window is,
//! which panels show and how they're arranged.

use std::sync::{Arc, Mutex};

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
}

/// Where the layout is kept between launches. Persistence foundation puts it
/// in the database; until then it's [`MemoryLayoutStore`].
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
