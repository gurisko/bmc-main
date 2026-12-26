//! Which installed packages an upgrade may move: the core, the widgets, or both.

use bmc_nix::types::{InstalledBy, Manifest, ManifestPackage, PlanScope};

/// Packages every Deck carries, installed by the system rather than the user.
pub const BUILTIN_PACKAGES: &[&str] = &["widget-clock"];

#[derive(Debug, Clone, PartialEq, Eq, Default)]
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
                .filter(|(name, package)| {
                    is_user_widget(name, package) && !BUILTIN_PACKAGES.contains(&name.as_str())
                })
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

#[cfg(test)]
mod tests;
