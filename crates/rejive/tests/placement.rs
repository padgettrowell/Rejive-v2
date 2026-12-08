//! Restoring the window's placement only where it can still be seen and grabbed
//! (spec §5.5). Screens and placements are in logical points.

use rejive::layout::{Placement, restore_placement};

fn rect(x: f64, y: f64, width: f64, height: f64) -> Placement {
    Placement {
        x,
        y,
        width,
        height,
    }
}

/// A laptop screen, and a second one to its right.
const LAPTOP: Placement = Placement {
    x: 0.0,
    y: 0.0,
    width: 1512.0,
    height: 982.0,
};
const MONITOR: Placement = Placement {
    x: 1512.0,
    y: 0.0,
    width: 2560.0,
    height: 1440.0,
};

#[test]
fn a_window_on_a_connected_screen_goes_back_where_it_was() {
    let on_laptop = rect(100.0, 100.0, 340.0, 480.0);
    let on_monitor = rect(2000.0, 300.0, 340.0, 480.0);
    assert_eq!(
        restore_placement(Some(on_laptop), &[LAPTOP, MONITOR]),
        Some(on_laptop)
    );
    assert_eq!(
        restore_placement(Some(on_monitor), &[LAPTOP, MONITOR]),
        Some(on_monitor)
    );
}

#[test]
fn a_window_on_a_screen_that_has_gone_is_not_restored() {
    let on_monitor = rect(2000.0, 300.0, 340.0, 480.0);
    assert_eq!(restore_placement(Some(on_monitor), &[LAPTOP]), None);
}

#[test]
fn a_window_hanging_off_the_edge_is_restored_while_its_top_can_be_grabbed() {
    let mostly_off = rect(1300.0, 700.0, 340.0, 480.0);
    assert_eq!(
        restore_placement(Some(mostly_off), &[LAPTOP]),
        Some(mostly_off)
    );

    let top_above_the_screen = rect(100.0, -200.0, 340.0, 480.0);
    assert_eq!(
        restore_placement(Some(top_above_the_screen), &[LAPTOP]),
        None
    );

    let a_sliver_showing = rect(1480.0, 100.0, 340.0, 480.0);
    assert_eq!(restore_placement(Some(a_sliver_showing), &[LAPTOP]), None);
}

#[test]
fn nothing_saved_means_nothing_to_restore() {
    assert_eq!(restore_placement(None, &[LAPTOP]), None);
}
