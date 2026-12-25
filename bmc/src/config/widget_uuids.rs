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

//! Canonical manifest UIDs for the in-tree WASM widgets.
//!
//! Each constant is the real `uid` declared in the corresponding
//! widget's `manifest.json` under `widgets-wasm/`. They are shared by
//! the built-in default scenes ([`crate::config::defaults`]) and the
//! v0 → current migration ([`crate::config_migration`]), so both refer
//! to the same source of truth instead of re-hardcoding literals.

use uuid::Uuid;

/// `widgets-wasm/clock`
pub(crate) const CLOCK_UID: Uuid = Uuid::from_u128(0xfbc8_67c9_b722_4bdb_8738_c15d_20fe_2b88);
/// `widgets-wasm/weather`
pub(crate) const WEATHER_UID: Uuid = Uuid::from_u128(0x2379_712a_e573_46db_8e9c_94f6_ed75_d92c);
