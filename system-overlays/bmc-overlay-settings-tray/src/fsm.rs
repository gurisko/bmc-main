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

//! Pure state machines for the requests a Settings question confirms:
//! Wi-Fi reconfiguration (with a completion event) and restart.
//! Kept GPU-free so the timeout edges are unit-testable.

use std::time::{Duration, Instant};

/// Max wait after firing reconfigure before giving up and showing the error.
/// bmc confirms only once the setup AP is up, and it keeps trying for about 24 s:
/// the AP activation wait polls 20 × 1 s (`ATTEMPTS_TO_ACTIVATE_AP` in bmc-net-drv),
/// then the SSID lookup retries 4 × 1 s (`SETUP_AP_SSID_ATTEMPTS` in bmc).
/// 30 s is bmc's own setup-AP window (`SETUP_AP_WINDOW`),
/// so the tray gives up only after bmc has.
pub(crate) const RECONFIGURE_TIMEOUT: Duration = Duration::from_secs(30);
/// Max wait after firing restart before giving up and showing the error.
pub(crate) const RESTART_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the transient failure message stays up.
pub(crate) const ERROR_DISPLAY: Duration = Duration::from_secs(3);

/// State machine for WiFi reconfiguration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonState {
    Idle { error_since: Option<Instant> },
    Pending { since: Instant },
    Active,
}

impl Default for ButtonState {
    fn default() -> Self {
        ButtonState::Idle { error_since: None }
    }
}

/// Side effect the reconfigure FSM asks the caller to perform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsmAction {
    None,
    SendReconfigure,
}

impl ButtonState {
    /// Advance on a timer tick.
    pub fn tick(&mut self, now: Instant) {
        *self = match *self {
            ButtonState::Idle { error_since } => ButtonState::Idle {
                // Clear the transient error once it has been shown long enough.
                error_since: error_since.filter(|t| now.duration_since(*t) < ERROR_DISPLAY),
            },
            ButtonState::Pending { since } if now.duration_since(since) >= RECONFIGURE_TIMEOUT => {
                ButtonState::Idle {
                    error_since: Some(now),
                }
            }
            state @ (ButtonState::Pending { .. } | ButtonState::Active) => state,
        };
    }

    /// Setup confirmed in a question: at rest, or retried after a failure,
    /// the request goes out at once.
    pub fn confirm(&mut self, now: Instant) -> FsmAction {
        match *self {
            ButtonState::Idle { .. } => {
                *self = ButtonState::Pending { since: now };
                FsmAction::SendReconfigure
            }
            ButtonState::Pending { .. } | ButtonState::Active => FsmAction::None,
        }
    }

    /// Advance on a wifi_ap event. `active` is whether setup mode is on.
    pub fn on_wifi_ap(&mut self, active: bool) {
        *self = if active {
            ButtonState::Active
        } else {
            match *self {
                ButtonState::Active | ButtonState::Pending { .. } => ButtonState::default(),
                ButtonState::Idle { .. } => *self,
            }
        };
    }

    /// When the state next changes on its own.
    #[must_use]
    pub fn next_edge(self) -> Option<Instant> {
        match self {
            ButtonState::Idle {
                error_since: Some(since),
            } => Some(since + ERROR_DISPLAY),
            ButtonState::Pending { since } => Some(since + RECONFIGURE_TIMEOUT),
            ButtonState::Idle { error_since: None } | ButtonState::Active => None,
        }
    }

    /// Whether nothing is out or showing: at rest, or while setup mode runs.
    #[must_use]
    pub fn at_rest(self) -> bool {
        matches!(
            self,
            ButtonState::Idle { error_since: None } | ButtonState::Active
        )
    }
}

/// State machine for restart. Restart is relay-routed so bmc can decline it
/// (e.g. during an upgrade); a decline or a pending timeout surfaces as a
/// transient message before snapping back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartState {
    Idle { message_since: Option<Instant> },
    Pending { since: Instant },
}

impl Default for RestartState {
    fn default() -> Self {
        RestartState::Idle {
            message_since: None,
        }
    }
}

/// Side effect the restart FSM asks the caller to perform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartAction {
    None,
    SendRestart,
}

impl RestartState {
    /// Advance on a timer tick. On success no event ever arrives — the
    /// device reboots and the overlay dies in Pending.
    pub fn tick(&mut self, now: Instant) {
        *self = match *self {
            RestartState::Idle { message_since } => RestartState::Idle {
                message_since: message_since.filter(|t| now.duration_since(*t) < ERROR_DISPLAY),
            },
            RestartState::Pending { since } if now.duration_since(since) >= RESTART_TIMEOUT => {
                RestartState::Idle {
                    message_since: Some(now),
                }
            }
            state @ RestartState::Pending { .. } => state,
        };
    }

    /// A restart confirmed in a question: at rest, or retried after a failure,
    /// the request goes out at once.
    pub fn confirm(&mut self, now: Instant) -> RestartAction {
        match *self {
            RestartState::Idle { .. } => {
                *self = RestartState::Pending { since: now };
                RestartAction::SendRestart
            }
            RestartState::Pending { .. } => RestartAction::None,
        }
    }

    /// A restart_declined event arrived: surface the reason.
    pub fn on_declined(&mut self, now: Instant) {
        *self = RestartState::Idle {
            message_since: Some(now),
        };
    }

    /// Whether the transient decline/timeout message is currently shown.
    #[must_use]
    pub fn shows_message(self) -> bool {
        matches!(
            self,
            RestartState::Idle {
                message_since: Some(_)
            }
        )
    }

    /// When the state next changes on its own.
    #[must_use]
    pub fn next_edge(self) -> Option<Instant> {
        match self {
            RestartState::Idle {
                message_since: Some(since),
            } => Some(since + ERROR_DISPLAY),
            RestartState::Pending { since } => Some(since + RESTART_TIMEOUT),
            RestartState::Idle {
                message_since: None,
            } => None,
        }
    }

    /// Whether nothing is out or showing.
    #[must_use]
    pub fn at_rest(self) -> bool {
        self == RestartState::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn pending_reconfigure(t0: Instant) -> ButtonState {
        let mut b = ButtonState::default();
        assert_eq!(b.confirm(t0), FsmAction::SendReconfigure);
        b
    }

    fn pending_restart(t0: Instant) -> RestartState {
        let mut r = RestartState::default();
        assert_eq!(r.confirm(t0), RestartAction::SendRestart);
        r
    }

    #[test]
    fn a_pending_reconfigure_sends_once() {
        let t0 = Instant::now();
        let mut b = pending_reconfigure(t0);
        assert_eq!(b.confirm(t0 + Duration::from_secs(1)), FsmAction::None);
    }

    #[test]
    fn pending_times_out_to_error() {
        let t0 = Instant::now();
        let mut b = pending_reconfigure(t0);
        b.tick(t0 + RECONFIGURE_TIMEOUT.saturating_sub(Duration::from_millis(1)));
        assert!(
            matches!(b, ButtonState::Pending { .. }),
            "bmc may still be bringing the AP up"
        );
        b.tick(t0 + RECONFIGURE_TIMEOUT);
        assert!(matches!(
            b,
            ButtonState::Idle {
                error_since: Some(_)
            }
        ));
    }

    #[test]
    fn a_failed_reconfigure_can_be_retried_at_once() {
        let t0 = Instant::now();
        let mut b = pending_reconfigure(t0);
        let timed_out = t0 + RECONFIGURE_TIMEOUT;
        b.tick(timed_out);
        assert_eq!(b.confirm(timed_out), FsmAction::SendReconfigure);
    }

    #[test]
    fn wifi_ap_active_moves_pending_to_active() {
        let t0 = Instant::now();
        let mut b = pending_reconfigure(t0);
        b.on_wifi_ap(true);
        assert!(matches!(b, ButtonState::Active));
        b.on_wifi_ap(false);
        b.tick(t0 + Duration::from_secs(6));
        assert!(matches!(b, ButtonState::Idle { .. }));
    }

    #[test]
    fn a_pending_restart_sends_once() {
        let t0 = Instant::now();
        let mut r = pending_restart(t0);
        assert_eq!(r.confirm(t0 + Duration::from_secs(1)), RestartAction::None);
    }

    #[test]
    fn restart_declined_shows_message_then_idles() {
        let t0 = Instant::now();
        let mut r = pending_restart(t0);
        r.on_declined(t0 + Duration::from_secs(1));
        assert!(r.shows_message(), "a decline must surface its reason");
        r.tick(t0 + Duration::from_secs(5)); // past ERROR_DISPLAY
        assert!(!r.shows_message());
        assert!(r.at_rest());
    }

    #[test]
    fn restart_pending_times_out_to_message() {
        let t0 = Instant::now();
        let mut r = pending_restart(t0);
        r.tick(t0 + RESTART_TIMEOUT);
        assert!(r.shows_message());
    }

    #[test]
    fn reconfigure_is_at_rest_only_when_nothing_is_out_or_showing() {
        let t0 = Instant::now();
        let mut b = ButtonState::default();
        assert!(b.at_rest());
        b.confirm(t0);
        assert!(!b.at_rest(), "pending");
        let timed_out = t0 + RECONFIGURE_TIMEOUT;
        b.tick(timed_out);
        assert!(!b.at_rest(), "failed");
        b.on_wifi_ap(true);
        assert!(b.at_rest(), "setup mode runs");
    }

    #[test]
    fn restart_is_at_rest_only_when_nothing_is_out_or_showing() {
        let t0 = Instant::now();
        let mut r = RestartState::default();
        assert!(r.at_rest());
        r.confirm(t0);
        assert!(!r.at_rest(), "pending");
        r.on_declined(t0);
        assert!(!r.at_rest(), "declined");
    }

    #[test]
    fn each_timed_button_state_names_its_next_edge() {
        let t0 = Instant::now();
        assert_eq!(ButtonState::default().next_edge(), None);
        assert_eq!(
            ButtonState::Pending { since: t0 }.next_edge(),
            Some(t0 + RECONFIGURE_TIMEOUT)
        );
        assert_eq!(
            ButtonState::Idle {
                error_since: Some(t0)
            }
            .next_edge(),
            Some(t0 + ERROR_DISPLAY)
        );
    }

    #[test]
    fn each_timed_restart_state_names_its_next_edge() {
        let t0 = Instant::now();
        assert_eq!(RestartState::default().next_edge(), None);
        assert_eq!(
            RestartState::Pending { since: t0 }.next_edge(),
            Some(t0 + RESTART_TIMEOUT)
        );
    }

    #[test]
    fn a_timeout_shows_the_message_and_its_clearing_edge() {
        let t0 = Instant::now();
        let timed_out = t0 + RESTART_TIMEOUT;
        let mut r = RestartState::Pending { since: t0 };
        r.tick(timed_out);
        assert_eq!(
            r,
            RestartState::Idle {
                message_since: Some(timed_out)
            }
        );
        assert_eq!(
            r.next_edge(),
            Some(timed_out + ERROR_DISPLAY),
            "the message clears on an edge of its own, not on a later network refresh"
        );
    }
}
