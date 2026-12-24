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

//! Widget-perspective LED requests emitted by the wasm runtime.
//!
//! `LedEffectKind` and its protocol-aligned discriminants live in
//! `bmc-led`; this module just adds the request id type, the
//! per-guest allocator, and the `LedRequest` enum that the runtime
//! publishes on the host-side channel.

use std::time::Duration;

use bmc_led::data::{LedEffectKind as LedEffect, LedScope, Rgb};

/// Widget-allocated identifier for an LED request.
///
/// 0 is the stop-all sentinel and is never produced by the allocator.
///
/// The Wayland-protocol side defines the same type and sentinel value
/// in `bmc_widget_protocol`; they must stay in sync. The `widgets/wasm`
/// crate, which depends on both, enforces this at compile time via a
/// `const _ : () = assert!(..)`.
pub type LedRequestId = u32;

/// Reserved value of [`LedRequestId`] — denotes "stop everything I
/// own" on `LedRequest::Stop` and is invalid as an allocation.
pub const LED_REQUEST_ID_ALL: LedRequestId = 0;

/// One widget-perspective LED request emitted by the runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LedRequest {
    SetEffect {
        request_id: LedRequestId,
        effect: LedEffect,
        color: Rgb,
        period_ms: u32,
        /// `None` = endless, `Some(n)` = temporary for `n` ms.
        duration: Option<Duration>,
        scope: LedScope,
    },
    /// `request_id == LED_REQUEST_ID_ALL` cancels every request the
    /// emitting guest owns; any other value cancels just that one.
    Stop { request_id: LedRequestId },
}
