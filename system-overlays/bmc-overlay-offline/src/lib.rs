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

//! Bottom-right corner status: the "OFFLINE" chip, mapped while the device
//! has no routable IPv4.

use std::time::{Duration, Instant};

use bmc_intl::{Intl, Message, format_lazy, message_descriptor};
use bmc_render::renderer::Renderer;
use bmc_render::ui::{Color, FontFamily, FontWeight, TextAlign, TextStyle, VerticalAlign};
use bmc_system_overlay::{
    FrameKind, LayerConfig, OverlayViewport, RenderOutcome, SnapshotVersion, SystemOverlay,
    TickOutcome, VersionedSnapshot,
};

/// Surface size in logical pixels. The visible indicator is a content-tight box
/// drawn at the surface's bottom-right corner; the remainder stays transparent.
const SIZE: (u32, u32) = (160, 48);
const OFFLINE_CHIP_LABEL: Message = message_descriptor!(
    default_message: "OFFLINE",
    description: "Small chip in the screen corner while the device has no network connection; shown in capitals where the script has them",
);
/// Label font size in logical pixels.
const FONT_PX: u32 = 16;
/// Stable Slint status item used one 16px text line inside 8px vertical padding.
const LINE_HEIGHT: f32 = 1.0;
/// Horizontal padding around the label (8px outer + 16px inner item padding).
const PAD_X: f32 = 24.0;
/// Vertical padding around the label.
const PAD_Y: f32 = 8.0;
/// Translucent black indicator background.
const BACKGROUND_RGBA: (u8, u8, u8, u8) = (0, 0, 0, 0xC0);
/// Red label text (palette red-50).
const TEXT_RGBA: (u8, u8, u8, u8) = (249, 83, 85, 255);
/// Snapshot re-read (wake) cadence.
const POLL: Duration = Duration::from_secs(2);

/// Height of the chip: one label line inside its padding.
#[expect(
    clippy::cast_precision_loss,
    reason = "indicator dimensions fit comfortably in f32 mantissa"
)]
const CARD_H: f32 = FONT_PX as f32 * LINE_HEIGHT + PAD_Y * 2.0;

/// Injected connectivity source for testing.
trait Env {
    /// Latest snapshot and its version when the content changed since `seen`
    /// (`None` = nothing seen yet); `None` otherwise.
    fn snapshot_if_changed(&self, seen: Option<SnapshotVersion>) -> Option<VersionedSnapshot>;
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ChipRect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

struct OsEnv;

impl Env for OsEnv {
    fn snapshot_if_changed(&self, seen: Option<SnapshotVersion>) -> Option<VersionedSnapshot> {
        bmc_system_overlay::snapshot_if_changed(seen)
    }
}

/// Probed connectivity state driving the chip. `Unknown` is "not yet probed"
/// and keeps the chip hidden so boot never flashes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connectivity {
    Unknown,
    Online,
    Offline,
}

/// What the corner shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OfflineView {
    /// Nothing to draw, which leaves the surface unmapped.
    #[default]
    Hidden,
    /// The offline chip.
    Offline,
}

impl OfflineView {
    #[must_use]
    pub fn visible(self) -> bool {
        !matches!(self, Self::Hidden)
    }
}

#[must_use]
pub fn decide(connectivity: Connectivity) -> OfflineView {
    match connectivity {
        Connectivity::Offline => OfflineView::Offline,
        Connectivity::Unknown | Connectivity::Online => OfflineView::Hidden,
    }
}

/// Pure: whether moving from `was` to `now` needs a frame. A hidden view
/// never does; the framework unmaps it instead.
#[must_use]
fn wants_render(was: OfflineView, now: OfflineView) -> bool {
    now.visible() && now != was
}

fn offline_text_style() -> TextStyle {
    let (t_r, t_g, t_b, t_a) = TEXT_RGBA;
    TextStyle {
        size: FONT_PX,
        color: Color::from_rgba(t_r, t_g, t_b, t_a),
        weight: FontWeight::SEMIBOLD,
        line_height: LINE_HEIGHT,
        align: TextAlign::Center,
        vertical_align: VerticalAlign::Center,
        family: FontFamily::Sans,
        ..TextStyle::default()
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "indicator dimensions fit comfortably in f32 mantissa"
)]
fn chip_rect(size: (u32, u32), label_width: f32) -> ChipRect {
    let card_w = label_width + PAD_X * 2.0;
    ChipRect {
        x: size.0 as f32 - card_w,
        y: size.1 as f32 - CARD_H,
        w: card_w,
        h: CARD_H,
    }
}

fn fill_card(r: &mut dyn Renderer, card: ChipRect) {
    let (bg_r, bg_g, bg_b, bg_a) = BACKGROUND_RGBA;
    r.fill_rect(
        card.x,
        card.y,
        card.w,
        card.h,
        Color::from_rgba(bg_r, bg_g, bg_b, bg_a),
    );
}

pub struct OfflineOverlay {
    view: OfflineView,
    /// Last probed connectivity; kept across polls where the snapshot is
    /// unchanged (the versioned read returns nothing then).
    connectivity: Connectivity,
    /// Version of the snapshot `connectivity` was derived from (`None` = none yet).
    snapshot_version: Option<SnapshotVersion>,
    env: Box<dyn Env>,
}

impl std::fmt::Debug for OfflineOverlay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OfflineOverlay")
            .field("view", &self.view)
            .finish_non_exhaustive()
    }
}

impl Default for OfflineOverlay {
    fn default() -> Self {
        Self {
            view: OfflineView::default(),
            connectivity: Connectivity::Unknown,
            snapshot_version: None,
            env: Box::new(OsEnv),
        }
    }
}

fn render_chip(r: &mut dyn Renderer, size: (u32, u32), intl: &Intl) {
    let style = offline_text_style();
    let label = format_lazy(intl, &OFFLINE_CHIP_LABEL);
    #[expect(
        clippy::cast_precision_loss,
        reason = "font dimensions fit comfortably in f32 mantissa"
    )]
    let card = chip_rect(size, r.measure_text(&label, FONT_PX as f32));
    fill_card(r, card);
    r.draw_canvas_text(&label, card.x + card.w / 2.0, card.y + card.h / 2.0, &style);
}

pub fn render_offline(r: &mut dyn Renderer, size: (u32, u32), view: OfflineView, intl: &Intl) {
    match view {
        OfflineView::Hidden => {}
        OfflineView::Offline => render_chip(r, size, intl),
    }
}

impl SystemOverlay for OfflineOverlay {
    fn layer_config(&self) -> LayerConfig {
        LayerConfig::bottom_right("bmc-overlay-offline", SIZE)
    }

    fn tick(&mut self, now: Instant) -> TickOutcome {
        if let Some(VersionedSnapshot { version, snapshot }) =
            self.env.snapshot_if_changed(self.snapshot_version)
        {
            self.snapshot_version = Some(version);
            self.connectivity = if snapshot.ipv4.is_some() {
                Connectivity::Online
            } else {
                Connectivity::Offline
            };
        }
        let view = decide(self.connectivity);
        let wants_render = wants_render(self.view, view);
        self.view = view;
        TickOutcome {
            visible: view.visible(),
            wants_render,
            next_wake: Some(now + POLL),
        }
    }

    fn render(
        &mut self,
        r: &mut dyn Renderer,
        viewport: OverlayViewport,
        intl: &Intl,
        _frame: FrameKind,
    ) -> RenderOutcome {
        render_offline(r, viewport.size(), self.view, intl);
        RenderOutcome::default()
    }
}

#[cfg(test)]
mod tests {
    use bmc_render::renderer::test_support::ShapingRecorder;
    use bmc_system_overlay::{Language, Snapshot};

    use super::*;

    struct StaticEnv {
        snapshot: Option<Snapshot>,
    }

    impl Env for StaticEnv {
        fn snapshot_if_changed(&self, seen: Option<SnapshotVersion>) -> Option<VersionedSnapshot> {
            // Mimic the prober contract: the fixed snapshot is the first
            // version, so a caller that has folded it in gets no re-read.
            if seen.is_some() {
                return None;
            }
            self.snapshot.clone().map(|snapshot| VersionedSnapshot {
                version: SnapshotVersion::FIRST,
                snapshot,
            })
        }
    }

    fn online() -> Snapshot {
        Snapshot {
            ipv4: Some(std::net::Ipv4Addr::new(10, 0, 0, 5)),
            station_ipv4: None,
            station_ssid: None,
            wifi_signal_dbm: None,
            cable_uplink: false,
        }
    }

    fn offline() -> Snapshot {
        Snapshot {
            ipv4: None,
            station_ipv4: None,
            station_ssid: None,
            wifi_signal_dbm: None,
            cable_uplink: false,
        }
    }

    fn overlay_with(snapshot: Option<Snapshot>) -> OfflineOverlay {
        OfflineOverlay {
            env: Box::new(StaticEnv { snapshot }),
            ..OfflineOverlay::default()
        }
    }

    #[test]
    fn only_offline_shows_the_chip() {
        assert_eq!(decide(Connectivity::Offline), OfflineView::Offline);
        assert_eq!(decide(Connectivity::Online), OfflineView::Hidden);
        assert_eq!(
            decide(Connectivity::Unknown),
            OfflineView::Hidden,
            "boot never flashes the chip"
        );
    }

    #[test]
    fn a_frame_is_wanted_only_for_a_visible_change() {
        assert!(wants_render(OfflineView::Hidden, OfflineView::Offline));
        assert!(!wants_render(OfflineView::Offline, OfflineView::Offline));
        assert!(!wants_render(OfflineView::Offline, OfflineView::Hidden));
    }

    #[test]
    fn constants_keep_offline_indicator_legible_and_translucent() {
        assert_eq!(
            format_lazy(
                &bmc_intl::formatter(Language::default()),
                &OFFLINE_CHIP_LABEL
            ),
            "OFFLINE"
        );
        assert_eq!(FONT_PX, 16);

        assert_eq!(BACKGROUND_RGBA, (0, 0, 0, 0xC0));
        let (red, green, blue, alpha) = TEXT_RGBA;
        assert!(red > green);
        assert!(red > blue);
        assert_eq!(alpha, u8::MAX);
    }

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < f32::EPSILON,
            "expected {expected}, got {actual}",
        );
    }

    #[test]
    fn geometry_matches_stable_status_bar_shape_and_opacity() {
        let measured_text_width = 64.0;
        let chip = chip_rect(SIZE, measured_text_width);
        assert_close(chip.x, 48.0);
        assert_close(chip.y, 16.0);
        assert_close(chip.w, 112.0);
        assert_close(chip.h, 32.0);
        assert_eq!(BACKGROUND_RGBA.3, 0xC0);
        assert_close(offline_text_style().line_height, 1.0);
    }

    #[test]
    fn the_chip_speaks_the_language_it_was_handed() {
        let profile = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/intl/profile-languages");
        let translations = bmc_intl::Translations::load(&[profile]).0;
        let drawn_in = |language| {
            let mut overlay = overlay_with(Some(offline()));
            let _ = overlay.tick(Instant::now());
            let mut recorder = ShapingRecorder::new(160.0, 48.0);
            let _ = overlay.render(
                &mut recorder,
                OverlayViewport::rectangular(160, 48),
                &translations.formatter(language),
                FrameKind::Fresh,
            );
            recorder
        };
        let english = drawn_in(Language::EN_GB);
        let english = english.drawn_texts();
        let chinese = drawn_in(Language::ZH);
        let chinese = chinese.drawn_texts();

        let label = "OFFLINE";
        assert!(english.contains(&label), "{english:?}");
        assert!(
            !chinese.contains(&label) && chinese.len() == english.len(),
            "the chip must speak the language it was handed: {chinese:?}"
        );
    }

    #[test]
    fn view_reflects_current_visibility_after_tick() {
        let start = Instant::now();
        let mut overlay = overlay_with(Some(offline()));

        let _ = overlay.tick(start);

        assert_eq!(overlay.view, OfflineView::Offline);
    }

    #[test]
    fn an_online_device_leaves_the_corner_unmapped() {
        let mut overlay = overlay_with(Some(online()));

        let tick = overlay.tick(Instant::now());

        assert!(!tick.visible);
    }

    // The versioned read returns nothing while the snapshot is unchanged, so
    // the chip must keep showing the last derived state instead of falling
    // back to Unknown (which would unmap it between probes).
    #[test]
    fn chip_stays_mapped_across_unchanged_polls() {
        let start = Instant::now();
        let mut overlay = overlay_with(Some(offline()));

        let _ = overlay.tick(start);
        let second = overlay.tick(start + POLL);

        assert!(second.visible);
        assert!(!second.wants_render);
    }

    #[test]
    fn tick_stays_hidden_until_first_snapshot() {
        let start = Instant::now();
        let mut overlay = overlay_with(None);

        let tick = overlay.tick(start);

        assert!(!tick.visible);
        assert!(!tick.wants_render);
        assert_eq!(tick.next_wake, Some(start + POLL));
    }
}
