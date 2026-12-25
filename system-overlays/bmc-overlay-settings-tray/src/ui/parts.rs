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

//! Fragments the Deck's pages share: text lines, spacers and the network labels.

use bmc_intl::{Intl, format_message};
use bmc_render::ui::{Node, PropsData, TextOverflow, TextStyle, col, props};

/// One line of `words` in `style`, cut with an ellipsis where it runs out of room.
pub(crate) fn line(mut style: TextStyle, words: impl Into<String>) -> Node {
    style.text_overflow = TextOverflow::Ellipsis;
    Node::Paragraph {
        props: PropsData::default(),
        base_style: style,
        spans: vec![bmc_render::ui::Span::plain(words)],
    }
}

/// Empty space `size` along a row or down a column.
pub(crate) fn gap(size: f32) -> Node {
    col(props!(width: size, height: size), [])
}

pub(super) fn setup_badge_label(intl: &Intl) -> String {
    format_message!(
        intl,
        default_message: "SETUP",
        description: "Settings tray, short badge in capitals beside the Wi-Fi setup network's name; five characters or fewer",
    )
}

/// The name the cable goes by beside its glyph.
pub(super) fn ethernet(intl: &Intl) -> String {
    format_message!(
        intl,
        default_message: "Ethernet",
        description: "Settings tray, in place of the network name while the device is online through its cable",
    )
}

/// In place of the network name while no Wi-Fi is configured.
pub(super) fn not_configured(intl: &Intl) -> String {
    format_message!(
        intl,
        default_message: "Not configured",
        description: "Settings tray, in place of the network name when no Wi-Fi is configured",
    )
}

pub(super) fn hostname_label(intl: &Intl) -> String {
    format_message!(
        intl,
        default_message: "Hostname",
        description: "Settings tray, label of the device's host name",
    )
}

pub(super) fn connection_label(intl: &Intl) -> String {
    format_message!(
        intl,
        default_message: "Connection",
        description: "Settings tray, label of what the device is online through: a Wi-Fi network or its cable",
    )
}
