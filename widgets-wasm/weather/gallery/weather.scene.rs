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

//! Every state of the forecast at every design size.

use bmc_gallery::prelude::*;
use weather::model::SizeBucket;
use weather::screens::fixtures::{self, StateFixture};
use weather::screens::weather_view;
use weather::{Params, TimeZone};

scene_meta! { title: "Widgets / Weather" }

const BUCKETS: [(SizeBucket, &str); 4] = [
    (SizeBucket::Full, "Fullscreen"),
    (SizeBucket::Large, "Large"),
    (SizeBucket::Medium, "Medium"),
    (SizeBucket::Small, "Small"),
];

fn only_size(ctx: &mut SceneCtx) -> Option<SizeBucket> {
    let labels: Vec<&str> = ["All"]
        .into_iter()
        .chain(BUCKETS.iter().map(|(_, label)| *label))
        .collect();
    let choice = ctx.select("Size", &labels, 0).get();
    choice.checked_sub(1).map(|at| BUCKETS[at].0)
}

/// The widget's own params, as a knob group.
fn widget_params(ctx: &mut SceneCtx) -> Params {
    ctx.group("Widget settings");
    let labels: Vec<&str> = TimeZone::ALL
        .iter()
        .map(|zone| zone.as_manifest_label())
        .collect();
    let zone = ctx.select("Time zone", &labels, 0).get();
    Params {
        time_zone: TimeZone::ALL[zone],
        ..fixtures::default_params()
    }
}

/// One stage per bucket, each at its design size.
fn state_stages(ctx: &mut SceneCtx, ui: &mut Ui, state: StateFixture) {
    let only = only_size(ctx);
    let params = widget_params(ctx);
    system_settings(ctx);
    ctx.wrapping_flow(
        ui,
        BUCKETS
            .into_iter()
            .filter(|(bucket, _)| only.is_none_or(|wanted| wanted == *bucket))
            .map(|(bucket, label)| {
                let view = state(fixtures::at_bucket(bucket), params.clone());
                titled(label, bucket.design_size(), move || weather_view(&view))
            }),
    );
}

#[scene(default)]
fn healthy(ctx: &mut SceneCtx, ui: &mut Ui) {
    state_stages(ctx, ui, fixtures::healthy);
}

#[scene]
fn loading(ctx: &mut SceneCtx, ui: &mut Ui) {
    state_stages(ctx, ui, fixtures::loading);
}

#[scene]
fn failed(ctx: &mut SceneCtx, ui: &mut Ui) {
    state_stages(ctx, ui, fixtures::failed);
}

#[scene]
fn stale(ctx: &mut SceneCtx, ui: &mut Ui) {
    state_stages(ctx, ui, fixtures::stale);
}

#[scene]
fn location_not_found(ctx: &mut SceneCtx, ui: &mut Ui) {
    state_stages(ctx, ui, fixtures::bad_location);
}

#[scene]
fn no_location(ctx: &mut SceneCtx, ui: &mut Ui) {
    state_stages(ctx, ui, fixtures::no_location);
}

#[scene]
fn cold(ctx: &mut SceneCtx, ui: &mut Ui) {
    ui.label(
        "Every temperature 55 °C lower: two-digit negatives, the highs included, in either unit.",
    );
    state_stages(ctx, ui, fixtures::cold);
}

#[scene]
fn hot(ctx: &mut SceneCtx, ui: &mut Ui) {
    ui.label("Every temperature 20 °C higher: three-digit highs once in Fahrenheit.");
    state_stages(ctx, ui, fixtures::hot);
}

#[scene]
fn long_location(ctx: &mut SceneCtx, ui: &mut Ui) {
    state_stages(ctx, ui, fixtures::long_location);
}
