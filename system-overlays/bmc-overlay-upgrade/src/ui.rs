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

use bmc_intl::{Intl, Message, format_lazy, format_message, message_descriptor};
use bmc_render::ui::{
    AnimProperty, AnimationDef, BLACK, Color, ColorSpace, Draw, Easing, Fill, FontFamily,
    FontWeight, GRAY_50, GRAY_70, LoopMode, Node, PropsData, SvgId, TRANSPARENT, TextAlign,
    TextStyle, VIOLET_60, VerticalAlign, WHITE,
};
use bmc_system_overlay::{DownloadProgress, UpgradeKind, UpgradePhase};

use crate::icons::UpgradeIcons;
use crate::{SurfaceTier, UpgradeView};

const SAFETY_TEXT: Message = message_descriptor!(
    default_message: "Keep the device plugged in and online during the update",
    description: "Firmware upgrade overlay, below the title: warning not to unplug or disconnect the device",
);
const ACTIVE_BAR_TRAVEL_MS: u32 = 800;
/// Divider along the compact card's top and left edges. Both the card and the
/// widgets behind it are black, so without it the card has no visible extent.
/// The remaining two edges sit against the screen border and need none.
const COMPACT_EDGE_WIDTH: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ProgressMode {
    None,
    Indeterminate,
    Determinate(f32),
}

#[must_use]
pub fn progress_mode(
    phase: Option<UpgradePhase>,
    progress: Option<DownloadProgress>,
) -> ProgressMode {
    if !matches!(
        phase,
        Some(UpgradePhase::FirmwareDownloading | UpgradePhase::PackageRealizing)
    ) {
        return ProgressMode::None;
    }
    match progress.and_then(|progress| {
        progress
            .total_bytes
            .filter(|total| *total > 0)
            .map(|total| byte_fraction(progress.downloaded_bytes, total))
    }) {
        Some(fraction) => ProgressMode::Determinate(fraction.clamp(0.0, 1.0)),
        None => ProgressMode::Indeterminate,
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "the visual fraction is clamped and only drives a bounded pixel width"
)]
fn byte_fraction(downloaded: u64, total: u64) -> f32 {
    downloaded as f32 / total as f32
}

#[must_use]
pub fn decimal_megabytes(bytes: u64) -> String {
    #[expect(
        clippy::cast_precision_loss,
        reason = "display formatting rounds byte counts to one decimal megabyte"
    )]
    let megabytes = bytes as f64 / 1_000_000.0;
    let rounded = (megabytes * 10.0).round() / 10.0;
    if rounded.fract() == 0.0 {
        format!("{rounded:.0}")
    } else {
        format!("{rounded:.1}")
    }
}

#[must_use]
pub fn transfer_text(intl: &Intl, progress: DownloadProgress) -> Option<String> {
    progress.total_bytes.map(|total| {
        format_message!(
            intl,
            default_message: "{downloaded} MB of {total} MB",
            description: "Upgrade overlay, below the progress bar; downloaded and total are amounts in megabytes, e.g. 82 and 151",
            values: {
                downloaded: decimal_megabytes(progress.downloaded_bytes),
                total: decimal_megabytes(total),
            },
        )
    })
}

fn text_draw(
    x: f32,
    y: f32,
    text: impl Into<String>,
    size: u32,
    color: Color,
    weight: FontWeight,
) -> Draw {
    Draw::Text {
        x,
        y,
        text: text.into(),
        style: TextStyle {
            size,
            color,
            weight,
            align: TextAlign::Center,
            vertical_align: VerticalAlign::Center,
            family: FontFamily::Sans,
            ..TextStyle::default()
        },
    }
}

fn icon_draw(icon_id: Option<SvgId>, center_x: f32, top: f32, size: f32) -> Draw {
    Draw::Svg {
        x: center_x - size / 2.0,
        y: top,
        w: size,
        h: size,
        color: TRANSPARENT,
        icon_id,
        anti_alias: true,
        fills: Vec::new(),
    }
}

fn icon_for_view(view: &UpgradeView, icons: UpgradeIcons) -> Option<SvgId> {
    match view {
        UpgradeView::Running { .. } => icons.tools,
        UpgradeView::Succeeded { .. } => icons.checkmark,
        UpgradeView::Failed { .. } => icons.error,
    }
}

/// The surface a tree is built for: its logical size and its tier.
/// Which upgrade it presents comes from the view.
#[derive(Debug, Clone, Copy)]
pub struct Surface {
    pub width: u32,
    pub height: u32,
    pub tier: SurfaceTier,
}

/// Per-surface sizing, one entry per [`SurfaceTier`].
/// Type and icons do not scale linearly with the display, so each tier states
/// its own numbers rather than deriving them from a factor.
#[derive(Debug, Clone, Copy)]
struct Tier {
    icon: f32,
    /// Top edge of the icon, from the top of the surface. Fixed per tier rather
    /// than derived from what sits below it: the content under the icon changes
    /// with the phase, and centring the whole block against it made the icon
    /// jump between phases of one run.
    icon_top: f32,
    icon_bottom_pad: f32,
    title: u32,
    body: u32,
    gap: f32,
    bar_height: f32,
    /// Progress-bar inset from both surface edges.
    bar_inset: f32,
    /// Rightward nudge of the determinate caption, which the stable Deck screen
    /// ships with. It predates this table and no reason for it is recorded, so
    /// the card does not repeat it.
    caption_nudge: f32,
}

/// The Deck's fullscreen firmware surface (1280x480).
const FULLSCREEN: Tier = Tier {
    icon: 80.0,
    icon_top: 176.5,
    icon_bottom_pad: 15.0,
    title: 24,
    body: 18,
    gap: 15.0,
    bar_height: 7.0,
    bar_inset: 128.0,
    caption_nudge: 10.0,
};

/// The Deck's package card (384x192).
const CARD: Tier = Tier {
    icon: 40.0,
    icon_top: 53.5,
    icon_bottom_pad: 0.0,
    title: 20,
    body: 16,
    gap: 10.0,
    bar_height: 5.0,
    bar_inset: 16.0,
    caption_nudge: 0.0,
};

fn tier_for(surface: Surface) -> Tier {
    match surface.tier {
        SurfaceTier::Fullscreen => FULLSCREEN,
        SurfaceTier::Card => CARD,
    }
}

/// `draw` marked dynamic, so a progress report that changes it
/// blits the static layer instead of capturing it again.
fn changes_each_report(draw: Draw, key: &str) -> Draw {
    draw.transition(key, 0, Easing::Linear)
}

fn active_bar(draws: &mut Vec<Draw>, x: f32, y: f32, width: f32, height: f32) {
    draws.push(Draw::Rect {
        x,
        y,
        w: width,
        h: height,
        fill: Fill::Solid(GRAY_50),
    });
    // The renderer's stock indeterminate bar draws a large playhead and
    // squiggle, unlike the stable strip. Keep the active treatment within the
    // same bar bounds as determinate progress.
    draws.push(Draw::Modified {
        animations: vec![AnimationDef {
            property: AnimProperty::TranslateX,
            from: 0.0,
            to: width * 0.7,
            duration_ms: ACTIVE_BAR_TRAVEL_MS,
            delay_ms: 0,
            easing: Easing::Linear,
            loop_mode: LoopMode::PingPong,
        }],
        transition: None,
        color_space: ColorSpace::Oklab,
        inner: Box::new(Draw::Rect {
            x,
            y,
            w: width * 0.3,
            h: height,
            fill: Fill::Solid(VIOLET_60),
        }),
    });
}

#[expect(
    clippy::cast_precision_loss,
    reason = "overlay dimensions fit exactly in f32"
)]
#[expect(
    clippy::too_many_lines,
    reason = "a flat mapping keeps every phase's arrangement directly comparable"
)]
#[must_use]
pub fn build_upgrade_tree(
    view: &UpgradeView,
    surface: Surface,
    icons: UpgradeIcons,
    intl: &Intl,
) -> Node {
    let (width, height) = (surface.width as f32, surface.height as f32);
    // Content follows the upgrade kind; sizing follows the surface.
    let packages = matches!(view.kind(), UpgradeKind::Packages);
    let tier = tier_for(surface);
    let Tier {
        icon: icon_size,
        icon_top,
        icon_bottom_pad,
        title: title_size,
        body: body_size,
        gap,
        ..
    } = tier;
    let mut draws = vec![Draw::Rect {
        x: 0.0,
        y: 0.0,
        w: width,
        h: height,
        fill: Fill::Solid(BLACK),
    }];
    if surface.tier == SurfaceTier::Card {
        draws.push(Draw::Rect {
            x: 0.0,
            y: 0.0,
            w: width,
            h: COMPACT_EDGE_WIDTH,
            fill: Fill::Solid(GRAY_70),
        });
        draws.push(Draw::Rect {
            x: 0.0,
            y: 0.0,
            w: COMPACT_EDGE_WIDTH,
            h: height,
            fill: Fill::Solid(GRAY_70),
        });
    }
    let bar_height = tier.bar_height;
    let (bar_x, bar_w) = (tier.bar_inset, width - tier.bar_inset * 2.0);
    let title_center_y = icon_top + icon_size + icon_bottom_pad + gap + title_size as f32 / 2.0;
    let below_title_y = title_center_y + title_size as f32 / 2.0 + gap;
    draws.push(icon_draw(
        icon_for_view(view, icons),
        width / 2.0,
        icon_top,
        icon_size,
    ));

    match view {
        UpgradeView::Running {
            phase, progress, ..
        } => {
            let label = if let Some(phase) = phase {
                format_lazy(intl, &phase.title())
            } else {
                format_message!(
                    intl,
                    default_message: "Preparing update",
                    description: "Upgrade overlay title before the upgrade reports its first phase",
                )
            };
            match progress_mode(*phase, *progress) {
                ProgressMode::Determinate(fraction) => {
                    let percent = format!("{:.0}", (fraction * 100.0).round());
                    let caption = format_message!(
                        intl,
                        default_message: "{label} {percent}%...",
                        description: "Upgrade overlay title during a download; label is the phase title (e.g. Downloading firmware), percent a whole number",
                        values: { label: label, percent: percent },
                    );
                    // Every draw after a dynamic one leaves the static layer too,
                    // so the track goes first to stay in it.
                    draws.push(Draw::Rect {
                        x: bar_x,
                        y: below_title_y,
                        w: bar_w,
                        h: bar_height,
                        fill: Fill::Solid(GRAY_50),
                    });
                    draws.push(changes_each_report(
                        text_draw(
                            width / 2.0 + tier.caption_nudge,
                            title_center_y,
                            caption,
                            title_size,
                            WHITE,
                            FontWeight::BOLD,
                        ),
                        "download-caption",
                    ));
                    draws.push(changes_each_report(
                        Draw::Rect {
                            x: bar_x,
                            y: below_title_y,
                            w: bar_w * fraction,
                            h: bar_height,
                            fill: Fill::Solid(VIOLET_60),
                        },
                        "download-fill",
                    ));
                    if let Some(progress) =
                        (*progress).and_then(|progress| transfer_text(intl, progress))
                    {
                        draws.push(changes_each_report(
                            text_draw(
                                width / 2.0,
                                below_title_y + bar_height + gap + body_size as f32 / 2.0,
                                progress,
                                body_size,
                                GRAY_50,
                                FontWeight::REGULAR,
                            ),
                            "download-transfer",
                        ));
                    }
                }
                ProgressMode::Indeterminate => {
                    draws.push(text_draw(
                        width / 2.0,
                        title_center_y,
                        label,
                        title_size,
                        WHITE,
                        FontWeight::BOLD,
                    ));
                    active_bar(&mut draws, bar_x, below_title_y, bar_w, bar_height);
                }
                ProgressMode::None => {
                    draws.push(text_draw(
                        width / 2.0,
                        title_center_y,
                        label,
                        title_size,
                        WHITE,
                        FontWeight::BOLD,
                    ));
                    if packages && phase.is_some() {
                        active_bar(&mut draws, bar_x, below_title_y, bar_w, bar_height);
                    } else if !packages {
                        draws.push(text_draw(
                            width / 2.0,
                            below_title_y + body_size as f32 / 2.0,
                            format_lazy(intl, &SAFETY_TEXT),
                            body_size,
                            GRAY_50,
                            FontWeight::REGULAR,
                        ));
                    }
                }
            }
        }
        UpgradeView::Succeeded { .. } => {
            let title = format_message!(
                intl,
                default_message: "Update Finished",
                description: "Upgrade overlay title once the upgrade has completed",
            );
            draws.push(text_draw(
                width / 2.0,
                title_center_y,
                title,
                title_size,
                WHITE,
                FontWeight::BOLD,
            ));
        }
        UpgradeView::Failed { .. } => {
            let title = format_message!(
                intl,
                default_message: "Update Failed",
                description: "Upgrade overlay title once the upgrade has failed",
            );
            draws.push(text_draw(
                width / 2.0,
                title_center_y,
                title,
                title_size,
                WHITE,
                FontWeight::BOLD,
            ));
        }
    }
    Node::Canvas {
        props: PropsData {
            width,
            height,
            ..PropsData::default()
        },
        touch_key: None,
        draws,
    }
}

#[cfg(test)]
mod tests {
    use bmc_render::partition::test_support::move_dynamic_content;
    use bmc_render::partition::tree_static_key;

    use super::*;

    fn english() -> Intl {
        bmc_intl::formatter(bmc_intl::Language::default())
    }

    fn safety_text() -> String {
        format_lazy(&english(), &SAFETY_TEXT)
    }

    fn test_icons() -> UpgradeIcons {
        let id = |raw| SvgId::from_wire(raw).expect("BUG: test SVG id must be non-zero");
        UpgradeIcons {
            tools: Some(id(1)),
            checkmark: Some(id(2)),
            error: Some(id(3)),
        }
    }

    /// Draws for a view at `size`, on the surface that kind ships with.
    fn tree_draws(view: &UpgradeView, size: (u32, u32)) -> Vec<Draw> {
        surface_draws(view, size, SurfaceTier::for_kind(view.kind()))
    }

    /// `draw` without a transition-only wrapper, which changes how the draw moves
    /// between frames but not where it lays out.
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "every other draw passes through unchanged, whatever variants come"
    )]
    fn without_transition(draw: Draw) -> Draw {
        match draw {
            Draw::Modified {
                animations,
                transition: Some(_),
                inner,
                ..
            } if animations.is_empty() => *inner,
            draw => draw,
        }
    }

    fn surface_draws(view: &UpgradeView, size: (u32, u32), tier: SurfaceTier) -> Vec<Draw> {
        let surface = Surface {
            width: size.0,
            height: size.1,
            tier,
        };
        let Node::Canvas { draws, .. } =
            build_upgrade_tree(view, surface, test_icons(), &english())
        else {
            panic!("BUG: upgrade presentation must remain a canvas");
        };
        draws.into_iter().map(without_transition).collect()
    }

    /// Compact-card draws with the background and edge dividers dropped,
    /// so content assertions index from the first content element
    /// and survive a change of chrome.
    fn compact_content_draws(view: &UpgradeView) -> Vec<Draw> {
        let mut draws = tree_draws(view, crate::PACKAGE_CARD_SURFACE_SIZE);
        draws.drain(..3);
        draws
    }

    fn caption_style(view: &UpgradeView, size: (u32, u32)) -> (u32, FontWeight) {
        tree_draws(view, size)
            .iter()
            .find_map(|draw| {
                if let Draw::Text { style, .. } = draw {
                    Some((style.size, style.weight))
                } else {
                    None
                }
            })
            .expect("BUG: the phase caption is the first text")
    }

    fn running_view(
        kind: UpgradeKind,
        phase: Option<UpgradePhase>,
        progress: Option<DownloadProgress>,
    ) -> UpgradeView {
        UpgradeView::Running {
            kind,
            phase,
            progress,
        }
    }

    #[test]
    fn known_totals_are_determinate_without_fake_progress() {
        let known = DownloadProgress {
            downloaded_bytes: 500_000,
            total_bytes: Some(1_000_000),
        };
        assert_eq!(
            progress_mode(Some(UpgradePhase::FirmwareDownloading), Some(known)),
            ProgressMode::Determinate(0.5)
        );
        assert_eq!(
            progress_mode(Some(UpgradePhase::FirmwareDownloading), None),
            ProgressMode::Indeterminate
        );
        assert_eq!(
            progress_mode(Some(UpgradePhase::FirmwareVerifying), Some(known)),
            ProgressMode::None
        );
    }

    #[test]
    fn decimal_megabyte_copy_matches_stable_units() {
        assert_eq!(decimal_megabytes(82_000_000), "82");
        assert_eq!(decimal_megabytes(82_450_000), "82.5");
        assert_eq!(
            decimal_megabytes(82_960_000),
            "83",
            "a value that rounds to a whole megabyte must drop the decimal"
        );
        assert_eq!(
            transfer_text(
                &english(),
                DownloadProgress {
                    downloaded_bytes: 82_000_000,
                    total_bytes: Some(151_000_000)
                }
            ),
            Some("82 MB of 151 MB".to_owned())
        );
    }

    #[test]
    fn fullscreen_stage_keeps_stable_icon_geometry_and_supporting_copy() {
        let draws = tree_draws(
            &running_view(
                UpgradeKind::Firmware,
                Some(UpgradePhase::FirmwareVerifying),
                None,
            ),
            (1_280, 480),
        );

        assert!(matches!(
            &draws[1],
            Draw::Svg {
                x: 600.0,
                y: 176.5,
                w: 80.0,
                h: 80.0,
                icon_id: Some(id),
                ..
            } if id.to_wire() == 1
        ));
        assert!(matches!(
            &draws[2],
            Draw::Text { text, style, .. }
                if text == "Verifying firmware"
                    && style.size == 24
                    && style.weight == FontWeight::BOLD
                    && style.color == WHITE
                    && style.family == FontFamily::Sans
        ));
        assert!(matches!(
            &draws[3],
            Draw::Text { text, style, .. }
                if *text == safety_text()
                    && style.size == 18
                    && style.weight == FontWeight::REGULAR
                    && style.color == GRAY_50
        ));
    }

    #[test]
    fn fullscreen_download_keeps_stable_bar_and_twenty_pixel_label_inset() {
        let draws = tree_draws(
            &running_view(
                UpgradeKind::Firmware,
                Some(UpgradePhase::FirmwareDownloading),
                Some(DownloadProgress {
                    downloaded_bytes: 82_000_000,
                    total_bytes: Some(151_000_000),
                }),
            ),
            (1_280, 480),
        );

        assert!(matches!(
            &draws[3],
            Draw::Text { x: 650.0, text, style, .. }
                if text == "Downloading firmware 54%..."
                    && style.size == 24
                    && style.weight == FontWeight::BOLD
        ));
        assert!(matches!(
            &draws[2],
            Draw::Rect {
                x: 128.0,
                w: 1024.0,
                h: 7.0,
                ..
            }
        ));
        assert!(matches!(
            &draws[5],
            Draw::Text { text, style, .. }
                if text == "82 MB of 151 MB"
                    && style.size == 18
                    && style.color == GRAY_50
        ));
    }

    #[test]
    fn phase_caption_keeps_one_treatment_across_progress_modes() {
        let determinate = running_view(
            UpgradeKind::Firmware,
            Some(UpgradePhase::FirmwareDownloading),
            Some(DownloadProgress {
                downloaded_bytes: 82_000_000,
                total_bytes: Some(151_000_000),
            }),
        );
        let indeterminate = running_view(
            UpgradeKind::Firmware,
            Some(UpgradePhase::FirmwareDownloading),
            None,
        );
        let no_progress = running_view(
            UpgradeKind::Firmware,
            Some(UpgradePhase::FirmwareVerifying),
            None,
        );

        let expected = (24, FontWeight::BOLD);
        for view in [&determinate, &indeterminate, &no_progress] {
            assert_eq!(
                caption_style(view, (1_280, 480)),
                expected,
                "the phase caption must not change weight or size as progress arrives"
            );
        }
    }

    /// The card and the widgets it covers are both black, so the two edges
    /// facing widget content are all that gives the card an extent.
    /// The fullscreen firmware surface must not get them: its own tests
    /// expect content immediately after the background.
    #[test]
    fn compact_card_marks_the_edges_that_meet_widget_content() {
        let draws = tree_draws(
            &running_view(UpgradeKind::Packages, None, None),
            crate::PACKAGE_CARD_SURFACE_SIZE,
        );

        assert!(matches!(
            &draws[1],
            Draw::Rect { x: 0.0, y: 0.0, w: 384.0, h: 2.0, fill: Fill::Solid(color) }
                if *color == GRAY_70
        ));
        assert!(matches!(
            &draws[2],
            Draw::Rect { x: 0.0, y: 0.0, w: 2.0, h: 192.0, fill: Fill::Solid(color) }
                if *color == GRAY_70
        ));
    }

    #[test]
    fn compact_stage_scales_icon_type_and_bar_together() {
        let draws = compact_content_draws(&running_view(
            UpgradeKind::Packages,
            Some(UpgradePhase::PackageVerifying),
            None,
        ));

        assert!(matches!(
            &draws[0],
            Draw::Svg {
                x: 172.0,
                y: 53.5,
                w: 40.0,
                h: 40.0,
                ..
            }
        ));
        assert!(matches!(
            &draws[1],
            Draw::Text { text, style, .. }
                if text == "Verifying packages"
                    && style.size == 20
                    && style.weight == FontWeight::BOLD
        ));
        assert!(matches!(
            &draws[2],
            Draw::Rect {
                x: 16.0,
                w: 352.0,
                h: 5.0,
                ..
            }
        ));
    }

    #[test]
    fn compact_preparing_state_does_not_invent_progress() {
        let draws = compact_content_draws(&running_view(UpgradeKind::Packages, None, None));

        assert_eq!(draws.len(), 2);
        assert!(matches!(
            &draws[1],
            Draw::Text { text, .. } if text == "Preparing update"
        ));
    }

    #[test]
    fn active_bar_moves_its_segment_within_the_track() {
        let draws = compact_content_draws(&running_view(
            UpgradeKind::Packages,
            Some(UpgradePhase::PackageRealizing),
            None,
        ));

        let Draw::Modified {
            animations, inner, ..
        } = &draws[3]
        else {
            panic!("BUG: active progress segment must carry its motion");
        };
        let [animation] = animations.as_slice() else {
            panic!("BUG: active progress segment must have exactly one animation");
        };
        assert_eq!(animation.property, AnimProperty::TranslateX);
        assert!(animation.from.abs() < f32::EPSILON);
        assert!((animation.to - 352.0 * 0.7).abs() < f32::EPSILON);
        assert_eq!(animation.duration_ms, ACTIVE_BAR_TRAVEL_MS);
        assert_eq!(animation.easing, Easing::Linear);
        assert_eq!(animation.loop_mode, LoopMode::PingPong);
        assert!(matches!(
            inner.as_ref(),
            Draw::Rect {
                x: 16.0,
                h: 5.0,
                ..
            }
        ));
    }

    /// Only the package card has both terminal screens: a firmware success
    /// is the device-info overlay's, so this surface never builds one.
    #[test]
    fn compact_terminal_states_use_semantic_icons_with_white_stable_titles() {
        for (view, expected_id, expected_title) in [
            (
                UpgradeView::Succeeded {
                    kind: UpgradeKind::Packages,
                },
                2,
                "Update Finished",
            ),
            (
                UpgradeView::Failed {
                    kind: UpgradeKind::Packages,
                },
                3,
                "Update Failed",
            ),
        ] {
            let draws = compact_content_draws(&view);
            assert!(matches!(
                &draws[0],
                Draw::Svg { icon_id: Some(id), .. } if id.to_wire() == expected_id
            ));
            assert!(matches!(
                &draws[1],
                Draw::Text { text, style, .. }
                    if text == expected_title && style.color == WHITE
            ));
        }
    }

    /// Every surface an upgrade shows on: the kind, its tier and the size it is laid out at.
    const SURFACES: [(UpgradeKind, SurfaceTier, (u32, u32)); 2] = [
        (UpgradeKind::Firmware, SurfaceTier::Fullscreen, (1_280, 480)),
        (UpgradeKind::Packages, SurfaceTier::Card, (384, 192)),
    ];

    /// The phases of one `kind` of run, through to failure.
    fn run_views(kind: UpgradeKind) -> [UpgradeView; 5] {
        let download = if kind == UpgradeKind::Firmware {
            UpgradePhase::FirmwareDownloading
        } else {
            UpgradePhase::PackageRealizing
        };
        [
            running_view(kind, None, None),
            running_view(
                kind,
                Some(download),
                Some(DownloadProgress {
                    downloaded_bytes: 82_000_000,
                    total_bytes: Some(151_000_000),
                }),
            ),
            running_view(kind, Some(download), None),
            running_view(kind, Some(UpgradePhase::PackageBuilding), None),
            UpgradeView::Failed { kind },
        ]
    }

    /// The icon holds its place for a whole run. What sits under it changes from
    /// phase to phase — a bar arrives, byte counts come and go, the terminal
    /// screen has neither — and an icon positioned against that content walks up
    /// and down the surface as the run proceeds.
    #[test]
    fn the_icon_does_not_move_between_the_phases_of_one_run() {
        let icon_y = |draws: &[Draw]| {
            draws
                .iter()
                .find_map(|draw| {
                    if let Draw::Svg { y, .. } = draw {
                        Some(*y)
                    } else {
                        None
                    }
                })
                .expect("BUG: every upgrade screen draws an icon")
        };

        for (kind, tier, size) in SURFACES {
            let views = run_views(kind);
            let tops: Vec<f32> = views
                .iter()
                .map(|view| icon_y(&surface_draws(view, size, tier)))
                .collect();

            assert!(
                tops.windows(2)
                    .all(|pair| (pair[0] - pair[1]).abs() < f32::EPSILON),
                "{kind:?} on {tier:?} {size:?} moves its icon across phases: {tops:?}"
            );
        }
    }

    #[test]
    fn the_deck_card_keeps_the_phase_noun_and_the_byte_counts() {
        let draws = compact_content_draws(&running_view(
            UpgradeKind::Packages,
            Some(UpgradePhase::PackageRealizing),
            Some(DownloadProgress {
                downloaded_bytes: 82_000_000,
                total_bytes: Some(151_000_000),
            }),
        ));

        assert!(matches!(
            &draws[2],
            Draw::Text { text, .. } if text == "Downloading packages 54%..."
        ));
        assert!(draws.iter().any(|draw| matches!(
            draw,
            Draw::Text { text, .. } if text == "82 MB of 151 MB"
        )));
    }

    #[test]
    fn the_fullscreen_surface_draws_the_safety_text_on_one_line() {
        let draws = tree_draws(
            &running_view(
                UpgradeKind::Firmware,
                Some(UpgradePhase::FirmwareVerifying),
                None,
            ),
            (1_280, 480),
        );
        assert!(matches!(
            &draws[3],
            Draw::Text { text, .. } if *text == safety_text()
        ));
    }

    #[test]
    fn the_fullscreen_failure_keeps_its_icon_and_white_title() {
        let draws = tree_draws(
            &UpgradeView::Failed {
                kind: UpgradeKind::Firmware,
            },
            (1_280, 480),
        );

        assert!(matches!(
            &draws[1],
            Draw::Svg { icon_id: Some(id), .. } if id.to_wire() == 3
        ));
        assert!(matches!(
            &draws[2],
            Draw::Text { text, style, .. }
                if text == "Update Failed" && style.color == WHITE
        ));
    }

    fn firmware_download_tree(progress: Option<DownloadProgress>) -> Node {
        build_upgrade_tree(
            &running_view(
                UpgradeKind::Firmware,
                Some(UpgradePhase::FirmwareDownloading),
                progress,
            ),
            Surface {
                width: 1_280,
                height: 480,
                tier: SurfaceTier::Fullscreen,
            },
            test_icons(),
            &english(),
        )
    }

    fn static_key(tree: &Node) -> bmc_render::partition::StaticBytesKey {
        tree_static_key(tree).expect("BUG: the upgrade tree decodes")
    }

    fn downloaded(downloaded_bytes: u64) -> DownloadProgress {
        DownloadProgress {
            downloaded_bytes,
            total_bytes: Some(1_000_000),
        }
    }

    #[test]
    fn a_determinate_progress_step_keeps_the_static_key() {
        assert_eq!(
            static_key(&firmware_download_tree(Some(downloaded(250_000)))),
            static_key(&firmware_download_tree(Some(downloaded(750_000)))),
        );
    }

    #[test]
    fn the_bar_track_stays_in_the_static_layer() {
        let tree = firmware_download_tree(Some(downloaded(250_000)));
        let mut recoloured = tree.clone();
        let Node::Canvas { draws, .. } = &mut recoloured else {
            panic!("BUG: upgrade presentation must remain a canvas");
        };
        let track = draws
            .iter_mut()
            .find_map(|draw| {
                if let Draw::Rect { fill, .. } = draw
                    && *fill == Fill::Solid(GRAY_50)
                {
                    Some(fill)
                } else {
                    None
                }
            })
            .expect("BUG: the determinate bar has a track");
        *track = Fill::Solid(GRAY_70);
        assert_ne!(
            static_key(&tree),
            static_key(&recoloured),
            "a recoloured track must change the static layer it is in"
        );
    }

    #[test]
    fn the_static_key_holds_when_only_the_active_bar_moves() {
        let tree = firmware_download_tree(None);
        let mut moved = tree.clone();
        assert!(move_dynamic_content(&mut moved) > 0);
        assert_eq!(static_key(&tree), static_key(&moved));
    }

    #[test]
    fn every_surface_and_phase_has_a_static_key() {
        for (kind, tier, size) in SURFACES {
            for view in run_views(kind)
                .iter()
                .chain([&UpgradeView::Succeeded { kind }])
            {
                let surface = Surface {
                    width: size.0,
                    height: size.1,
                    tier,
                };
                assert!(
                    tree_static_key(&build_upgrade_tree(view, surface, test_icons(), &english()))
                        .is_ok(),
                    "{view:?} on {tier:?} {size:?}"
                );
            }
        }
    }
}
