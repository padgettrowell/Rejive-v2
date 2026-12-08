//! Restoring the window's placement only where it can still be seen and grabbed
//! (spec §5.5). Screens and placements are in logical points.

use rejive::layout::{Layout, Placement, fit_on_screen, restore_placement};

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

#[test]
fn moving_the_mini_player_saves_where_it_is_and_keeps_the_size_to_return_to() {
    let mut layout = Layout {
        queue: false,
        library: false,
        placement: Some(Placement {
            x: 697.0,
            y: 165.0,
            width: 340.0,
            height: 725.0,
        }),
        ..Layout::default()
    };
    // Docked at the bottom of the laptop's screen, at the mini player's height.
    layout.moved_to(Placement {
        x: 600.0,
        y: 680.0,
        width: 340.0,
        height: 296.0,
    });
    assert_eq!(
        layout.placement,
        Some(Placement {
            x: 600.0,
            y: 680.0,
            width: 340.0,
            height: 725.0
        })
    );
}

#[test]
fn moving_the_full_window_saves_its_frame() {
    let mut layout = Layout::default();
    let frame = Placement {
        x: 10.0,
        y: 20.0,
        width: 400.0,
        height: 600.0,
    };
    layout.moved_to(frame);
    assert_eq!(layout.placement, Some(frame));
}

#[test]
fn a_window_growing_past_the_bottom_of_its_screen_moves_up_to_fit() {
    // The mini player docked at the bottom grows back to its full 725.
    let grown = rect(600.0, 680.0, 340.0, 725.0);
    assert_eq!(
        fit_on_screen(grown, &[LAPTOP, MONITOR]),
        rect(600.0, 982.0 - 725.0, 340.0, 725.0)
    );
}

#[test]
fn a_window_that_fits_stays_where_it_is() {
    let frame = rect(100.0, 100.0, 340.0, 725.0);
    assert_eq!(fit_on_screen(frame, &[LAPTOP, MONITOR]), frame);
}

#[test]
fn a_window_taller_than_its_screen_keeps_its_top_on_the_screen() {
    let tall = rect(100.0, 500.0, 340.0, 1200.0);
    assert_eq!(fit_on_screen(tall, &[LAPTOP]).y, 0.0);
}

#[test]
fn a_window_fits_on_the_screen_it_is_on() {
    let grown = rect(2000.0, 1300.0, 340.0, 725.0);
    assert_eq!(fit_on_screen(grown, &[LAPTOP, MONITOR]).y, 1440.0 - 725.0);
}
