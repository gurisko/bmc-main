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

use super::*;
use crate::slider_value::SEND_INTERVAL;
use crate::*;

fn brightness_drag(fraction: f32) -> TrayInput {
    TrayInput {
        brightness_drag: Some(fraction),
        ..Default::default()
    }
}

/// A held finger reports a position every frame, and every write rewrites
/// the config file on flash. Only a frame reaching a new stop may write.
#[test]
fn a_brightness_drag_writes_once_per_stop_it_reaches() {
    let t0 = Instant::now();
    let mut overlay = SettingsTrayOverlay::new(None, t0);
    overlay.brightness.value = 50;
    for _ in 0..10 {
        overlay.apply_input(brightness_drag(0.45), t0);
    }
    assert!(
        overlay.drain_settings_requests().is_empty(),
        "ten frames inside one stop must not queue a write"
    );
    overlay.apply_input(brightness_drag(0.5), t0);
    overlay.apply_input(brightness_drag(0.5), t0);
    assert_eq!(
        overlay.drain_settings_requests(),
        vec![SettingsRequest::SetBrightness(55)],
        "reaching a stop writes once, holding there writes no more"
    );
    assert_eq!(overlay.brightness.value, 55);
}

/// A finger resting on the boundary between two stops
/// rounds to a different one every frame. The value may flap; the requests may not.
#[test]
fn a_flapping_drag_sends_at_most_one_request_per_interval() {
    let t0 = Instant::now();
    let mut overlay = SettingsTrayOverlay::new(None, t0);
    overlay.brightness.value = 50;
    let frames = 30;
    for frame in 0..=frames {
        let fraction = if frame % 2 == 0 { 0.5 } else { 0.45 };
        overlay.apply_input(brightness_drag(fraction), t0 + FRAME * frame);
    }
    let sent = overlay.drain_settings_requests().len();
    let span = FRAME * frames;
    #[expect(
        clippy::integer_division,
        reason = "whole intervals elapsed, plus the send at the first frame"
    )]
    let most = 1 + span.as_millis() / SEND_INTERVAL.as_millis();
    assert!(
        (2..=most).contains(&(sent as u128)),
        "{sent} requests over {span:?}: the throttle allows {most} and must let some through"
    );
}

#[test]
fn lifting_the_finger_sends_the_stop_it_left_on() {
    let t0 = Instant::now();
    let mut overlay = SettingsTrayOverlay::new(None, t0);
    overlay.brightness.value = 50;
    overlay.apply_input(brightness_drag(0.5), t0);
    overlay.apply_input(brightness_drag(0.55), t0 + FRAME);
    assert_eq!(
        overlay.drain_settings_requests(),
        vec![SettingsRequest::SetBrightness(55)],
        "the second stop is held back by the throttle"
    );
    overlay.on_touch_at(TouchEvent::Up { id: 0 }, t0 + 2 * FRAME);
    assert_eq!(
        overlay.drain_settings_requests(),
        vec![SettingsRequest::SetBrightness(60)],
        "the release sends it without waiting"
    );
    assert_eq!(overlay.brightness.value, 60);
}

/// A finger that stops moving raises no touch event and no render,
/// so the held-back stop has to go out on a tick, and the tick has to come.
#[test]
fn a_still_finger_gets_its_stop_on_the_tick_it_comes_due() {
    let t0 = Instant::now();
    let mut overlay = SettingsTrayOverlay::new(None, t0);
    overlay.env = Box::new(NoNetworkEnv);
    overlay.brightness.value = 50;
    overlay.apply_input(brightness_drag(0.5), t0);
    overlay.apply_input(brightness_drag(0.55), t0 + FRAME);
    let _ = overlay.drain_settings_requests();

    let early = t0 + SEND_INTERVAL / 2;
    let outcome = overlay.tick(early);
    assert!(overlay.drain_settings_requests().is_empty(), "not due yet");
    assert!(
        outcome
            .next_wake
            .is_some_and(|wake| wake <= t0 + SEND_INTERVAL),
        "the tick must wake by the time the stop comes due: {outcome:?}"
    );

    let _ = overlay.tick(t0 + SEND_INTERVAL);
    assert_eq!(
        overlay.drain_settings_requests(),
        vec![SettingsRequest::SetBrightness(60)]
    );
}

#[test]
fn dragging_to_the_left_end_stops_at_the_floor() {
    let t0 = Instant::now();
    let mut overlay = SettingsTrayOverlay::new(None, t0);
    overlay.brightness.value = 50;
    overlay.apply_input(brightness_drag(0.0), t0);
    assert_eq!(overlay.brightness.value, ui::MIN_BRIGHTNESS);
    assert_eq!(
        overlay.drain_settings_requests(),
        vec![SettingsRequest::SetBrightness(ui::MIN_BRIGHTNESS)]
    );
}

#[test]
fn a_drag_holds_the_echo_off_the_way_a_tap_does() {
    let t0 = Instant::now();
    let mut overlay = SettingsTrayOverlay::new(None, t0);
    overlay.brightness.value = 50;
    overlay.apply_input(brightness_drag(1.0), t0);
    overlay.on_brightness_at(50, t0 + Duration::from_millis(100));
    assert_eq!(
        overlay.brightness.value, 100,
        "the echo of the value we replaced must not snap the thumb back"
    );
}

#[test]
fn close_tap_starts_the_dismiss_slide_next_tick() {
    let now = Instant::now();
    let mut overlay = SettingsTrayOverlay::new(None, now);
    overlay.apply_input(
        TrayInput {
            close_tapped: true,
            ..Default::default()
        },
        now,
    );
    let outcome = overlay.tick(now + Duration::from_millis(1));
    assert!(overlay.slide.is_dismissing());
    assert!(
        outcome.visible,
        "the surface stays mapped while sliding out"
    );
}

#[test]
fn held_finger_defers_inactivity_dismiss_until_release() {
    let t0 = Instant::now();
    let mut overlay = SettingsTrayOverlay::new(None, t0);

    // Finger down, then held perfectly still: libinput emits no further
    // touch events, so on_touch never runs again to refresh the timer.
    overlay.on_touch_at(
        TouchEvent::Down {
            id: 0,
            x: 120.0,
            y: 300.0,
        },
        t0,
    );

    // A tick well past the inactivity timeout must not dismiss while the
    // finger is still down — the in-progress touch counts as activity.
    let _ = overlay.tick(t0 + INACTIVITY_TIMEOUT + Duration::from_secs(5));
    assert!(
        !overlay.slide.is_dismissing(),
        "the tray must not dismiss out from under a held finger"
    );

    // Release in place (no swipe): the touch ends and the timeout starts
    // counting fresh from finger-up.
    let released = t0 + INACTIVITY_TIMEOUT + Duration::from_secs(5);
    overlay.on_touch_at(TouchEvent::Up { id: 0 }, released);
    let _ = overlay.tick(released + Duration::from_millis(1));
    assert!(
        !overlay.slide.is_dismissing(),
        "the inactivity window restarts from finger-up"
    );

    // Once the window elapses after release, the tray dismisses as before.
    let _ = overlay.tick(released + INACTIVITY_TIMEOUT + Duration::from_millis(1));
    assert!(
        overlay.slide.is_dismissing(),
        "the tray still auto-dismisses once idle after the touch ends"
    );
}

#[test]
fn a_reconfigure_awaiting_its_outcome_keeps_the_tray_up_to_show_a_failure() {
    let t0 = Instant::now();
    let mut overlay = SettingsTrayOverlay::new(None, t0);
    overlay.button = ButtonState::Pending { since: t0 };

    let _ = overlay.tick(t0 + INACTIVITY_TIMEOUT + Duration::from_secs(1));
    assert!(
        !overlay.slide.is_dismissing(),
        "the tray must not close while the AP may still come up"
    );

    let failed = t0 + fsm::RECONFIGURE_TIMEOUT;
    let _ = overlay.tick(failed);
    assert_eq!(
        overlay.button,
        ButtonState::Idle {
            error_since: Some(failed)
        }
    );
    assert!(
        !overlay.slide.is_dismissing(),
        "the failure must stay on screen"
    );

    let cleared = failed + fsm::ERROR_DISPLAY;
    let _ = overlay.tick(cleared);
    assert!(!overlay.awaiting_outcome());
    let _ = overlay.tick(failed + INACTIVITY_TIMEOUT + Duration::from_millis(1));
    assert!(
        overlay.slide.is_dismissing(),
        "the inactivity window counts from the failure clearing"
    );
}

#[test]
fn cancelled_touch_still_auto_dismisses() {
    let t0 = Instant::now();
    let mut overlay = SettingsTrayOverlay::new(None, t0);

    // Finger down, then the compositor cancels the sequence (no Up): the
    // Cancel arm must clear touch_track, otherwise the leaked Some would
    // refresh last_interaction every tick and the tray never dismisses.
    overlay.on_touch_at(
        TouchEvent::Down {
            id: 0,
            x: 120.0,
            y: 300.0,
        },
        t0,
    );
    overlay.on_touch_at(TouchEvent::Cancel, t0 + Duration::from_millis(1));

    // With the track cleared, the inactivity window elapses and dismisses.
    let _ = overlay.tick(t0 + INACTIVITY_TIMEOUT + Duration::from_millis(1));
    assert!(
        overlay.slide.is_dismissing(),
        "a cancelled touch must not wedge the inactivity timer open"
    );
}
