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

use std::collections::BTreeMap;

use bmc_platform::Product;
use bmc_widget_manifest::{ParamKey, ParamValue, ViewportShape};
use indexmap::{IndexMap, indexmap};
use uuid::Uuid;

use super::params_map;
use super::widget_uuids::{CLOCK_UID, WEATHER_UID};
use crate::data::SceneCycling;
use crate::scene::{
    Scene, SceneId, SceneKind, Widget, WidgetId, WidgetPlacement, WidgetPosition, WidgetSize,
};

pub(super) fn scenes_for(product: Product) -> IndexMap<SceneId, Scene> {
    match product {
        Product::Bmc100 => deck_scenes(),
    }
}

pub(super) fn scene_cycling_for(product: Product) -> SceneCycling {
    match product {
        Product::Bmc100 => SceneCycling::default(),
    }
}

fn params(entries: &[(&str, ParamValue)]) -> BTreeMap<ParamKey, ParamValue> {
    params_map(entries).expect("BUG: invalid built-in ParamKey in default scenes")
}

fn clock_params(style: &str) -> BTreeMap<ParamKey, ParamValue> {
    params(&[
        ("clock_style", ParamValue::String(style.into())),
        ("numbers_font_style", ParamValue::String("semi-bold".into())),
        ("show_date", ParamValue::Boolean(true)),
        ("show_seconds", ParamValue::Boolean(true)),
        ("show_timezone", ParamValue::Boolean(true)),
    ])
}

fn weather_params() -> BTreeMap<ParamKey, ParamValue> {
    params(&[
        ("location", ParamValue::String("Prague".into())),
        ("time_zone", ParamValue::String("location".into())),
    ])
}

fn widget(
    type_uid: Uuid,
    shape: ViewportShape,
    position: WidgetPosition,
    placement: WidgetPlacement,
    params: BTreeMap<ParamKey, ParamValue>,
) -> Widget {
    Widget {
        id: WidgetId::generate(),
        position,
        placement,
        widget_type_id: type_uid,
        viewport_shape: shape,
        params,
        params_version: None,
        credential_bindings: BTreeMap::new(),
    }
}

fn fullscreen(
    type_uid: Uuid,
    shape: ViewportShape,
    params: BTreeMap<ParamKey, ParamValue>,
) -> Scene {
    let widget = widget(
        type_uid,
        shape,
        WidgetPosition { row: 0, col: 0 },
        WidgetPlacement::Fullscreen,
        params,
    );
    Scene {
        id: SceneId::generate(),
        enabled: true,
        cycle_duration: None,
        kind: SceneKind::Fullscreen,
        widgets: indexmap! { widget.id => widget },
    }
}

fn deck_scenes() -> IndexMap<SceneId, Scene> {
    let rect = ViewportShape::Rectangular;

    let digital = fullscreen(CLOCK_UID, rect, clock_params("digital"));
    let weather = fullscreen(WEATHER_UID, rect, weather_params());

    let combined = {
        let clock_w = widget(
            CLOCK_UID,
            rect,
            WidgetPosition { row: 0, col: 0 },
            WidgetPlacement::from(WidgetSize::Large),
            clock_params("analog_rect"),
        );
        let weather_w = widget(
            WEATHER_UID,
            rect,
            WidgetPosition { row: 0, col: 2 },
            WidgetPlacement::from(WidgetSize::Large),
            weather_params(),
        );
        Scene {
            id: SceneId::generate(),
            enabled: true,
            cycle_duration: None,
            kind: SceneKind::Combined,
            widgets: indexmap! {
                clock_w.id => clock_w,
                weather_w.id => weather_w,
            },
        }
    };

    indexmap! {
        digital.id => digital,
        weather.id => weather,
        combined.id => combined,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pinned rather than counted: what matters is which widgets, in which order.
    #[test]
    fn deck_defaults_to_clock_weather_and_both_combined() {
        let scenes = scenes_for(Product::Bmc100);
        let layout: Vec<(SceneKind, Vec<Uuid>)> = scenes
            .values()
            .map(|scene| {
                let widgets = scene.widgets.values().map(|w| w.widget_type_id).collect();
                (scene.kind.clone(), widgets)
            })
            .collect();
        assert_eq!(
            layout,
            vec![
                (SceneKind::Fullscreen, vec![CLOCK_UID]),
                (SceneKind::Fullscreen, vec![WEATHER_UID]),
                (SceneKind::Combined, vec![CLOCK_UID, WEATHER_UID]),
            ]
        );
    }

    #[test]
    fn the_platform_default_validates() {
        crate::config::Config::platform_default(Product::Bmc100)
            .validate()
            .expect("BUG: platform default must validate");
    }
}
