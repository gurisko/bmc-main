//! Which installed packages an upgrade may move: the core, the widgets, or both.

use bmc_nix::types::{InstalledBy, Manifest, ManifestPackage, MergedIndex, PlanScope};
use tracing::debug;

use super::protocol_major;

/// Packages every Deck carries, installed by the system rather than the user.
pub const BUILTIN_PACKAGES: &[&str] = &["widget-clock"];

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum UpgradeScope {
    /// The core and every widget.
    #[default]
    All,
    /// The core and the built-in packages, leaving user widgets as they are.
    System,
    /// Widgets only; an empty `only` means every widget.
    Widgets { only: Vec<String> },
}

/// Category `widget`, or no category and a widget package's name,
/// as a package added outside the catalogue has.
#[must_use]
pub fn is_widget_package(name: &str, package: &ManifestPackage) -> bool {
    match package.category.as_deref() {
        Some(category) => category == "widget",
        None => crate::widget_package::is_widget_package_name(name),
    }
}

/// A widget the user installed, the only kind a widget upgrade or a removal may touch;
/// every other package belongs to the system.
#[must_use]
pub fn is_user_widget(name: &str, package: &ManifestPackage) -> bool {
    package.installed_by == InstalledBy::User && is_widget_package(name, package)
}

/// A user widget no system update promotes to a built-in.
fn is_non_builtin_user_widget(name: &str, package: &ManifestPackage) -> bool {
    is_user_widget(name, package) && !BUILTIN_PACKAGES.contains(&name)
}

fn builtin_promotions() -> std::collections::BTreeSet<String> {
    BUILTIN_PACKAGES
        .iter()
        .map(|name| (*name).to_owned())
        .collect()
}

#[must_use]
pub fn plan_scope(scope: &UpgradeScope, manifest: &Manifest) -> PlanScope {
    match scope {
        UpgradeScope::All => PlanScope {
            promote_to_system: builtin_promotions(),
            ..PlanScope::default()
        },
        UpgradeScope::System => PlanScope {
            held: manifest
                .packages
                .iter()
                .filter(|(name, package)| is_non_builtin_user_widget(name, package))
                .map(|(name, _)| name.clone())
                .collect(),
            promote_to_system: builtin_promotions(),
        },
        UpgradeScope::Widgets { only } => PlanScope {
            held: manifest
                .packages
                .iter()
                .filter(|(name, package)| {
                    !is_user_widget(name, package) || (!only.is_empty() && !only.contains(name))
                })
                .map(|(name, _)| name.clone())
                .collect(),
            promote_to_system: std::collections::BTreeSet::new(),
        },
    }
}

/// What [`protocol_major`] reads from an entry that publishes none;
/// a build of unknown major is assumed to run, so it never blocks an update.
pub(super) const UNKNOWN_MAJOR: u16 = 0;

/// What a core update to another protocol major does to the user widgets.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WidgetCompatibility {
    /// Widgets that upgrade along with the core to a build for its major, or of unknown major.
    pub carried: Vec<String>,
    /// Widgets the index has no build of for the new major, left broken.
    pub stop_working: Vec<String>,
}

/// For a system-scope plan: widgets built for a major other than `target_core_major`.
/// A widget whose newest index entry matches is released from `held` ("carried");
/// one without such an entry stays held and is listed in `stop_working`.
#[must_use]
pub fn widget_compatibility(
    manifest: &Manifest,
    merged: &MergedIndex,
    target_core_major: u16,
) -> WidgetCompatibility {
    let mut compatibility = WidgetCompatibility::default();
    for (name, package) in &manifest.packages {
        if !is_non_builtin_user_widget(name, package) {
            continue;
        }
        let Some(installed) = installed_major(name, package, merged) else {
            debug!(
                package = name,
                "Unknown widget protocol major, assuming it survives the core update"
            );
            continue;
        };
        if installed == target_core_major {
            continue;
        }
        let planned = planned_major(name, package, merged);
        if planned == Some(target_core_major) || planned == Some(UNKNOWN_MAJOR) {
            compatibility.carried.push(name.clone());
        } else {
            compatibility.stop_working.push(name.clone());
        }
    }
    compatibility
}

/// Holds back the widgets `scope` would move to a build for a protocol major
/// other than `core_major`, returning their names.
pub fn hold_widgets_needing_system_update(
    manifest: &Manifest,
    merged: &MergedIndex,
    scope: &mut PlanScope,
    core_major: u16,
) -> Vec<String> {
    let mut held = Vec::new();
    for (name, package) in &manifest.packages {
        if scope.held.contains(name)
            || scope.promote_to_system.contains(name)
            || !is_user_widget(name, package)
        {
            continue;
        }
        let Ok(planned) = bmc_nix::index::resolve_installed_package(merged, name, package) else {
            continue;
        };
        let major = protocol_major(&planned.metadata);
        if planned.store_path == package.store_path || major == core_major {
            continue;
        }
        if major == UNKNOWN_MAJOR {
            debug!(
                package = name,
                "Unknown widget protocol major, assuming the running core runs it"
            );
            continue;
        }
        held.push(name.clone());
    }
    scope.held.extend(held.iter().cloned());
    held
}

/// An installed widget package, and the build a widget update would move it to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledWidgetPackage {
    pub name: String,
    pub version: String,
    /// Installed by the system, so only a system update changes it.
    pub builtin: bool,
    pub available_version: Option<String>,
    /// The available build is for a protocol major the running core does not speak.
    pub needs_system_update: bool,
}

/// Every installed widget package; without `merged` none has an update listed.
#[must_use]
pub fn installed_widget_packages(
    manifest: &Manifest,
    merged: Option<&MergedIndex>,
    core_major: u16,
) -> Vec<InstalledWidgetPackage> {
    manifest
        .packages
        .iter()
        .filter(|(name, package)| is_widget_package(name, package))
        .map(|(name, package)| {
            let update = merged
                .and_then(|merged| {
                    bmc_nix::index::resolve_installed_package(merged, name, package).ok()
                })
                .filter(|planned| planned.store_path != package.store_path);
            let needs_system_update = update.as_ref().is_some_and(|planned| {
                let major = protocol_major(&planned.metadata);
                major != UNKNOWN_MAJOR && major != core_major
            });
            InstalledWidgetPackage {
                name: name.clone(),
                version: package.version.clone(),
                builtin: package.installed_by == InstalledBy::System,
                available_version: update.map(|planned| planned.version),
                needs_system_update,
            }
        })
        .collect()
}

/// The major an installed widget was built for: its index entry's, else its wrapper's.
fn installed_major(name: &str, package: &ManifestPackage, merged: &MergedIndex) -> Option<u16> {
    merged
        .by_name
        .get(name)
        .into_iter()
        .flatten()
        .map(|&index| &merged.packages[index])
        .find(|entry| entry.store_path == package.store_path)
        .map(|entry| protocol_major(&entry.metadata))
        .filter(|&major| major != UNKNOWN_MAJOR)
        .or_else(|| {
            crate::widget_package::installed_protocol_major(std::path::Path::new(
                &package.store_path,
            ))
        })
}

/// The major of the build the planner would move an installed package to.
pub(super) fn planned_major(
    name: &str,
    package: &ManifestPackage,
    merged: &MergedIndex,
) -> Option<u16> {
    bmc_nix::index::resolve_installed_package(merged, name, package)
        .ok()
        .map(|planned| protocol_major(&planned.metadata))
}

#[cfg(test)]
mod tests;
