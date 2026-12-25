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

//! Tree walkers the page tests share: readers that pull text, children
//! and touch keys back out of a built tree.

use bmc_intl::Intl;
use bmc_render::ui::{Node, TextStyle, interaction_keys};

pub(super) fn english() -> Intl {
    bmc_intl::formatter(bmc_intl::Language::default())
}

/// Direct children of a container node, if any.
pub(super) fn children(node: &Node) -> Option<&[Node]> {
    match node {
        Node::Column(_, kids)
        | Node::Row(_, kids)
        | Node::Center(_, kids)
        | Node::Scroll { children: kids, .. } => Some(kids),
        Node::Tag { content, .. } | Node::Dimmed { child: content, .. } => {
            Some(std::slice::from_ref(&**content))
        }
        Node::Modal { body, .. } => Some(body),
        Node::Paragraph { .. }
        | Node::Button { .. }
        | Node::Spacer { .. }
        | Node::Canvas { .. }
        | Node::Notification { .. }
        | Node::RelTime { .. }
        | Node::ProgressBar { .. }
        | Node::Switcher { .. }
        | Node::Skeleton(_) => None,
    }
}

/// Every paragraph in the tree with its style, its spans joined into one text,
/// a no-break space read as the space it stands for.
pub(super) fn paragraphs(node: &Node) -> Vec<(String, TextStyle)> {
    if let Node::Paragraph {
        spans, base_style, ..
    } = node
    {
        let text = spans
            .iter()
            .map(|span| span.text.replace('\u{a0}', " "))
            .collect();
        return vec![(text, *base_style)];
    }
    children(node)
        .into_iter()
        .flatten()
        .flat_map(paragraphs)
        .collect()
}

/// Every paragraph's text, in tree order.
pub(super) fn texts(node: &Node) -> Vec<String> {
    paragraphs(node).into_iter().map(|(text, _)| text).collect()
}

/// Whether a paragraph reads exactly `text`.
pub(super) fn shows(node: &Node, text: &str) -> bool {
    texts(node).iter().any(|shown| shown == text)
}

/// Whether a touch region carries `key`.
pub(super) fn answers(node: &Node, key: &str) -> bool {
    interaction_keys(node).iter().any(|found| found == key)
}
