use std::collections::BTreeSet;

use super::*;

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
