//! The RPCs that update, install and remove widgets apart from the core.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};

use bmc_grpc::web::{
    CheckForUpgradeRequest, UpgradeScope as WireScope, UpgradeService as GrpcUpgradeService,
};
use bmc_nix::types::{InstalledBy, Manifest, ManifestPackage, MergedIndex};
use bmc_platform::BosPlatform;
use bmc_scheduler::JobScheduler;
use bmc_shared_time::time::Timezone;
use bmc_upgrade::firmware::{FirmwareDownloadError, FirmwareIndex, UpgradeMetadata};
use bmc_upgrade::packages::{
    ApplyError, EstimateMode, InstallablePackage, InstalledWidget, PackageBackend, PackageGcError,
    PackageGcOutcome, PackageGcRequest, PackageProbe, PackageProbeError, UpgradeScope,
    WidgetInstallError,
};
use bmc_upgrade::widget_package::WidgetUpload;
use buffa_types::google::protobuf::{Empty, StringValue};
use connectrpc::ErrorCode;
use tokio::sync::watch;

use super::{no_session, wire_request};
use crate::scene;
use crate::scene_controller::tests::{Fixture, fixture};
use crate::system_upgrade::{StateService, SystemUpgradeService, WidgetLifecycle};
use crate::test_support::StubManager;
use crate::web::grpc::upgrade_service::UpgradeService;

const UNREACHABLE: &str = "BUG: these tests do not reach this backend method";

/// Records the scopes it is asked to probe, and holds a profile but reaches no index.
#[derive(Debug, Default)]
struct RecordingBackend {
    probed: StdMutex<Vec<(Option<String>, UpgradeScope)>>,
    removed: StdMutex<Vec<Vec<String>>>,
    removable: Vec<String>,
    manifest_uid: Option<uuid::Uuid>,
    install: Option<fn() -> Result<(), ApplyError>>,
}

impl RecordingBackend {
    fn probed(&self) -> Vec<(Option<String>, UpgradeScope)> {
        self.probed.lock().expect("BUG: probed poisoned").clone()
    }

    fn removed(&self) -> Vec<Vec<String>> {
        self.removed.lock().expect("BUG: removed poisoned").clone()
    }
}

fn installed(installed_by: InstalledBy) -> ManifestPackage {
    ManifestPackage {
        version: "1.0.0".to_owned(),
        store_path: "/nix/store/x".to_owned(),
        category: Some("widget".to_owned()),
        description: None,
        upgrade_strategy: None,
        install_strategy: None,
        installed_by,
        installed_from: "srv".to_owned(),
        pinned: None,
    }
}

#[async_trait::async_trait]
impl PackageBackend for RecordingBackend {
    async fn probe(
        &self,
        firmware: Option<&str>,
        _estimate: EstimateMode,
        _install: &[String],
        scope: &UpgradeScope,
    ) -> PackageProbe {
        self.probed
            .lock()
            .expect("BUG: probed poisoned")
            .push((firmware.map(str::to_owned), scope.clone()));
        PackageProbe::UpToDate
    }
    async fn read_manifest(&self) -> Result<Manifest, PackageProbeError> {
        Ok(Manifest {
            packages: BTreeMap::from([
                ("widget-clock".to_owned(), installed(InstalledBy::System)),
                ("widget-weather".to_owned(), installed(InstalledBy::User)),
            ]),
        })
    }
    async fn fetch_index(&self, _firmware: Option<&str>) -> Result<MergedIndex, PackageProbeError> {
        Err(PackageProbeError::IndexFetchFailed(
            "no server in the test".to_owned(),
        ))
    }
    async fn install_packages(
        &self,
        _firmware: Option<&str>,
        _install: &[String],
    ) -> Result<(), ApplyError> {
        (self.install.expect(UNREACHABLE))()
    }
    async fn remove_packages(&self, remove: &[String]) -> Result<(), ApplyError> {
        self.removed
            .lock()
            .expect("BUG: removed poisoned")
            .push(remove.to_vec());
        Ok(())
    }
    async fn removable_widget_packages(&self) -> Result<Vec<String>, PackageProbeError> {
        Ok(self.removable.clone())
    }
    fn installed_widget_uid(&self, _package: &str) -> Option<uuid::Uuid> {
        self.manifest_uid
    }
    async fn gc(&self, _request: PackageGcRequest) -> Result<PackageGcOutcome, PackageGcError> {
        unimplemented!("{UNREACHABLE}")
    }
    async fn apply(
        &self,
        _merged: MergedIndex,
        _install: Vec<String>,
        _scope: UpgradeScope,
        _progress: Arc<dyn bmc_nix::upgrade::UpgradeProgress>,
    ) -> Result<(), ApplyError> {
        unimplemented!("{UNREACHABLE}")
    }
    async fn list_installable_packages(
        &self,
        _firmware: Option<&str>,
    ) -> Result<Vec<InstallablePackage>, PackageProbeError> {
        unimplemented!("{UNREACHABLE}")
    }
    async fn install_widget_package(
        &self,
        _upload: WidgetUpload,
    ) -> Result<InstalledWidget, WidgetInstallError> {
        unimplemented!("{UNREACHABLE}")
    }
    fn store_free_bytes(&self) -> std::io::Result<u64> {
        unimplemented!("{UNREACHABLE}")
    }
}

/// Offers no firmware and counts how often it is asked.
#[derive(Debug, Default)]
struct CountingIndex(Arc<AtomicUsize>);

#[async_trait::async_trait]
impl FirmwareIndex for CountingIndex {
    async fn get_available_releases(
        &self,
        _client: &reqwest::Client,
        _platform: BosPlatform,
        _version: String,
    ) -> Result<Option<Vec<UpgradeMetadata>>, FirmwareDownloadError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(None)
    }
}

#[derive(Debug)]
struct IdleLifecycle;

#[async_trait::async_trait]
impl WidgetLifecycle for IdleLifecycle {
    async fn stop_all_widgets(&self) {
        unimplemented!("{UNREACHABLE}")
    }
    async fn restart_widgets(&self) {
        unimplemented!("{UNREACHABLE}")
    }
    async fn refresh_widgets(&self) {}
}

struct Deck {
    service: UpgradeService<StubManager, CountingIndex>,
    firmware_checks: Arc<AtomicUsize>,
    scenes: Fixture,
    _temp: tempfile::TempDir,
    _timezone: watch::Sender<Timezone>,
}

impl Deck {
    async fn with(backend: Arc<RecordingBackend>) -> Self {
        let (temp, scenes) = fixture().await;
        let (timezone, timezone_receiver) = watch::channel(Timezone::default());
        let firmware_checks = Arc::new(AtomicUsize::new(0));
        let upgrades = SystemUpgradeService::new(
            CountingIndex(Arc::clone(&firmware_checks)),
            &temp.path().join("upgrade.img"),
            Arc::new(StubManager::default()),
            StateService::new(),
            JobScheduler::init(timezone_receiver, None).await,
            tokio::time::Instant::now(),
            backend,
            Arc::new(IdleLifecycle),
            temp.path().join("pending-install.json"),
        );
        let capabilities =
            bmc_platform::HardwareProfile::for_product(bmc_platform::Product::Bmc100)
                .capabilities();
        let service = UpgradeService::new(
            upgrades,
            Arc::clone(&scenes.config),
            &capabilities,
            Arc::clone(&scenes.scenes),
        );
        Self {
            service,
            firmware_checks,
            scenes,
            _temp: temp,
            _timezone: timezone,
        }
    }

    async fn check(&self, scope: WireScope, update_widgets: &[&str]) {
        wire_request!(
            request,
            CheckForUpgradeRequest {
                scope: scope.into(),
                update_widgets: update_widgets
                    .iter()
                    .map(|name| (*name).to_owned())
                    .collect(),
                ..Default::default()
            }
        );
        self.service
            .check_for_upgrade(no_session(), request)
            .await
            .expect("BUG: the check succeeds");
    }

    async fn remove(&self, package: &str) -> Result<(), ErrorCode> {
        wire_request!(request, named(package));
        self.service
            .remove_widget_package(no_session(), request)
            .await
            .map(drop)
            .map_err(|error| error.code)
    }

    async fn shut_down(self) {
        self.scenes.coordinator.shutdown_widget_manager().await;
    }
}

fn named(package: &str) -> StringValue {
    StringValue {
        value: package.to_owned(),
        ..Default::default()
    }
}

#[tokio::test(start_paused = true)]
async fn unspecified_scope_plans_everything() {
    let backend = Arc::new(RecordingBackend::default());
    let deck = Deck::with(Arc::clone(&backend)).await;

    deck.check(WireScope::Unspecified, &[]).await;

    assert_eq!(backend.probed(), vec![(None, UpgradeScope::All)]);
    deck.shut_down().await;
}

#[tokio::test(start_paused = true)]
async fn system_scope_check_passes_system() {
    let backend = Arc::new(RecordingBackend::default());
    let deck = Deck::with(Arc::clone(&backend)).await;

    deck.check(WireScope::System, &["widget-weather"]).await;

    assert_eq!(backend.probed(), vec![(None, UpgradeScope::System)]);
    deck.shut_down().await;
}

#[tokio::test(start_paused = true)]
async fn widgets_scope_check_skips_firmware_probe() {
    let backend = Arc::new(RecordingBackend::default());
    let deck = Deck::with(Arc::clone(&backend)).await;

    deck.check(WireScope::Widgets, &["widget-weather"]).await;

    assert_eq!(
        (
            deck.firmware_checks.load(Ordering::SeqCst),
            backend.probed()
        ),
        (
            0,
            vec![(
                None,
                UpgradeScope::Widgets {
                    only: vec!["widget-weather".to_owned()]
                }
            )]
        )
    );
    deck.shut_down().await;
}

#[tokio::test(start_paused = true)]
async fn remove_builtin_widget_is_not_found() {
    let backend = Arc::new(RecordingBackend {
        removable: vec!["widget-weather".to_owned()],
        ..RecordingBackend::default()
    });
    let deck = Deck::with(Arc::clone(&backend)).await;

    let result = deck.remove("widget-clock").await;

    assert_eq!(
        (result, backend.removed()),
        (Err(ErrorCode::NotFound), Vec::<Vec<String>>::new())
    );
    deck.shut_down().await;
}

#[tokio::test(start_paused = true)]
async fn remove_widget_takes_it_off_scenes() {
    let uid = uuid::Uuid::new_v4();
    let backend = Arc::new(RecordingBackend {
        removable: vec!["widget-weather".to_owned()],
        manifest_uid: Some(uid),
        ..RecordingBackend::default()
    });
    let deck = Deck::with(Arc::clone(&backend)).await;
    let tile = scene::Scene::fullscreen(uid, BTreeMap::new());
    deck.scenes
        .config
        .write()
        .await
        .scenes_mut()
        .insert(tile.id, tile);

    let result = deck.remove("widget-weather").await;

    let still_placed = deck
        .scenes
        .config
        .read()
        .await
        .scenes()
        .values()
        .flat_map(|scene| scene.widgets.values())
        .any(|widget| widget.widget_type_id == uid);
    assert_eq!(
        (result, still_placed, backend.removed()),
        (Ok(()), false, vec![vec!["widget-weather".to_owned()]])
    );
    deck.shut_down().await;
}

#[tokio::test(start_paused = true)]
async fn list_installed_widgets_without_index() {
    let deck = Deck::with(Arc::new(RecordingBackend::default())).await;
    wire_request!(request, Empty::default());

    let listed = deck
        .service
        .list_installed_widgets(no_session(), request)
        .await
        .expect("BUG: the profile lists without an index")
        .body;

    let mut widgets: Vec<(String, bool)> = listed
        .widgets
        .iter()
        .map(|widget| (widget.package_name.clone(), widget.builtin))
        .collect();
    widgets.sort();
    assert_eq!(
        (widgets, listed.catalog_reachable),
        (
            vec![
                ("widget-clock".to_owned(), true),
                ("widget-weather".to_owned(), false)
            ],
            false
        )
    );
    deck.shut_down().await;
}

#[tokio::test(start_paused = true)]
async fn a_widget_for_a_newer_core_needs_a_system_update_first() {
    let backend = Arc::new(RecordingBackend {
        install: Some(|| {
            Err(ApplyError::NeedsSystemUpdate {
                package: "widget-weather".to_owned(),
            })
        }),
        ..RecordingBackend::default()
    });
    let deck = Deck::with(backend).await;
    wire_request!(request, named("widget-weather"));

    let error = deck
        .service
        .install_widget(no_session(), request)
        .await
        .expect_err("a widget the running core cannot run is refused");

    assert_eq!(error.code, ErrorCode::FailedPrecondition);
    deck.shut_down().await;
}
