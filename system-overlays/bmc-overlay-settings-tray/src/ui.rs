// Copyright (C) 2026  Braiins Forge s.r.o.
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.
//
// Braiins Systems s.r.o. and Braiins Forge s.r.o. each reserve the right
// to grant any party a license to this program, or any part thereof,
// under any terms, and such a grant shall be considered distinct from
// the grant above.

//! Pure UI-tree construction for the settings overlay. Builds a
//! `bmc_render::tree::Node` the GPU renderer lays out and paints. Kept free
//! of host/GL imports so it compiles and unit-tests on the host.

pub mod main_page;
mod parts;
pub mod settings;

#[cfg(test)]
mod test_support;

/// Stable touch key for the night-mode tap toggle.
pub const NIGHT_MODE_KEY: &str = "night_mode";

/// Stable touch key for the close (dismiss) button.
pub const CLOSE_KEY: &str = "close";

/// Stable touch key for the brightness slider drag.
pub const BRIGHTNESS_SLIDER_KEY: &str = "brightness_slider";

/// Brightness floor: below this the panel is too dark to find the control
/// that would undo it, so neither the step buttons nor the slider go lower.
pub const MIN_BRIGHTNESS: u8 = 10;

/// Percentage points between the slider's stops. Every drag frame reports
/// a position, so the value has to land on a grid: without one a single sweep
/// would queue a `SetBrightness` per frame, and each of those rewrites
/// the config file on flash.
const BRIGHTNESS_GRID: u8 = 5;

/// Stops between the floor and full brightness, the floor not counted.
const BRIGHTNESS_STOPS: u8 = 18;

const _: () = assert!(
    MIN_BRIGHTNESS + BRIGHTNESS_STOPS * BRIGHTNESS_GRID == 100,
    "BUG: the slider's stops must land on full brightness exactly",
);

/// Where the thumb sits for `percent`. The track spans the floor to full
/// rather than zero to full, so its left end is the dimmest the panel goes
/// and no part of the track is dead.
#[must_use]
pub fn brightness_fraction(percent: u8) -> f32 {
    let span = f32::from(100 - MIN_BRIGHTNESS);
    f32::from(percent.clamp(MIN_BRIGHTNESS, 100) - MIN_BRIGHTNESS) / span
}

/// The brightness a thumb dragged to `fraction` asks for,
/// snapped to [`BRIGHTNESS_GRID`]. Inverse of [`brightness_fraction`].
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a rounded 0..=1 fraction scaled by the stop count is a small count"
)]
pub fn brightness_from_fraction(fraction: f32) -> u8 {
    let stop = (fraction.clamp(0.0, 1.0) * f32::from(BRIGHTNESS_STOPS)).round() as u8;
    MIN_BRIGHTNESS + stop * BRIGHTNESS_GRID
}

/// Percentage points between the volume slider's stops, for the same reason as [`BRIGHTNESS_GRID`].
const VOLUME_GRID: u8 = 5;

/// Stops between silence and full volume, silence not counted.
const VOLUME_STOPS: u8 = 20;

const _: () = assert!(
    VOLUME_STOPS * VOLUME_GRID == 100,
    "BUG: the volume slider's stops must land on full volume exactly",
);

/// The volume a thumb dragged to `fraction` asks for, snapped to [`VOLUME_GRID`].
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a rounded 0..=1 fraction scaled by the stop count is a small count"
)]
pub fn volume_from_fraction(fraction: f32) -> u8 {
    let stop = (fraction.clamp(0.0, 1.0) * f32::from(VOLUME_STOPS)).round() as u8;
    stop * VOLUME_GRID
}

const NO_DATA_PLACEHOLDER: &str = "---";

/// What the device is online through, as the main page and Settings show it.
#[derive(Debug, Clone, Copy)]
pub enum WifiView<'a> {
    /// Normal mode: the station's network.
    Idle,
    /// Setup mode: the setup network, behind a SETUP badge.
    Setup { ap_ssid: &'a str },
    /// The cable carries the uplink.
    Cable,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The track's ends are the floor and full brightness, so a thumb at
    /// either end is at a reachable value and no stretch of track is dead.
    #[test]
    fn the_slider_track_spans_the_floor_to_full() {
        assert!(brightness_fraction(MIN_BRIGHTNESS).abs() < f32::EPSILON);
        assert!((brightness_fraction(100) - 1.0).abs() < f32::EPSILON);
        assert_eq!(brightness_from_fraction(0.0), MIN_BRIGHTNESS);
        assert_eq!(brightness_from_fraction(1.0), 100);
    }

    #[test]
    fn brightness_below_the_floor_reads_as_the_floor() {
        assert!(brightness_fraction(0).abs() < f32::EPSILON);
        assert!(brightness_fraction(5).abs() < f32::EPSILON);
    }

    #[test]
    fn a_dragged_fraction_snaps_to_the_grid() {
        for fraction in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let value = brightness_from_fraction(fraction);
            assert_eq!(
                value % BRIGHTNESS_GRID,
                0,
                "{fraction} gave {value}, which is off the grid"
            );
        }
        assert_eq!(brightness_from_fraction(0.5), 55);
    }

    /// Every stop the slider can produce maps back to the fraction that
    /// produced it, so reading a value and dragging to it agree.
    #[test]
    fn every_stop_round_trips_through_the_fraction() {
        let mut stop = MIN_BRIGHTNESS;
        while stop <= 100 {
            assert_eq!(
                brightness_from_fraction(brightness_fraction(stop)),
                stop,
                "stop {stop} did not survive the round trip"
            );
            stop += BRIGHTNESS_GRID;
        }
    }

    #[test]
    fn a_fraction_past_either_end_clamps() {
        assert_eq!(brightness_from_fraction(-0.4), MIN_BRIGHTNESS);
        assert_eq!(brightness_from_fraction(1.7), 100);
    }
}
