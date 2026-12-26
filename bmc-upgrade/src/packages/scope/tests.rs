use std::collections::BTreeSet;

use super::*;
use bmc_nix::types::MergedIndex;

fn package(category: Option<&str>, installed_by: InstalledBy) -> ManifestPackage {
    ManifestPackage {
        version: "1.0.0".to_owned(),
        store_path: "/nix/store/x".to_owned(),
        category: category.map(ToOwned::to_owned),
        description: None,
        upgrade_strategy: None,
        install_strategy: None,
        installed_by,
        installed_from: "srv".to_owned(),
        pinned: None,
    }
}

fn manifest() -> Manifest {
    Manifest {
        packages: [
            ("core", package(Some("system"), InstalledBy::System)),
            ("widget-clock", package(Some("widget"), InstalledBy::System)),
            ("widget-weather", package(Some("widget"), InstalledBy::User)),
            ("widget-news", package(Some("widget"), InstalledBy::User)),
        ]
        .into_iter()
        .map(|(name, package)| (name.to_owned(), package))
        .collect(),
    }
}

fn names(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn system_scope_holds_user_widgets() {
    let scope = plan_scope(&UpgradeScope::System, &manifest());
    assert_eq!(scope.held, names(&["widget-weather", "widget-news"]));
}

#[test]
fn system_scope_promotes_clock() {
    let scope = plan_scope(&UpgradeScope::System, &manifest());
    assert_eq!(scope.promote_to_system, names(&["widget-clock"]));
}

#[test]
fn widgets_scope_holds_non_widgets() {
    let scope = plan_scope(&UpgradeScope::Widgets { only: Vec::new() }, &manifest());
    assert_eq!(scope.held, names(&["core", "widget-clock"]));
}

#[test]
fn widgets_scope_only_named() {
    let scope = plan_scope(
        &UpgradeScope::Widgets {
            only: vec!["widget-weather".to_owned()],
        },
        &manifest(),
    );
    assert_eq!(scope.held, names(&["core", "widget-clock", "widget-news"]));
}

#[test]
fn all_scope_holds_nothing() {
    let scope = plan_scope(&UpgradeScope::All, &manifest());
    assert_eq!(scope.held, names(&[]));
}

#[test]
fn system_scope_does_not_hold_a_user_installed_clock() {
    let mut manifest = manifest();
    manifest.packages.insert(
        "widget-clock".to_owned(),
        package(Some("widget"), InstalledBy::User),
    );
    let scope = plan_scope(&UpgradeScope::System, &manifest);
    assert_eq!(scope.held, names(&["widget-weather", "widget-news"]));
}

fn widget_at(store_path: &str) -> ManifestPackage {
    ManifestPackage {
        store_path: store_path.to_owned(),
        ..package(Some("widget"), InstalledBy::User)
    }
}

/// The core and two user widgets, installed at their 1.0.0 builds.
fn installed() -> Manifest {
    Manifest {
        packages: [
            (
                "core",
                ManifestPackage {
                    store_path: "/nix/store/core-1".to_owned(),
                    ..package(Some("system"), InstalledBy::System)
                },
            ),
            ("widget-weather", widget_at("/nix/store/weather-1")),
            ("widget-news", widget_at("/nix/store/news-1")),
        ]
        .into_iter()
        .map(|(name, package)| (name.to_owned(), package))
        .collect(),
    }
}

/// Entries of `(name, version, store path, wasm protocol major)`.
fn index(entries: &[(&str, &str, &str, u16)]) -> MergedIndex {
    let packages: Vec<String> = entries
        .iter()
        .map(|(name, version, store_path, major)| {
            format!(
                r#"{{"name":"{name}","version":"{version}","store_path":"{store_path}","category":"widget","metadata":{{"wasm_protocol_major":{major}}}}}"#
            )
        })
        .collect();
    let json = format!(
        r#"{{"version":1,"provenance":null,"indexes":[],"caches":[],"packages":[{}]}}"#,
        packages.join(",")
    );
    bmc_nix::index::merge_indexes(vec![bmc_nix::types::FetchedIndex {
        server_id: "srv".to_owned(),
        server_priority: 10,
        index: serde_json::from_str(&json).expect("BUG: the test index parses"),
    }])
}

/// Weather has a newer build for major 2; news has none.
fn index_with_weather_for_major_2() -> MergedIndex {
    index(&[
        ("core", "1.0.0", "/nix/store/core-1", 1),
        ("widget-weather", "1.0.0", "/nix/store/weather-1", 1),
        ("widget-weather", "2.0.0", "/nix/store/weather-2", 2),
        ("widget-news", "1.0.0", "/nix/store/news-1", 1),
    ])
}

#[test]
fn same_major_carries_nothing() {
    let compatibility = widget_compatibility(&installed(), &index_with_weather_for_major_2(), 1);
    assert_eq!(compatibility, WidgetCompatibility::default());
}

#[test]
fn new_major_with_matching_widget_is_carried() {
    let compatibility = widget_compatibility(&installed(), &index_with_weather_for_major_2(), 2);
    assert_eq!(compatibility.carried, ["widget-weather"]);
}

#[test]
fn new_major_without_matching_widget_stops_working() {
    let compatibility = widget_compatibility(&installed(), &index_with_weather_for_major_2(), 2);
    assert_eq!(compatibility.stop_working, ["widget-news"]);
}

#[test]
fn widget_needing_newer_core_is_held() {
    let manifest = installed();
    let mut scope = plan_scope(&UpgradeScope::Widgets { only: Vec::new() }, &manifest);

    let held = hold_widgets_needing_system_update(
        &manifest,
        &index_with_weather_for_major_2(),
        &mut scope,
        1,
    );

    assert_eq!(
        (held, scope.held),
        (
            vec!["widget-weather".to_owned()],
            names(&["core", "widget-weather"])
        )
    );
}

#[test]
fn installed_major_falls_back_to_the_wrapper() {
    let store = tempfile::tempdir().expect("BUG: temp dir");
    let widget = store.path().join("lib/bmc-widgets/weather");
    std::fs::create_dir_all(widget.join("bin")).expect("BUG: widget dir");
    std::fs::write(widget.join("manifest.json"), "{}").expect("BUG: widget manifest");
    std::fs::write(
        widget.join("bin/weather"),
        crate::widget_package::expected_wrapper("weather", 1),
    )
    .expect("BUG: widget wrapper");
    let mut manifest = installed();
    manifest.packages.insert(
        "widget-weather".to_owned(),
        widget_at(store.path().to_str().expect("BUG: UTF-8 path")),
    );

    let compatibility = widget_compatibility(&manifest, &index_with_weather_for_major_2(), 2);

    assert_eq!(compatibility.carried, ["widget-weather"]);
}

/// Weather and news were built for major 0; weather has a build for major 1, news only another for 0.
fn index_before_major_1() -> MergedIndex {
    index(&[
        ("widget-weather", "1.0.0", "/nix/store/weather-1", 0),
        ("widget-weather", "2.0.0", "/nix/store/weather-2", 1),
        ("widget-news", "1.0.0", "/nix/store/news-1", 0),
        ("widget-news", "1.1.0", "/nix/store/news-1.1", 0),
    ])
}

#[test]
fn a_widget_built_for_major_0_is_carried_to_its_major_1_build() {
    let compatibility = widget_compatibility(&installed(), &index_before_major_1(), 1);
    assert_eq!(compatibility.carried, ["widget-weather"]);
}

#[test]
fn a_widget_with_only_major_0_builds_stops_working_on_a_major_1_core() {
    let compatibility = widget_compatibility(&installed(), &index_before_major_1(), 1);
    assert_eq!(compatibility.stop_working, ["widget-news"]);
}

#[test]
fn a_widget_installed_outside_the_index_without_a_wrapper_is_assumed_to_survive() {
    let mut manifest = installed();
    manifest.packages.remove("widget-weather");
    manifest.packages.insert(
        "widget-news".to_owned(),
        widget_at("/nix/store/news-sideloaded"),
    );

    let compatibility = widget_compatibility(&manifest, &index_before_major_1(), 1);

    assert_eq!(compatibility, WidgetCompatibility::default());
}

#[test]
fn widgets_scope_holds_a_major_0_build_under_a_major_1_core() {
    let manifest = installed();
    let mut scope = plan_scope(&UpgradeScope::Widgets { only: Vec::new() }, &manifest);

    let held = hold_widgets_needing_system_update(
        &manifest,
        &index(&[
            ("widget-weather", "1.0.0", "/nix/store/weather-1", 1),
            ("widget-weather", "1.1.0", "/nix/store/weather-1.1", 0),
        ]),
        &mut scope,
        1,
    );

    assert_eq!(held, ["widget-weather"]);
}

#[test]
fn widgets_scope_holds_a_user_clock_needing_a_newer_core() {
    let mut manifest = installed();
    manifest
        .packages
        .insert("widget-clock".to_owned(), widget_at("/nix/store/clock-1"));
    let mut scope = plan_scope(&UpgradeScope::Widgets { only: Vec::new() }, &manifest);

    let held = hold_widgets_needing_system_update(
        &manifest,
        &index(&[
            ("widget-clock", "1.0.0", "/nix/store/clock-1", 1),
            ("widget-clock", "2.0.0", "/nix/store/clock-2", 2),
        ]),
        &mut scope,
        1,
    );

    assert_eq!(
        (held, scope.held.contains("widget-clock")),
        (vec!["widget-clock".to_owned()], true)
    );
}

fn listed(name: &str, widgets: &[InstalledWidgetPackage]) -> InstalledWidgetPackage {
    widgets
        .iter()
        .find(|widget| widget.name == name)
        .cloned()
        .expect("BUG: the widget is listed")
}

#[test]
fn installed_widgets_leave_out_system_packages() {
    let widgets = installed_widget_packages(&manifest(), None, 1);
    let mut names: Vec<&str> = widgets.iter().map(|widget| widget.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["widget-clock", "widget-news", "widget-weather"]);
}

#[test]
fn a_system_installed_widget_is_builtin() {
    let widgets = installed_widget_packages(&manifest(), None, 1);
    assert_eq!(
        (
            listed("widget-clock", &widgets).builtin,
            listed("widget-weather", &widgets).builtin
        ),
        (true, false)
    );
}

#[test]
fn without_an_index_no_update_is_listed() {
    let widgets = installed_widget_packages(&installed(), None, 1);
    assert_eq!(listed("widget-weather", &widgets).available_version, None);
}

#[test]
fn a_newer_build_is_listed_as_available() {
    let merged = index(&[
        ("widget-weather", "1.0.0", "/nix/store/weather-1", 1),
        ("widget-weather", "1.1.0", "/nix/store/weather-1.1", 1),
    ]);
    let weather = listed(
        "widget-weather",
        &installed_widget_packages(&installed(), Some(&merged), 1),
    );
    assert_eq!(
        (
            weather.available_version.as_deref(),
            weather.needs_system_update
        ),
        (Some("1.1.0"), false)
    );
}

#[test]
fn the_installed_build_is_no_update() {
    let widgets =
        installed_widget_packages(&installed(), Some(&index_with_weather_for_major_2()), 2);
    assert_eq!(listed("widget-news", &widgets).available_version, None);
}

#[test]
fn a_build_for_another_major_needs_a_system_update() {
    let widgets =
        installed_widget_packages(&installed(), Some(&index_with_weather_for_major_2()), 1);
    let weather = listed("widget-weather", &widgets);
    assert_eq!(
        (
            weather.available_version.as_deref(),
            weather.needs_system_update
        ),
        (Some("2.0.0"), true)
    );
}

#[test]
fn a_major_0_build_under_a_major_1_core_needs_a_system_update() {
    let merged = index(&[
        ("widget-weather", "1.0.0", "/nix/store/weather-1", 1),
        ("widget-weather", "1.1.0", "/nix/store/weather-1.1", 0),
    ]);
    let weather = listed(
        "widget-weather",
        &installed_widget_packages(&installed(), Some(&merged), 1),
    );
    assert!(weather.needs_system_update);
}
