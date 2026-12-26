use super::*;
use bmc_upgrade::offers::PackageOffer;
use bmc_upgrade::packages::{InstallablePackage, PackageProbeError};

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Probe(UpgradeScope),
    Apply(UpgradeScope),
}

#[derive(Clone, Copy, Debug)]
enum Widgets {
    Changes,
    OnlyHeldBack,
    ProbeFails,
}

/// Offers a package change to the system scope and answers the widget scope as scripted.
#[derive(Debug)]
struct ScopedBackend {
    widgets: Widgets,
    steps: std::sync::Mutex<Vec<Step>>,
}

impl ScopedBackend {
    fn new(widgets: Widgets) -> Arc<Self> {
        Arc::new(Self {
            widgets,
            steps: std::sync::Mutex::default(),
        })
    }

    fn steps(&self) -> std::sync::MutexGuard<'_, Vec<Step>> {
        self.steps.lock().expect("BUG: step log poisoned")
    }
}

fn offer(scope: &UpgradeScope, changes_nothing: bool) -> PackageOffer {
    PackageOffer {
        index: bmc_nix::types::MergedIndex {
            packages: Vec::new(),
            by_name: std::collections::BTreeMap::new(),
        },
        manifest: bmc_nix::types::Manifest::default(),
        preview: bmc_upgrade::packages::PackagesPreview {
            changes: Vec::new(),
            download_size_bytes: None,
            unpacked_size_bytes: None,
            bmc_version: None,
            bmc_changelog: None,
            widgets_stop_working: Vec::new(),
            widgets_need_system_update: if changes_nothing {
                vec!["widget-weather".to_owned()]
            } else {
                Vec::new()
            },
        },
        scope: scope.clone(),
        changes_nothing,
    }
}

#[async_trait::async_trait]
impl PackageBackend for ScopedBackend {
    async fn install_widget_package(
        &self,
        _upload: bmc_upgrade::widget_package::WidgetUpload,
    ) -> Result<bmc_upgrade::packages::InstalledWidget, bmc_upgrade::packages::WidgetInstallError>
    {
        unreachable!("BUG: ScopedBackend does not install widget packages")
    }

    async fn gc(&self, _request: PackageGcRequest) -> Result<PackageGcOutcome, PackageGcError> {
        Ok(PackageGcOutcome::Collected)
    }

    async fn probe(
        &self,
        _firmware: Option<&str>,
        _estimate: EstimateMode,
        _install: &[String],
        scope: &UpgradeScope,
    ) -> PackageProbe {
        self.steps().push(Step::Probe(scope.clone()));
        match (scope, self.widgets) {
            (UpgradeScope::Widgets { .. }, Widgets::ProbeFails) => {
                PackageProbe::Failed(PackageProbeError::IndexFetchFailed("offline".to_owned()))
            }
            (UpgradeScope::Widgets { .. }, Widgets::OnlyHeldBack) => {
                PackageProbe::Available(offer(scope, true))
            }
            (UpgradeScope::Widgets { .. }, Widgets::Changes)
            | (UpgradeScope::All | UpgradeScope::System, _) => {
                PackageProbe::Available(offer(scope, false))
            }
        }
    }

    async fn apply(
        &self,
        _merged: bmc_nix::types::MergedIndex,
        _install: Vec<String>,
        scope: UpgradeScope,
        _progress: Arc<dyn bmc_nix::upgrade::UpgradeProgress>,
    ) -> Result<(), bmc_upgrade::packages::ApplyError> {
        self.steps().push(Step::Apply(scope));
        Ok(())
    }

    async fn list_installable_packages(
        &self,
        _firmware: Option<&str>,
    ) -> Result<Vec<InstallablePackage>, PackageProbeError> {
        Ok(Vec::new())
    }

    fn store_free_bytes(&self) -> std::io::Result<u64> {
        Ok(u64::MAX)
    }
}

/// Widgets that start and stop without a fuss, so a finished package run can refresh them.
#[derive(Debug)]
struct QuietLifecycle;

#[async_trait::async_trait]
impl WidgetLifecycle for QuietLifecycle {
    async fn stop_all_widgets(&self) {}
    async fn restart_widgets(&self) {}
    async fn refresh_widgets(&self) {}
}

async fn trigger(widgets: Widgets) -> (Result<(), SystemUpgradeError>, Vec<Step>) {
    let backend = ScopedBackend::new(widgets);
    let (timezone, timezone_receiver) = watch::channel(Timezone::default());
    let service = SystemUpgradeService::new(
        DiscoveryIndex(Ok(None)),
        &PathBuf::from("/nonexistent/upgrade.img"),
        Arc::new(StubManager::default()),
        StateService::new(),
        JobScheduler::init(timezone_receiver, None).await,
        tokio::time::Instant::now(),
        Arc::clone(&backend) as _,
        Arc::new(QuietLifecycle),
        PathBuf::from("/nonexistent/pending-install"),
    );
    let _timezone = timezone;
    service.autoupgrade_enabled.store(true, Ordering::SeqCst);
    let result = service.autoupgrade_trigger().await;
    let steps = std::mem::take(&mut *backend.steps());
    (result, steps)
}

fn widgets_scope() -> UpgradeScope {
    UpgradeScope::Widgets { only: Vec::new() }
}

#[tokio::test]
async fn automatic_upgrade_runs_system_then_widgets() {
    let (result, steps) = trigger(Widgets::Changes).await;

    assert!(result.is_ok(), "got {result:?}");
    assert_eq!(
        steps,
        vec![
            Step::Probe(UpgradeScope::System),
            Step::Apply(UpgradeScope::System),
            Step::Probe(widgets_scope()),
            Step::Apply(widgets_scope()),
        ]
    );
}

#[tokio::test]
async fn automatic_widget_failure_keeps_system_result() {
    let (result, steps) = trigger(Widgets::ProbeFails).await;

    assert!(result.is_ok(), "got {result:?}");
    assert_eq!(
        steps,
        vec![
            Step::Probe(UpgradeScope::System),
            Step::Apply(UpgradeScope::System),
            Step::Probe(widgets_scope()),
        ]
    );
}

#[tokio::test]
async fn automatic_widget_step_applies_nothing_when_widgets_are_only_held_back() {
    let (result, steps) = trigger(Widgets::OnlyHeldBack).await;

    assert!(result.is_ok(), "got {result:?}");
    assert_eq!(
        steps,
        vec![
            Step::Probe(UpgradeScope::System),
            Step::Apply(UpgradeScope::System),
            Step::Probe(widgets_scope()),
        ]
    );
}

/// Runs the steps against scripted outcomes and returns the scopes it asked for.
async fn steps_after(
    system: Result<Option<UpgradeKind>, SystemUpgradeError>,
    widgets: Result<Option<UpgradeKind>, SystemUpgradeError>,
) -> (Result<(), SystemUpgradeError>, Vec<UpgradeScope>) {
    let asked = std::sync::Mutex::new(Vec::new());
    let mut outcomes = [system, widgets].into_iter();
    let result = run_automatic_steps(|scope| {
        asked.lock().expect("BUG: scope log poisoned").push(scope);
        let outcome = outcomes
            .next()
            .expect("BUG: the steps asked for a third operation");
        async move { outcome }
    })
    .await;
    (result, asked.into_inner().expect("BUG: scope log poisoned"))
}

#[tokio::test]
async fn a_started_firmware_upgrade_leaves_widgets_for_the_next_trigger() {
    let (result, asked) = steps_after(Ok(Some(UpgradeKind::Firmware)), Ok(None)).await;

    assert!(result.is_ok(), "got {result:?}");
    assert_eq!(asked, vec![UpgradeScope::System]);
}

#[tokio::test]
async fn a_widget_step_that_finds_the_gate_taken_is_not_an_error() {
    let (result, asked) = steps_after(
        Ok(Some(UpgradeKind::Packages)),
        Err(SystemUpgradeError::UpgradeInProgress),
    )
    .await;

    assert!(result.is_ok(), "got {result:?}");
    assert_eq!(asked, vec![UpgradeScope::System, widgets_scope()]);
}

#[tokio::test]
async fn a_failed_system_step_skips_the_widgets() {
    let (result, asked) = steps_after(Err(SystemUpgradeError::NotEnoughSpace), Ok(None)).await;

    assert!(
        matches!(result, Err(SystemUpgradeError::NotEnoughSpace)),
        "got {result:?}"
    );
    assert_eq!(asked, vec![UpgradeScope::System]);
}
