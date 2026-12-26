use super::super::widget_install_tests::Rig;
use super::*;

fn write_manifest(profile_dir: &Path, packages: &[(&str, &str, InstalledBy)]) {
    let map = packages
        .iter()
        .map(|(name, version, installed_by)| {
            (
                (*name).to_owned(),
                ManifestPackage {
                    version: (*version).to_owned(),
                    store_path: format!("/nix/store/{name}-{version}"),
                    category: name.starts_with("widget-").then(|| "widget".to_owned()),
                    description: None,
                    upgrade_strategy: None,
                    install_strategy: None,
                    installed_by: installed_by.clone(),
                    installed_from: "srv".to_owned(),
                    pinned: None,
                },
            )
        })
        .collect();
    let generation_dir = profile_dir.join("1-link");
    std::fs::create_dir_all(&generation_dir).expect("BUG: create generation dir");
    bmc_nix::manifest::write_manifest(&generation_dir, &Manifest { packages: map })
        .expect("BUG: write manifest");
}

async fn upgrader_serving(dir: &Path, index: &[(&str, &str, &str)]) -> PackageUpgrader {
    let servers = dir.join("servers.json");
    let base_url = spawn_index_server(index_json(index)).await;
    write_enabled_server(&servers, &base_url);
    PackageUpgrader::new(test_nix_config(dir, &servers))
}

fn changed_names(probe: PackageProbe) -> Vec<String> {
    let PackageProbe::Available(offer) = probe else {
        panic!("expected an offer, got {probe:?}");
    };
    offer
        .preview
        .changes
        .into_iter()
        .map(|change| change.name)
        .collect()
}

#[tokio::test]
async fn system_scope_reinstalls_removed_clock() {
    let rig = Rig::new();
    let clock = rig.store_dir.join("clock");
    std::fs::create_dir_all(&clock).expect("BUG: clock store dir");
    std::fs::write(clock.join("widget.json"), "{}").expect("BUG: clock file");
    let core = rig.store_dir.join("core");
    let index = index_json(&[
        ("core", "1.0.0", core.to_str().expect("BUG: UTF-8 path")),
        (
            "widget-clock",
            "1.0.0",
            clock.to_str().expect("BUG: UTF-8 path"),
        ),
    ]);
    let servers = rig.dir.path().join("servers.json");
    write_enabled_server(&servers, &spawn_index_server(index).await);
    let lock = bmc_nix::profile::lock_profile_with_timeout(
        &rig.profile_dir,
        std::time::Duration::from_secs(5),
    )
    .await
    .expect("BUG: lock opens")
    .expect("BUG: lock is free");
    bmc_nix::removed_by_user::record_removed(&lock, &rig.profile_dir, &["widget-clock".to_owned()])
        .expect("BUG: record the removal");
    drop(lock);

    let probe = rig
        .upgrader
        .probe(None, EstimateMode::Skip, &[], &UpgradeScope::System)
        .await;
    let PackageProbe::Available(offer) = probe else {
        panic!("a removed clock must be offered again, got {probe:?}");
    };
    assert_eq!(
        offer
            .preview
            .changes
            .iter()
            .map(|change| change.name.as_str())
            .collect::<Vec<_>>(),
        ["widget-clock"]
    );

    rig.upgrader
        .apply(
            offer.index,
            Vec::new(),
            offer.scope,
            Arc::new(SilentProgress),
        )
        .await
        .expect("BUG: the apply succeeds");

    let manifest = bmc_nix::manifest::read_current_manifest(&rig.profile_dir)
        .expect("BUG: the profile has a current manifest");
    assert_eq!(
        manifest
            .packages
            .get("widget-clock")
            .map(|package| &package.installed_by),
        Some(&InstalledBy::System)
    );
    assert!(
        bmc_nix::removed_by_user::removed_by_user(&rig.profile_dir)
            .expect("BUG: the record reads")
            .is_empty()
    );
}

#[tokio::test]
async fn system_scope_fails_when_index_lacks_clock() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    write_manifest(
        &dir.path().join("profile"),
        &[("widget-clock", "1.0.0", InstalledBy::System)],
    );
    let upgrader = upgrader_serving(dir.path(), &[]).await;

    let probe = upgrader
        .probe(None, EstimateMode::Skip, &[], &UpgradeScope::System)
        .await;

    assert!(
        matches!(
            &probe,
            PackageProbe::Failed(PackageProbeError::PlanFailed(
                PackagePlanFailure::MissingSystemPackages { names }
            )) if names == &["widget-clock".to_owned()]
        ),
        "got {probe:?}"
    );
}

#[tokio::test]
async fn widgets_scope_leaves_core() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    write_manifest(
        &dir.path().join("profile"),
        &[
            ("core", "1.0.0", InstalledBy::System),
            ("widget-weather", "1.0.0", InstalledBy::User),
        ],
    );
    let upgrader = upgrader_serving(
        dir.path(),
        &[
            ("core", "2.0.0", "/nix/store/core-2.0.0"),
            ("widget-weather", "2.0.0", "/nix/store/widget-weather-2.0.0"),
        ],
    )
    .await;

    let probe = upgrader
        .probe(
            None,
            EstimateMode::Skip,
            &[],
            &UpgradeScope::Widgets { only: Vec::new() },
        )
        .await;

    assert_eq!(changed_names(probe), ["widget-weather"]);
}

#[tokio::test]
async fn system_package_is_not_removable() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    write_manifest(
        &dir.path().join("profile"),
        &[
            ("widget-clock", "1.0.0", InstalledBy::System),
            ("widget-weather", "1.0.0", InstalledBy::User),
        ],
    );
    let upgrader = upgrader_serving(dir.path(), &[]).await;

    let removable = upgrader
        .removable_widget_packages()
        .await
        .expect("BUG: the profile reads");

    assert_eq!(removable, ["widget-weather"]);
}
