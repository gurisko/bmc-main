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
    let base_url = spawn_index_server(index_json_raw(index)).await;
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
    let index = index_json_raw(&[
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

fn merged(entries: &[(&str, &str, &str)]) -> bmc_nix::types::MergedIndex {
    let raw: bmc_nix::types::PackageIndex =
        serde_json::from_str(&index_json_raw(entries)).expect("BUG: parse index");
    bmc_nix::index::merge_indexes(vec![bmc_nix::types::FetchedIndex {
        server_id: "srv".to_owned(),
        server_priority: 10,
        index: raw,
    }])
}

/// A store directory standing for the clock's build.
fn clock_build(rig: &Rig) -> String {
    let clock = rig.store_dir.join("clock");
    std::fs::create_dir_all(&clock).expect("BUG: clock store dir");
    std::fs::write(clock.join("widget.json"), "{}").expect("BUG: clock file");
    clock.to_str().expect("BUG: UTF-8 path").to_owned()
}

/// What the rig's index serves: the installed core and, when `clock` is set, the clock.
fn rig_index(rig: &Rig, clock: bool) -> bmc_nix::types::MergedIndex {
    let core = rig.store_dir.join("core");
    let core = core.to_str().expect("BUG: UTF-8 path");
    let clock_path = clock_build(rig);
    if clock {
        merged(&[
            ("core", "1.0.0", core),
            ("widget-clock", "1.0.0", &clock_path),
        ])
    } else {
        merged(&[("core", "1.0.0", core)])
    }
}

/// Adds `package` to the rig's current manifest.
fn install_into_rig(rig: &Rig, name: &str, package: ManifestPackage) {
    let mut manifest = bmc_nix::manifest::read_current_manifest(&rig.profile_dir)
        .expect("BUG: the rig has a manifest");
    manifest.packages.insert(name.to_owned(), package);
    bmc_nix::manifest::write_manifest(&rig.profile_dir.join("1-link"), &manifest)
        .expect("BUG: write manifest");
}

fn clock_package(
    installed_by: InstalledBy,
    installed_from: &str,
    version: &str,
) -> ManifestPackage {
    ManifestPackage {
        version: version.to_owned(),
        store_path: "/nix/store/old-clock".to_owned(),
        category: Some("widget".to_owned()),
        description: None,
        upgrade_strategy: None,
        install_strategy: None,
        installed_by,
        installed_from: installed_from.to_owned(),
        pinned: None,
    }
}

async fn record_removed_clock(rig: &Rig) {
    let lock = bmc_nix::profile::lock_profile_with_timeout(
        &rig.profile_dir,
        std::time::Duration::from_secs(5),
    )
    .await
    .expect("BUG: lock opens")
    .expect("BUG: lock is free");
    bmc_nix::removed_by_user::record_removed(&lock, &rig.profile_dir, &["widget-clock".to_owned()])
        .expect("BUG: record the removal");
}

fn removal_record(rig: &Rig) -> Vec<String> {
    bmc_nix::removed_by_user::removed_by_user(&rig.profile_dir)
        .expect("BUG: the record reads")
        .into_iter()
        .collect()
}

fn generations(rig: &Rig) -> Vec<String> {
    let mut entries: Vec<String> = std::fs::read_dir(&rig.profile_dir)
        .expect("BUG: profile dir")
        .map(|entry| {
            entry
                .expect("BUG: entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    entries.retain(|name| name != ".lock");
    entries.sort();
    entries
}

#[tokio::test]
async fn apply_with_an_unreadable_manifest_fails_and_changes_nothing() {
    let rig = Rig::new();
    let manifest = rig.profile_dir.join("1-link/manifest");
    std::fs::remove_file(&manifest).expect("BUG: the manifest is a plain file");
    std::fs::write(&manifest, "{").expect("BUG: corrupt the manifest");
    let before = generations(&rig);

    let result = rig
        .upgrader
        .apply(
            rig_index(&rig, true),
            Vec::new(),
            UpgradeScope::Widgets { only: Vec::new() },
            Arc::new(SilentProgress),
        )
        .await;

    assert!(
        matches!(
            result,
            Err(ApplyError::Resolve(PackageProbeError::ManifestReadFailed(
                _
            )))
        ),
        "got {result:?}"
    );
    assert_eq!(generations(&rig), before);
}

#[tokio::test]
async fn widgets_scope_apply_neither_adds_the_clock_nor_clears_its_record() {
    let rig = Rig::new();
    record_removed_clock(&rig).await;

    rig.upgrader
        .apply(
            rig_index(&rig, true),
            Vec::new(),
            UpgradeScope::Widgets { only: Vec::new() },
            Arc::new(SilentProgress),
        )
        .await
        .expect("BUG: the apply succeeds");

    let manifest = bmc_nix::manifest::read_current_manifest(&rig.profile_dir)
        .expect("BUG: the profile has a current manifest");
    assert!(!manifest.packages.contains_key("widget-clock"));
    assert_eq!(removal_record(&rig), ["widget-clock"]);
}

#[tokio::test]
async fn the_removal_record_stays_when_the_clock_was_neither_added_nor_promoted() {
    let rig = Rig::new();
    let clock = clock_build(&rig);
    install_into_rig(
        &rig,
        "widget-clock",
        ManifestPackage {
            store_path: clock,
            ..clock_package(InstalledBy::System, "srv", "1.0.0")
        },
    );
    record_removed_clock(&rig).await;

    rig.upgrader
        .apply(
            rig_index(&rig, true),
            Vec::new(),
            UpgradeScope::System,
            Arc::new(SilentProgress),
        )
        .await
        .expect("BUG: the apply succeeds");

    assert_eq!(removal_record(&rig), ["widget-clock"]);
}

#[tokio::test]
async fn system_scope_fails_when_a_promoted_user_clock_is_not_in_the_index() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    write_manifest(
        &dir.path().join("profile"),
        &[("widget-clock", "1.0.0", InstalledBy::User)],
    );
    let upgrader = upgrader_serving(dir.path(), &[]).await;

    let probe = upgrader
        .probe(None, EstimateMode::Skip, &[], &UpgradeScope::All)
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
async fn a_missing_clock_fails_when_the_index_lacks_it() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    write_manifest(&dir.path().join("profile"), &[]);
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
async fn an_upload_named_like_the_clock_is_refused() {
    let rig = Rig::new();

    let result = rig
        .install(crate::widget_package::fixtures::valid_nar("clock", "1.0.0"))
        .await;

    assert!(
        matches!(&result, Err(WidgetInstallError::BuiltIn { package_name }) if package_name == "widget-clock"),
        "got {result:?}"
    );
    assert!(!rig.profile_dir.join("2-link").exists());
}

fn installed_clock(rig: &Rig) -> ManifestPackage {
    bmc_nix::manifest::read_current_manifest(&rig.profile_dir)
        .expect("BUG: the profile has a current manifest")
        .packages
        .remove("widget-clock")
        .expect("BUG: the clock stays installed")
}

async fn apply_system_scope(rig: &Rig) {
    rig.upgrader
        .apply(
            rig_index(rig, true),
            Vec::new(),
            UpgradeScope::System,
            Arc::new(SilentProgress),
        )
        .await
        .expect("BUG: the apply succeeds");
}

/// Serves the rig's core and its clock build at 1.0.0 from an index server.
async fn serve_rig_index(rig: &Rig) {
    let core = rig.store_dir.join("core");
    let index = index_json_raw(&[
        ("core", "1.0.0", core.to_str().expect("BUG: UTF-8 path")),
        ("widget-clock", "1.0.0", &clock_build(rig)),
    ]);
    write_enabled_server(
        &rig.dir.path().join("servers.json"),
        &spawn_index_server(index).await,
    );
}

/// A clock build the index does not hold, at `version`.
fn unindexed_clock(rig: &Rig, installed_by: InstalledBy, version: &str) -> ManifestPackage {
    let path = rig.store_dir.join("unindexed-clock");
    std::fs::create_dir_all(&path).expect("BUG: clock store dir");
    ManifestPackage {
        store_path: path.to_str().expect("BUG: UTF-8 path").to_owned(),
        ..clock_package(installed_by, "local", version)
    }
}

#[tokio::test]
async fn system_scope_replaces_a_local_clock_with_the_index_build() {
    let rig = Rig::new();
    install_into_rig(
        &rig,
        "widget-clock",
        unindexed_clock(&rig, InstalledBy::User, "0.9.0"),
    );

    apply_system_scope(&rig).await;

    let clock = installed_clock(&rig);
    assert_eq!(
        (
            clock.version.as_str(),
            &clock.installed_by,
            clock.installed_from.as_str()
        ),
        ("1.0.0", &InstalledBy::System, "srv")
    );
}

#[tokio::test]
async fn system_scope_keeps_a_local_clock_newer_than_the_index() {
    let rig = Rig::new();
    install_into_rig(
        &rig,
        "widget-clock",
        unindexed_clock(&rig, InstalledBy::User, "9.0.0"),
    );

    apply_system_scope(&rig).await;

    let clock = installed_clock(&rig);
    assert_eq!(
        (clock.version.as_str(), &clock.installed_by),
        ("9.0.0", &InstalledBy::System)
    );
}

#[tokio::test]
async fn a_factory_installed_clock_needs_no_system_update() {
    let rig = Rig::new();
    install_into_rig(
        &rig,
        "widget-clock",
        ManifestPackage {
            store_path: clock_build(&rig),
            ..clock_package(InstalledBy::System, "local", "1.0.0")
        },
    );
    serve_rig_index(&rig).await;

    let probe = rig
        .upgrader
        .probe(None, EstimateMode::Skip, &[], &UpgradeScope::System)
        .await;

    assert!(matches!(probe, PackageProbe::UpToDate), "got {probe:?}");
}

#[tokio::test]
async fn a_factory_clock_newer_than_the_index_is_not_downgraded() {
    let rig = Rig::new();
    install_into_rig(
        &rig,
        "widget-clock",
        unindexed_clock(&rig, InstalledBy::System, "2.0.0"),
    );

    apply_system_scope(&rig).await;

    assert_eq!(installed_clock(&rig).version, "2.0.0");
}

#[tokio::test]
async fn a_promotion_alone_is_listed_in_the_offer() {
    let rig = Rig::new();
    install_into_rig(
        &rig,
        "widget-clock",
        ManifestPackage {
            store_path: clock_build(&rig),
            ..clock_package(InstalledBy::User, "srv", "1.0.0")
        },
    );
    serve_rig_index(&rig).await;

    let preview = offered_preview(
        rig.upgrader
            .probe(None, EstimateMode::Skip, &[], &UpgradeScope::System)
            .await,
    );

    assert_eq!(
        preview
            .changes
            .iter()
            .map(|change| (
                change.name.as_str(),
                change.version_from.as_deref(),
                change.version_to.as_deref()
            ))
            .collect::<Vec<_>>(),
        [("widget-clock", Some("1.0.0"), Some("1.0.0"))]
    );
}

#[tokio::test]
async fn a_user_installed_clock_is_not_removable() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    write_manifest(
        &dir.path().join("profile"),
        &[
            ("widget-clock", "1.0.0", InstalledBy::User),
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

/// Entries of `(name, version, wasm protocol major)`, each at `/nix/store/<name>-<version>`.
fn index_json_with_majors(entries: &[(&str, &str, u16)]) -> String {
    let packages: Vec<String> = entries
        .iter()
        .map(|(name, version, major)| {
            format!(
                r#"{{"name":"{name}","version":"{version}","store_path":"/nix/store/{name}-{version}","metadata":{{"wasm_protocol_major":{major}}}}}"#
            )
        })
        .collect();
    format!(
        r#"{{"version":{},"provenance":null,"indexes":[],"caches":[],"packages":[{}]}}"#,
        bmc_nix::index::PACKAGE_INDEX_VERSION,
        packages.join(",")
    )
}

async fn upgrader_serving_majors(dir: &Path, entries: &[(&str, &str, u16)]) -> PackageUpgrader {
    let servers = dir.join("servers.json");
    write_enabled_server(
        &servers,
        &spawn_index_server(index_json_with_majors(entries)).await,
    );
    PackageUpgrader::new(test_nix_config(dir, &servers))
}

fn offered_preview(probe: PackageProbe) -> PackagesPreview {
    let PackageProbe::Available(offer) = probe else {
        panic!("expected an offer, got {probe:?}");
    };
    offer.preview
}

/// The core moves from major 1 to major 2; weather has a build for major 2, news does not.
async fn upgrader_moving_the_core_to_major_2(dir: &Path) -> PackageUpgrader {
    write_manifest(
        &dir.join("profile"),
        &[
            ("core", "1.0.0", InstalledBy::System),
            ("widget-clock", "1.0.0", InstalledBy::System),
            ("widget-weather", "1.0.0", InstalledBy::User),
            ("widget-news", "1.0.0", InstalledBy::User),
        ],
    );
    upgrader_serving_majors(
        dir,
        &[
            ("core", "1.0.0", 1),
            ("core", "2.0.0", 2),
            ("widget-clock", "1.0.0", 1),
            ("widget-clock", "2.0.0", 2),
            ("widget-weather", "1.0.0", 1),
            ("widget-weather", "2.0.0", 2),
            ("widget-news", "1.0.0", 1),
        ],
    )
    .await
}

#[tokio::test]
async fn system_probe_carries_a_widget_built_for_the_new_core() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    let upgrader = upgrader_moving_the_core_to_major_2(dir.path()).await;

    let probe = upgrader
        .probe(None, EstimateMode::Skip, &[], &UpgradeScope::System)
        .await;

    assert_eq!(
        changed_names(probe),
        ["core", "widget-clock", "widget-weather"]
    );
}

#[tokio::test]
async fn system_probe_reports_widgets_the_new_core_breaks() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    let upgrader = upgrader_moving_the_core_to_major_2(dir.path()).await;

    let probe = upgrader
        .probe(None, EstimateMode::Skip, &[], &UpgradeScope::System)
        .await;

    assert_eq!(offered_preview(probe).widgets_stop_working, ["widget-news"]);
}

#[tokio::test]
async fn widgets_probe_holds_a_widget_built_for_a_newer_core() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    write_manifest(
        &dir.path().join("profile"),
        &[
            ("core", "1.0.0", InstalledBy::System),
            ("widget-weather", "1.0.0", InstalledBy::User),
            ("widget-news", "1.0.0", InstalledBy::User),
        ],
    );
    let running = crate::widget_package::WASM_PROTOCOL_MAJOR;
    let upgrader = upgrader_serving_majors(
        dir.path(),
        &[
            ("core", "1.0.0", running),
            ("widget-weather", "1.0.0", running),
            ("widget-weather", "2.0.0", running + 1),
            ("widget-news", "1.0.0", running),
            ("widget-news", "2.0.0", running),
        ],
    )
    .await;

    let preview = offered_preview(
        upgrader
            .probe(
                None,
                EstimateMode::Skip,
                &[],
                &UpgradeScope::Widgets { only: Vec::new() },
            )
            .await,
    );

    assert_eq!(
        (
            preview.widgets_need_system_update,
            preview
                .changes
                .into_iter()
                .map(|change| change.name)
                .collect::<Vec<_>>()
        ),
        (
            vec!["widget-weather".to_owned()],
            vec!["widget-news".to_owned()]
        )
    );
}

#[tokio::test]
async fn all_probe_keeps_a_working_widget_off_a_build_for_the_next_major() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    write_manifest(
        &dir.path().join("profile"),
        &[
            ("core", "1.0.0", InstalledBy::System),
            ("widget-clock", "1.0.0", InstalledBy::System),
            ("widget-weather", "1.0.0", InstalledBy::User),
        ],
    );
    let upgrader = upgrader_serving_majors(
        dir.path(),
        &[
            ("core", "1.0.0", 1),
            ("core", "2.0.0", 1),
            ("widget-clock", "1.0.0", 1),
            ("widget-weather", "1.0.0", 1),
            ("widget-weather", "2.0.0", 2),
        ],
    )
    .await;

    let probe = upgrader
        .probe(None, EstimateMode::Skip, &[], &UpgradeScope::All)
        .await;

    assert_eq!(changed_names(probe), ["core"]);
}

#[tokio::test]
async fn all_probe_leaves_a_widget_the_new_core_breaks_at_its_installed_build() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    write_manifest(
        &dir.path().join("profile"),
        &[
            ("core", "1.0.0", InstalledBy::System),
            ("widget-clock", "1.0.0", InstalledBy::System),
            ("widget-news", "1.0.0", InstalledBy::User),
        ],
    );
    let upgrader = upgrader_serving_majors(
        dir.path(),
        &[
            ("core", "1.0.0", 1),
            ("core", "2.0.0", 2),
            ("widget-clock", "1.0.0", 2),
            ("widget-news", "1.0.0", 1),
            ("widget-news", "2.0.0", 3),
        ],
    )
    .await;

    let preview = offered_preview(
        upgrader
            .probe(None, EstimateMode::Skip, &[], &UpgradeScope::All)
            .await,
    );

    assert_eq!(
        (
            preview
                .changes
                .into_iter()
                .map(|change| change.name)
                .collect::<Vec<_>>(),
            preview.widgets_stop_working
        ),
        (vec!["core".to_owned()], vec!["widget-news".to_owned()])
    );
}

/// The one user widget's only new build needs the core after the running one.
fn index_with_weather_for_the_next_core() -> String {
    let running = crate::widget_package::WASM_PROTOCOL_MAJOR;
    index_json_with_majors(&[
        ("core", "1.0.0", running),
        ("widget-weather", "1.0.0", running),
        ("widget-weather", "2.0.0", running + 1),
    ])
}

#[tokio::test]
async fn widgets_probe_offers_a_lone_widget_needing_a_newer_core() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    write_manifest(
        &dir.path().join("profile"),
        &[
            ("core", "1.0.0", InstalledBy::System),
            ("widget-weather", "1.0.0", InstalledBy::User),
        ],
    );
    let servers = dir.path().join("servers.json");
    write_enabled_server(
        &servers,
        &spawn_index_server(index_with_weather_for_the_next_core()).await,
    );
    let upgrader = PackageUpgrader::new(test_nix_config(dir.path(), &servers));

    let preview = offered_preview(
        upgrader
            .probe(
                None,
                EstimateMode::Estimate,
                &[],
                &UpgradeScope::Widgets { only: Vec::new() },
            )
            .await,
    );

    assert_eq!(
        (preview.changes, preview.widgets_need_system_update),
        (Vec::new(), vec!["widget-weather".to_owned()])
    );
}

#[tokio::test]
async fn an_offer_of_only_held_widgets_says_it_changes_nothing() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    write_manifest(
        &dir.path().join("profile"),
        &[
            ("core", "1.0.0", InstalledBy::System),
            ("widget-weather", "1.0.0", InstalledBy::User),
        ],
    );
    let servers = dir.path().join("servers.json");
    write_enabled_server(
        &servers,
        &spawn_index_server(index_with_weather_for_the_next_core()).await,
    );
    let upgrader = PackageUpgrader::new(test_nix_config(dir.path(), &servers));

    let probe = upgrader
        .probe(
            None,
            EstimateMode::Skip,
            &[],
            &UpgradeScope::Widgets { only: Vec::new() },
        )
        .await;

    assert!(
        matches!(&probe, PackageProbe::Available(offer) if offer.changes_nothing),
        "got {probe:?}"
    );
}

#[tokio::test]
async fn an_offer_that_moves_the_core_changes_something() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    let upgrader = upgrader_moving_the_core_to_major_2(dir.path()).await;

    let probe = upgrader
        .probe(None, EstimateMode::Skip, &[], &UpgradeScope::System)
        .await;

    assert!(
        matches!(&probe, PackageProbe::Available(offer) if !offer.changes_nothing),
        "got {probe:?}"
    );
}

fn generation_links(profile_dir: &Path) -> Vec<String> {
    let mut links: Vec<String> = std::fs::read_dir(profile_dir)
        .expect("BUG: the profile dir lists")
        .map(|entry| {
            entry
                .expect("BUG: a profile entry reads")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name.ends_with("-link"))
        .collect();
    links.sort();
    links
}

#[tokio::test]
async fn applying_an_offer_of_only_held_widgets_changes_nothing() {
    let rig = Rig::new();
    install_into_rig(
        &rig,
        "widget-weather",
        ManifestPackage {
            store_path: "/nix/store/widget-weather-1.0.0".to_owned(),
            ..clock_package(InstalledBy::User, "srv", "1.0.0")
        },
    );
    let before = generation_links(&rig.profile_dir);
    let raw: bmc_nix::types::PackageIndex =
        serde_json::from_str(&index_with_weather_for_the_next_core()).expect("BUG: parse index");
    let merged = bmc_nix::index::merge_indexes(vec![bmc_nix::types::FetchedIndex {
        server_id: "srv".to_owned(),
        server_priority: 10,
        index: raw,
    }]);

    rig.upgrader
        .apply(
            merged,
            Vec::new(),
            UpgradeScope::Widgets { only: Vec::new() },
            Arc::new(SilentProgress),
        )
        .await
        .expect("BUG: the apply succeeds");

    assert_eq!(generation_links(&rig.profile_dir), before);
}

/// The core moves from major 0 to major 1; weather has a build for major 1, news only another for 0.
async fn upgrader_moving_the_core_from_major_0_to_1(dir: &Path) -> PackageUpgrader {
    write_manifest(
        &dir.join("profile"),
        &[
            ("core", "1.0.0", InstalledBy::System),
            ("widget-clock", "1.0.0", InstalledBy::System),
            ("widget-weather", "1.0.0", InstalledBy::User),
            ("widget-news", "1.0.0", InstalledBy::User),
        ],
    );
    upgrader_serving_majors(
        dir,
        &[
            ("core", "1.0.0", 0),
            ("core", "2.0.0", 1),
            ("widget-clock", "1.0.0", 0),
            ("widget-clock", "2.0.0", 1),
            ("widget-weather", "1.0.0", 0),
            ("widget-weather", "2.0.0", 1),
            ("widget-news", "1.0.0", 0),
            ("widget-news", "1.1.0", 0),
        ],
    )
    .await
}

#[tokio::test]
async fn system_probe_from_major_0_to_1_carries_a_widget_built_for_major_1() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    let upgrader = upgrader_moving_the_core_from_major_0_to_1(dir.path()).await;

    let probe = upgrader
        .probe(None, EstimateMode::Skip, &[], &UpgradeScope::System)
        .await;

    assert_eq!(
        changed_names(probe),
        ["core", "widget-clock", "widget-weather"]
    );
}

#[tokio::test]
async fn system_probe_from_major_0_to_1_reports_a_widget_with_only_major_0_builds() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    let upgrader = upgrader_moving_the_core_from_major_0_to_1(dir.path()).await;

    let probe = upgrader
        .probe(None, EstimateMode::Skip, &[], &UpgradeScope::System)
        .await;

    assert_eq!(offered_preview(probe).widgets_stop_working, ["widget-news"]);
}

#[tokio::test]
async fn all_probe_keeps_a_widget_off_a_major_0_build_under_a_major_1_core() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    let upgrader = upgrader_moving_the_core_from_major_0_to_1(dir.path()).await;

    let probe = upgrader
        .probe(None, EstimateMode::Skip, &[], &UpgradeScope::All)
        .await;

    assert_eq!(
        changed_names(probe),
        ["core", "widget-clock", "widget-weather"]
    );
}

#[tokio::test]
async fn system_probe_to_a_major_0_core_reports_widgets_built_for_major_1() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    write_manifest(
        &dir.path().join("profile"),
        &[
            ("core", "1.0.0", InstalledBy::System),
            ("widget-clock", "1.0.0", InstalledBy::System),
            ("widget-weather", "1.0.0", InstalledBy::User),
        ],
    );
    let upgrader = upgrader_serving_majors(
        dir.path(),
        &[
            ("core", "1.0.0", 1),
            ("core", "2.0.0", 0),
            ("widget-clock", "1.0.0", 0),
            ("widget-weather", "1.0.0", 1),
        ],
    )
    .await;

    let probe = upgrader
        .probe(None, EstimateMode::Skip, &[], &UpgradeScope::System)
        .await;

    assert_eq!(
        offered_preview(probe).widgets_stop_working,
        ["widget-weather"]
    );
}

#[tokio::test]
async fn an_unreadable_removal_record_does_not_fail_a_finished_update() {
    let rig = Rig::new();
    std::fs::write(rig.profile_dir.join(".removed-by-user.json"), "{")
        .expect("BUG: corrupt the removal record");

    let result = rig
        .upgrader
        .apply(
            rig_index(&rig, true),
            Vec::new(),
            UpgradeScope::System,
            Arc::new(SilentProgress),
        )
        .await;

    assert!(result.is_ok(), "got {result:?}");
}

/// A profile holding the core, and an index adding `name` built for protocol `major`.
async fn upgrader_offering(dir: &Path, name: &str, major: u16) -> PackageUpgrader {
    write_manifest(
        &dir.join("profile"),
        &[("core", "1.0.0", InstalledBy::System)],
    );
    upgrader_serving_majors(
        dir,
        &[
            ("core", "1.0.0", crate::widget_package::WASM_PROTOCOL_MAJOR),
            (name, "1.0.0", major),
        ],
    )
    .await
}

async fn probe_widgets_installing(upgrader: &PackageUpgrader, name: &str) -> PackageProbe {
    upgrader
        .probe(
            None,
            EstimateMode::Skip,
            &[name.to_owned()],
            &UpgradeScope::Widgets { only: Vec::new() },
        )
        .await
}

#[tokio::test]
async fn widgets_probe_holds_an_install_built_for_a_newer_core() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    let upgrader = upgrader_offering(
        dir.path(),
        "widget-photo",
        crate::widget_package::WASM_PROTOCOL_MAJOR + 1,
    )
    .await;

    let preview = offered_preview(probe_widgets_installing(&upgrader, "widget-photo").await);

    assert_eq!(
        (preview.changes, preview.widgets_need_system_update),
        (Vec::new(), vec!["widget-photo".to_owned()])
    );
}

#[tokio::test]
async fn widgets_probe_refuses_an_install_built_for_an_older_core() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    let mut upgrader = upgrader_offering(dir.path(), "widget-photo", 0).await;
    upgrader.running_major = 1;

    let probe = probe_widgets_installing(&upgrader, "widget-photo").await;

    assert!(
        matches!(
            &probe,
            PackageProbe::Failed(PackageProbeError::InstallTargetUnavailable { package })
                if package == "widget-photo"
        ),
        "got {probe:?}"
    );
}

#[tokio::test]
async fn widgets_probe_refuses_an_install_that_is_not_a_widget() {
    let dir = tempfile::tempdir().expect("BUG: tempdir");
    let upgrader = upgrader_offering(
        dir.path(),
        "bos-avahi",
        crate::widget_package::WASM_PROTOCOL_MAJOR,
    )
    .await;

    let probe = probe_widgets_installing(&upgrader, "bos-avahi").await;

    assert!(
        matches!(
            &probe,
            PackageProbe::Failed(PackageProbeError::InstallTargetUnavailable { package })
                if package == "bos-avahi"
        ),
        "got {probe:?}"
    );
}
