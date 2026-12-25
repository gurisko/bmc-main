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
//! The logo and caption drawn on scenes with no rendered content.

use bmc_platform::DisplayTransform;
use bmc_shared_utils::include_png;
use smithay::backend::renderer::{Texture, gles::GlesFrame, gles::GlesRenderer};

use super::{OverlayTexture, RowOrder, blit_texture_on_frame};
use crate::compositor::render::DrmOutput;

// Embedded so there is no runtime file dependency.
const LOGO_PNG: &[u8] = include_png!("../../assets/deck_logo.png");
/// "Loading scene…", under the logo while a configured scene has not painted its first frame.
const LOADING_SCENE_TEXT_PNG: &[u8] = include_png!("../../assets/loading_scene_text.png");

/// Logical gap between the logo's bottom edge and the caption's top edge.
const CAPTION_GAP: i32 = 42;

/// Logical top-left corner of a `logo`-sized logo centered on a `panel`-sized scene.
fn logo_origin(panel: (i32, i32), logo: (i32, i32)) -> (i32, i32) {
    (
        centered_start(panel.0, logo.0),
        centered_start(panel.1, logo.1),
    )
}

/// Logical top-left corner of a `caption`-sized caption,
/// centered on the panel and below the `logo`-sized logo.
fn caption_origin(panel: (i32, i32), logo: (i32, i32), caption: (i32, i32)) -> (i32, i32) {
    let (_, logo_top) = logo_origin(panel, logo);
    (
        centered_start(panel.0, caption.0),
        logo_top + logo.1 + CAPTION_GAP,
    )
}

/// Start coordinate (left/top edge along one axis) at which `content` sits
/// centered inside `container`; the 1px bias from integer division is fine
/// for the overlays this positions.
#[expect(
    clippy::integer_division,
    reason = "1px rounding when centering is fine"
)]
fn centered_start(container: i32, content: i32) -> i32 {
    (container - content) / 2
}

/// A scene showing the branding logo this frame:
/// the x-offset it slides with during swipes and transitions,
/// the opacity it fades with during cross-fades,
/// and whether the "Loading scene…" caption goes below the logo.
pub(super) struct LogoScene {
    pub(super) x_offset: i32,
    pub(super) alpha: f32,
    pub(super) loading: bool,
}

/// The branding textures, each held only while an on-screen scene draws it.
pub(super) struct BrandingOverlay {
    logo: OverlayTexture,
    loading_caption: OverlayTexture,
}

impl BrandingOverlay {
    pub(super) fn new() -> Self {
        Self {
            logo: OverlayTexture::Unloaded,
            loading_caption: OverlayTexture::Unloaded,
        }
    }

    /// Load the textures `scenes` draw and drop the rest,
    /// so the GPU only holds them while a "no content yet" scene is on screen.
    pub(super) fn sync(&mut self, renderer: &mut GlesRenderer, scenes: &[LogoScene]) {
        if scenes.is_empty() {
            self.logo.unload();
        } else {
            self.logo.ensure_loaded(renderer, LOGO_PNG, "branding logo");
        }
        if scenes.iter().any(|s| s.loading) {
            self.loading_caption
                .ensure_loaded(renderer, LOADING_SCENE_TEXT_PNG, "loading caption");
        } else {
            self.loading_caption.unload();
        }
    }

    /// Draw the logo, with the caption below it where a scene asks for it,
    /// at every scene's x-offset and opacity.
    pub(super) fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        output: &DrmOutput,
        transform: DisplayTransform,
        scenes: &[LogoScene],
    ) {
        let Some(logo) = self.logo.texture() else {
            return;
        };
        let (lw, lh) = output.logical_size();
        let to_i32 = |v: u32| i32::try_from(v).expect("BUG: panel geometry fits i32");
        let output_w = to_i32(output.width());
        let output_h = to_i32(output.height());
        let panel = (to_i32(lw), to_i32(lh));
        let logo_size = (logo.size().w, logo.size().h);
        let (logo_x, logo_y) = logo_origin(panel, logo_size);
        for scene in scenes {
            blit_texture_on_frame(
                frame,
                logo,
                scene.x_offset + logo_x,
                logo_y,
                None,
                output_w,
                output_h,
                transform,
                RowOrder::TopDown,
                scene.alpha,
                "branding logo",
            );

            let caption = self.loading_caption.texture().filter(|_| scene.loading);
            if let Some(texture) = caption {
                let caption_size = (texture.size().w, texture.size().h);
                let (caption_x, caption_y) = caption_origin(panel, logo_size, caption_size);
                blit_texture_on_frame(
                    frame,
                    texture,
                    scene.x_offset + caption_x,
                    caption_y,
                    None,
                    output_w,
                    output_h,
                    transform,
                    RowOrder::TopDown,
                    scene.alpha,
                    "loading caption",
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bmc_platform::{HardwareProfile, Product};
    use smithay::backend::renderer::{Texture, gles::GlesTexture};

    use super::{
        BrandingOverlay, LOADING_SCENE_TEXT_PNG, LOGO_PNG, LogoScene, caption_origin, logo_origin,
    };
    use crate::compositor::render::headless_egl::headless_renderer;

    fn to_i32(v: u32) -> i32 {
        i32::try_from(v).expect("BUG: asset and panel sizes fit i32")
    }

    fn png_size(png: &[u8]) -> (i32, i32) {
        let image = image::load_from_memory(png).expect("BUG: embedded assets are valid PNGs");
        (to_i32(image.width()), to_i32(image.height()))
    }

    fn logo_scenes(loading: &[bool]) -> Vec<LogoScene> {
        loading
            .iter()
            .map(|&loading| LogoScene {
                x_offset: 0,
                alpha: 1.0,
                loading,
            })
            .collect()
    }

    /// Sizes of the logo and loading caption textures `overlay` holds;
    /// `None` where a texture is not loaded.
    fn held_texture_sizes(overlay: &BrandingOverlay) -> [Option<(i32, i32)>; 2] {
        let size = |texture: Option<&GlesTexture>| texture.map(|t| (t.size().w, t.size().h));
        [
            size(overlay.logo.texture()),
            size(overlay.loading_caption.texture()),
        ]
    }

    #[test]
    fn branding_fits_on_the_panel() {
        let display = HardwareProfile::for_product(Product::Bmc100).display;
        let panel = (
            to_i32(display.logical_width),
            to_i32(display.logical_height),
        );
        let assert_fits = |what: &str, (x, y): (i32, i32), (w, h): (i32, i32)| {
            assert!(
                x >= 0 && y >= 0 && x + w <= panel.0 && y + h <= panel.1,
                "{what} {w}x{h} at ({x}, {y}) must fit the {panel:?} panel",
            );
        };
        let logo = png_size(LOGO_PNG);
        assert_fits("logo", logo_origin(panel, logo), logo);
        let caption = png_size(LOADING_SCENE_TEXT_PNG);
        assert_fits(
            "loading caption",
            caption_origin(panel, logo, caption),
            caption,
        );
    }

    #[test]
    fn the_overlay_holds_only_the_textures_its_scenes_draw() {
        let Some(mut renderer) = headless_renderer() else {
            return;
        };
        let logo = png_size(LOGO_PNG);
        let loading = png_size(LOADING_SCENE_TEXT_PNG);
        let mut overlay = BrandingOverlay::new();
        for (shown, held) in [
            (vec![false], [Some(logo), None]),
            (vec![true], [Some(logo), Some(loading)]),
            (vec![false, true], [Some(logo), Some(loading)]),
            (vec![], [None, None]),
        ] {
            overlay.sync(&mut renderer, &logo_scenes(&shown));
            assert_eq!(held_texture_sizes(&overlay), held, "showing {shown:?}");
        }
    }
}
