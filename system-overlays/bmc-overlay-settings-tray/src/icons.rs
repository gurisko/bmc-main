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

//! Compiles and registers the embedded tray icons into a renderer and returns
//! the resulting icon-id handles for use when building the UI tree.

use bmc_render::include_svg;
use bmc_render::renderer::Renderer;
use bmc_render::ui::{Svg, SvgId};
use bmc_system_overlay::register_icon;

use bmc_forge_ui::icons as forge;

use crate::ui::main_page::MainIcons;
use crate::ui::settings::ForgeIcons;
use crate::ui::settings::system::SystemIcons;

const SCENES: Svg = include_svg!("assets/settings/scenes.svg");
/// The Deck as Settings › System draws it.
pub(crate) const DECK_ABOUT: Svg = include_svg!("assets/system/deck-about.svg");

/// The icons the tray's pages draw with.
#[derive(Debug, Clone, Copy, Default)]
pub struct DeckIcons {
    pub main: MainIcons,
    pub system: SystemIcons,
}

/// Registers the icons the tray draws.
#[must_use]
pub fn register_icons(renderer: &mut dyn Renderer) -> DeckIcons {
    // include_svg! compiles the SVG XML into the binary form register_svg
    // consumes at build time; here we only hand the pre-compiled bytes to the
    // renderer. Registration returning None (parse failure or ID exhaustion)
    // leaves that icon's Option unset and the slot renders empty.
    let mut reg = |icon: &Svg| -> Option<SvgId> {
        register_icon(icon.name, || {
            renderer.register_svg(icon.name, icon.source.data())
        })
    };
    let forge = ForgeIcons {
        add: reg(&forge::PLUS),
        alarm: reg(&forge::ALARM),
        back: reg(&forge::ARROW_LEFT),
        chevron_down: reg(&forge::CHEVRON_DOWN),
        chevron_up: reg(&forge::CHEVRON_UP),
        close: reg(&forge::CLOSE),
        cog: reg(&forge::COG),
        delete: reg(&forge::DELETE),
        ethernet: reg(&forge::ETHERNET),
        move_down: reg(&forge::ARROW_DOWN),
        move_left: reg(&forge::ARROW_LEFT),
        move_right: reg(&forge::ARROW_RIGHT),
        move_to_bottom: reg(&forge::ARROW_COLLAPSE_DOWN),
        move_to_top: reg(&forge::ARROW_COLLAPSE_UP),
        move_up: reg(&forge::ARROW_UP),
        scenes: reg(&SCENES),
        tag: reg(&forge::TAG_OUTLINE),
        web: reg(&forge::WEB),
        wifi: reg(&forge::WIFI),
    };
    DeckIcons {
        main: MainIcons {
            forge,
            brightness: reg(&forge::BRIGHTNESS),
            chevron: reg(&forge::CHEVRON_RIGHT),
            night: reg(&forge::WEATHER_NIGHT),
            volume: reg(&forge::VOLUME),
        },
        system: SystemIcons {
            deck: reg(&DECK_ABOUT),
            restart: reg(&forge::RESTART),
        },
    }
}
