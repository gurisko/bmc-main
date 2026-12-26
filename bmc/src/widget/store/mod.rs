//! Lets a widget browse the signed catalogue and, once the user allows it,
//! install from it or uninstall a widget.

use bmc_upgrade::firmware::FirmwareIndex;
use bmc_upgrade::packages::{InstalledWidget, WidgetInstallError};
use bmc_upgrade::widget_package::{UploadPreview, WidgetUpload};
use bmc_widget_protocol::{InstallableWidgetEntry, PackageFile, WidgetInstallStatus};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};

use tokio::sync::mpsc;
use tracing::{info, warn};

use super::install_confirm::{InstallConfirm, PromptTurn, Refusal, Requester};
use crate::BmcManager;
use crate::compositor::{InstallOrigin, InstanceId, WidgetChange, WidgetReply};
use crate::installable_widgets::{InstallableCategory, InstallableWidget};
use crate::scene_controller::{SceneController, SceneError};
use crate::system_upgrade::{CatalogueChangeError, SystemUpgradeError, SystemUpgradeService};

pub(crate) trait WidgetStore: Send + Sync {
    /// Answers with one `WidgetReply::InstallableWidgets`,
    /// which may also answer the instance's other lists asked meanwhile.
    fn list(&self, instance_id: InstanceId);

    /// Answers with `WidgetReply::WidgetInstallStatus` replies under `request_id`.
    fn install(&self, instance_id: InstanceId, request_id: u32, package: String);

    /// Answers like [`WidgetStore::install`].
    fn install_file(&self, instance_id: InstanceId, request_id: u32, package: PackageFile);

    /// Answers like [`WidgetStore::install`].
    fn uninstall(&self, instance_id: InstanceId, request_id: u32, package: String);
}

pub(crate) struct UpgradeWidgetStore<T: FirmwareIndex, U: BmcManager> {
    service: SystemUpgradeService<T, U>,
    scenes: Arc<SceneController>,
    confirm: Arc<InstallConfirm>,
    reply_tx: mpsc::UnboundedSender<WidgetReply>,
    running: Errands,
}

impl<T: FirmwareIndex, U: BmcManager> UpgradeWidgetStore<T, U> {
    pub(crate) fn new(
        service: SystemUpgradeService<T, U>,
        scenes: Arc<SceneController>,
        confirm: InstallConfirm,
        reply_tx: mpsc::UnboundedSender<WidgetReply>,
    ) -> Self {
        Self {
            service,
            scenes,
            confirm: Arc::new(confirm),
            reply_tx,
            running: Errands::default(),
        }
    }
}

impl<T: FirmwareIndex, U: BmcManager> WidgetStore for UpgradeWidgetStore<T, U> {
    fn list(&self, instance_id: InstanceId) {
        let Some(running) = self.running.start(&instance_id, Errand::List) else {
            return;
        };
        let service = self.service.clone();
        let scenes = self.scenes.clone();
        let reply_tx = self.reply_tx.clone();
        tokio::spawn(async move {
            let _running = running;
            let (mut widgets, catalogued) = match service.list_catalogue_widgets().await {
                Ok(widgets) => {
                    let catalogued: Vec<String> = widgets
                        .iter()
                        .map(|(widget, _)| widget.package_name.clone())
                        .collect();
                    let entries: Vec<_> = widgets
                        .into_iter()
                        .map(|(widget, installed)| entry(widget, installed))
                        .collect();
                    (entries, catalogued)
                }
                Err(error) => {
                    warn!(%error, widget = %instance_id, "listing catalogue widgets failed");
                    (Vec::new(), Vec::new())
                }
            };
            match service.removable_widget_packages().await {
                Ok(removable) => {
                    widgets.extend(uploaded_entries(&catalogued, removable, |package| {
                        scenes.installed_widget_summary(package)
                    }));
                }
                Err(error) => {
                    warn!(%error, widget = %instance_id, "listing uploaded widgets failed");
                }
            }
            send(
                &reply_tx,
                WidgetReply::InstallableWidgets {
                    instance_id,
                    widgets,
                },
            );
        });
    }

    fn install(&self, instance_id: InstanceId, request_id: u32, package: String) {
        let Some(running) = start_change(&self.running, &self.reply_tx, &instance_id, request_id)
        else {
            return;
        };
        let service = self.service.clone();
        let scenes = self.scenes.clone();
        let confirm = Arc::clone(&self.confirm);
        let reply_tx = self.reply_tx.clone();
        tokio::spawn(async move {
            let _running = running;
            let report = reporter(&reply_tx, &instance_id, request_id);
            info!(widget = %instance_id, package, "widget asked to install a package");
            let requester = scenes.requester(&instance_id).await;
            let listing = installable_widget(&service, &instance_id, &package);
            let (turn, listed) = match reserve_listed(&confirm, requester, listing).await {
                Ok(reserved) => reserved,
                Err(refused) => return report(refused),
            };
            report(WidgetInstallStatus::Accepted);
            if !turn
                .ask(
                    listed.display_name,
                    WidgetChange::Install {
                        origin: InstallOrigin::Catalogue,
                    },
                )
                .await
            {
                return report(WidgetInstallStatus::Declined);
            }
            info!(widget = %instance_id, package, "the user allowed the install");
            let status = install_status(service.install_catalogue_widget(package).await);
            if status == WidgetInstallStatus::Succeeded {
                match uuid::Uuid::parse_str(&listed.uid) {
                    Ok(uid) => place(&scenes, uid).await,
                    Err(error) => {
                        warn!(uid = listed.uid, %error, "could not place an installed widget");
                    }
                }
            }
            report(status);
        });
    }

    fn install_file(&self, instance_id: InstanceId, request_id: u32, package: PackageFile) {
        let Some(running) = start_change(&self.running, &self.reply_tx, &instance_id, request_id)
        else {
            return;
        };
        let service = self.service.clone();
        let scenes = self.scenes.clone();
        let confirm = Arc::clone(&self.confirm);
        let reply_tx = self.reply_tx.clone();
        tokio::spawn(async move {
            let _running = running;
            let report = reporter(&reply_tx, &instance_id, request_id);
            info!(widget = %instance_id, bytes = package.0.len(), "widget asked to install a package file");
            let requester = scenes.requester(&instance_id).await;
            let uid = requester.as_ref().map(|requester| requester.uid);
            if uid.is_some_and(|uid| confirm.holds_files_back(uid)) {
                info!(widget = %instance_id, "refused a package file unread after an earlier refusal");
                return report(WidgetInstallStatus::Unavailable);
            }
            let turn = match take_turn(&confirm, requester) {
                Ok(turn) => turn,
                Err(refused) => return report(refused),
            };
            report(WidgetInstallStatus::Accepted);
            let prompted = Arc::new(AtomicBool::new(false));
            let reached = Arc::clone(&prompted);
            let on_scenes = scenes.clone();
            let upload = WidgetUpload {
                announced_bytes: u64::try_from(package.0.len()).ok(),
                nar: Box::pin(std::io::Cursor::new(package.0)),
                confirm: Some(Box::new(move |preview| {
                    Box::pin(async move {
                        let tiles = on_scenes.scenes_with_widget(preview.uid).await;
                        confirm_package_file(tiles, turn, preview, &reached).await
                    })
                })),
            };
            let installed = service.install_widget_package(upload).await;
            if let Ok(installed) = &installed {
                place(&scenes, installed.uid).await;
            }
            if let Err(error) = &installed
                && !prompted.load(Ordering::Relaxed)
                && let Some(uid) = uid
            {
                if blames_the_device(error) {
                    confirm.hold_files_back_briefly(uid);
                } else {
                    confirm.hold_files_back(uid);
                }
            }
            report(file_install_status(&installed));
        });
    }

    fn uninstall(&self, instance_id: InstanceId, request_id: u32, package: String) {
        let Some(running) = start_change(&self.running, &self.reply_tx, &instance_id, request_id)
        else {
            return;
        };
        let profile = Profile {
            service: self.service.clone(),
            scenes: self.scenes.clone(),
        };
        let confirm = Arc::clone(&self.confirm);
        let reply_tx = self.reply_tx.clone();
        tokio::spawn(async move {
            let _running = running;
            info!(widget = %instance_id, package, "widget asked to uninstall a package");
            let report = reporter(&reply_tx, &instance_id, request_id);
            uninstall(&profile, &confirm, report, &instance_id, package).await;
        });
    }
}

/// What an uninstall reads and changes.
trait WidgetRemoval {
    async fn requester(&self, instance_id: &InstanceId) -> Option<Requester>;
    async fn removable_packages(&self) -> Result<Vec<String>, CatalogueChangeError>;
    /// The uid and name of the widget `package` installed, if the registry shows one.
    fn installed_widget(&self, package: &str) -> Option<(uuid::Uuid, String)>;
    /// The uid of the widget `package` holds, read from the profile itself.
    fn installed_widget_uid(&self, package: &str) -> Option<uuid::Uuid>;
    /// Whether the registry holds a widget of `uid`.
    fn loads_widget(&self, uid: uuid::Uuid) -> bool;
    async fn scenes_with_widget(&self, uid: uuid::Uuid) -> usize;
    /// Takes the widget `uid`, if any, off every scene, then removes `package`,
    /// under the upgrade gate: a removal the profile refuses leaves the scenes changed.
    async fn remove(
        &self,
        package: String,
        uid: Option<uuid::Uuid>,
    ) -> Result<(), CatalogueChangeError>;
}

struct Profile<T: FirmwareIndex, U: BmcManager> {
    service: SystemUpgradeService<T, U>,
    scenes: Arc<SceneController>,
}

impl<T: FirmwareIndex, U: BmcManager> WidgetRemoval for Profile<T, U> {
    async fn requester(&self, instance_id: &InstanceId) -> Option<Requester> {
        self.scenes.requester(instance_id).await
    }

    async fn removable_packages(&self) -> Result<Vec<String>, CatalogueChangeError> {
        self.service.removable_widget_packages().await
    }

    fn installed_widget(&self, package: &str) -> Option<(uuid::Uuid, String)> {
        self.scenes.installed_widget(package)
    }

    fn installed_widget_uid(&self, package: &str) -> Option<uuid::Uuid> {
        self.service.installed_widget_uid(package)
    }

    fn loads_widget(&self, uid: uuid::Uuid) -> bool {
        self.scenes.widget_name(&uid).is_some()
    }

    async fn scenes_with_widget(&self, uid: uuid::Uuid) -> usize {
        self.scenes.scenes_with_widget(uid).await
    }

    async fn remove(
        &self,
        package: String,
        uid: Option<uuid::Uuid>,
    ) -> Result<(), CatalogueChangeError> {
        remove_from_scenes_and_profile(&self.scenes, &self.service, package, uid).await
    }
}

/// Takes the widget of the installed package `package` off every scene, then removes the package.
/// Refuses a package that is not a widget a user may remove, and one whose widget has no uid,
/// whose tiles would outlive it.
pub(crate) async fn remove_widget_package<T: FirmwareIndex, U: BmcManager>(
    scenes: &Arc<SceneController>,
    service: &SystemUpgradeService<T, U>,
    package: String,
) -> Result<(), CatalogueChangeError> {
    let profile = Profile {
        service: service.clone(),
        scenes: Arc::clone(scenes),
    };
    if !profile.removable_packages().await?.contains(&package) {
        return Err(CatalogueChangeError::NotInstalled);
    }
    let Some((uid, _)) = removal_target(&profile, &package) else {
        warn!(
            package,
            "refused to remove a package whose widget has no uid"
        );
        return Err(CatalogueChangeError::Failed);
    };
    profile.remove(package, uid).await
}

async fn remove_from_scenes_and_profile<T: FirmwareIndex, U: BmcManager>(
    scenes: &Arc<SceneController>,
    service: &SystemUpgradeService<T, U>,
    package: String,
    uid: Option<uuid::Uuid>,
) -> Result<(), CatalogueChangeError> {
    let scenes = Arc::clone(scenes);
    let off_its_scenes = async move {
        let Some(uid) = uid else {
            return Ok(());
        };
        scenes
            .remove_widget_everywhere(uid)
            .await
            .map(drop)
            .map_err(|error| {
                warn!(?error, %uid, "could not take the widget off its scenes");
                if matches!(error, SceneError::Reloading | SceneError::Previewed) {
                    CatalogueChangeError::Busy
                } else {
                    CatalogueChangeError::Failed
                }
            })
    };
    service
        .uninstall_widget_package(package, off_its_scenes)
        .await
}

/// Uninstall `package` for the widget `instance_id` once the user allows it,
/// taking the widget off its scenes first.
/// Nothing here waits on the requester, which may be the widget it stops.
async fn uninstall(
    profile: &impl WidgetRemoval,
    confirm: &Arc<InstallConfirm>,
    report: impl Fn(WidgetInstallStatus),
    instance_id: &InstanceId,
    package: String,
) {
    let Some(requester) = profile.requester(instance_id).await else {
        return report(WidgetInstallStatus::Unavailable);
    };
    if confirm.is_blocked(requester.uid) {
        return report(WidgetInstallStatus::Blocked);
    }
    match profile.removable_packages().await {
        Ok(removable) if removable.contains(&package) => {}
        Ok(_) => {
            warn!(widget = %instance_id, package, "refused to uninstall a package that is no widget a user installed");
            return report(WidgetInstallStatus::Unavailable);
        }
        Err(error) => {
            warn!(%error, widget = %instance_id, "listing the removable packages failed");
            return report(WidgetInstallStatus::Unavailable);
        }
    }
    // Without the uid its tiles would outlive the package, and a later package
    // claiming that uid would take over their settings and accounts.
    let Some((uid, name)) = removal_target(profile, &package) else {
        warn!(widget = %instance_id, package, "refused to uninstall a package whose widget has no uid");
        return report(WidgetInstallStatus::Unavailable);
    };
    let turn = match take_turn(confirm, Some(requester)) {
        Ok(turn) => turn,
        Err(refused) => return report(refused),
    };
    report(WidgetInstallStatus::Accepted);
    let scenes = if let Some(uid) = uid {
        profile.scenes_with_widget(uid).await
    } else {
        0
    };
    if !turn.ask(name, WidgetChange::Uninstall { scenes }).await {
        return report(WidgetInstallStatus::Declined);
    }
    info!(widget = %instance_id, package, "the user allowed the uninstall");
    report(uninstall_status(profile.remove(package, uid).await));
}

/// The widget uninstalling `package` takes off the scenes, and the name its prompt shows.
/// No widget where a loaded widget of another package has the uid the manifest names:
/// the tiles of that uid are that widget's.
fn removal_target(
    profile: &impl WidgetRemoval,
    package: &str,
) -> Option<(Option<uuid::Uuid>, String)> {
    if let Some((uid, name)) = profile.installed_widget(package) {
        return Some((Some(uid), name));
    }
    let uid = profile.installed_widget_uid(package)?;
    if profile.loads_widget(uid) {
        warn!(package, %uid, "another package's widget has the uid; leaving the scenes alone");
        return Some((None, package.to_owned()));
    }
    info!(package, %uid, "the registry lacks the package's widget; using its manifest");
    Some((Some(uid), package.to_owned()))
}

fn uninstall_status(removed: Result<(), CatalogueChangeError>) -> WidgetInstallStatus {
    match removed {
        Ok(()) => WidgetInstallStatus::Succeeded,
        Err(CatalogueChangeError::Busy) => WidgetInstallStatus::Busy,
        Err(CatalogueChangeError::NotInstalled) => WidgetInstallStatus::Unavailable,
        Err(
            CatalogueChangeError::Failed
            | CatalogueChangeError::NotForThisFirmware
            | CatalogueChangeError::NeedsSystemUpdate
            | CatalogueChangeError::NotUpdatedForThisSystem,
        ) => WidgetInstallStatus::Failed,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Errand {
    List,
    /// An install, from the catalogue or a package file, or an uninstall.
    Change,
}

/// The errands each widget instance has running, one of each kind at most,
/// so a widget calling in a loop cannot pile up catalogue reads or installs.
#[derive(Debug, Default)]
struct Errands(Arc<StdMutex<HashSet<(InstanceId, Errand)>>>);

impl Errands {
    /// Holds `errand` for `instance_id` until the returned guard drops,
    /// or `None` while the same errand already runs.
    fn start(&self, instance_id: &InstanceId, errand: Errand) -> Option<RunningErrand> {
        let key = (instance_id.clone(), errand);
        self.0
            .lock()
            .expect("BUG: running errands lock poisoned")
            .insert(key.clone())
            .then(|| RunningErrand {
                errands: Arc::clone(&self.0),
                key,
            })
    }
}

struct RunningErrand {
    errands: Arc<StdMutex<HashSet<(InstanceId, Errand)>>>,
    key: (InstanceId, Errand),
}

impl Drop for RunningErrand {
    fn drop(&mut self) {
        self.errands
            .lock()
            .expect("BUG: running errands lock poisoned")
            .remove(&self.key);
    }
}

/// Holds the instance's one install or uninstall until the guard drops,
/// or answers `request_id` busy while another runs.
fn start_change(
    running: &Errands,
    reply_tx: &mpsc::UnboundedSender<WidgetReply>,
    instance_id: &InstanceId,
    request_id: u32,
) -> Option<RunningErrand> {
    let started = running.start(instance_id, Errand::Change);
    if started.is_none() {
        reporter(reply_tx, instance_id, request_id)(WidgetInstallStatus::Busy);
    }
    started
}

/// Asks the user about the package file `preview` shows, noting in `prompted` that it did.
/// A package whose uid has `tiles` on the scenes is refused unasked:
/// it would take over their settings and the accounts bound to them.
async fn confirm_package_file(
    tiles: usize,
    turn: PromptTurn,
    preview: UploadPreview,
    prompted: &AtomicBool,
) -> Result<(), WidgetInstallError> {
    if tiles > 0 {
        return Err(WidgetInstallError::UidOnScenes {
            package_name: preview.package_name,
        });
    }
    prompted.store(true, Ordering::Relaxed);
    turn.ask(
        preview.display_name,
        WidgetChange::Install {
            origin: InstallOrigin::PackageFile,
        },
    )
    .await
    .then_some(())
    .ok_or(WidgetInstallError::NotConfirmed)
}

/// The prompt's turn for `requester`, or why the request is refused.
/// A widget the config does not hold has no app to ask for.
fn take_turn(
    confirm: &Arc<InstallConfirm>,
    requester: Option<Requester>,
) -> Result<PromptTurn, WidgetInstallStatus> {
    let requester = requester.ok_or(WidgetInstallStatus::Unavailable)?;
    confirm.reserve(requester).map_err(|refusal| match refusal {
        Refusal::Busy => WidgetInstallStatus::Busy,
        Refusal::Blocked => WidgetInstallStatus::Blocked,
    })
}

/// The prompt's turn for `requester` and the widget `listing` finds.
/// A blocked app reads no catalogue, and the turn is taken only after the listing,
/// so a request for a package nobody offers never keeps other apps busy.
async fn reserve_listed(
    confirm: &Arc<InstallConfirm>,
    requester: Option<Requester>,
    listing: impl Future<Output = Result<InstallableWidget, WidgetInstallStatus>>,
) -> Result<(PromptTurn, InstallableWidget), WidgetInstallStatus> {
    let requester = requester.ok_or(WidgetInstallStatus::Unavailable)?;
    if confirm.is_blocked(requester.uid) {
        return Err(WidgetInstallStatus::Blocked);
    }
    let listed = listing.await?;
    Ok((take_turn(confirm, Some(requester))?, listed))
}

fn reporter<'a>(
    reply_tx: &'a mpsc::UnboundedSender<WidgetReply>,
    instance_id: &'a InstanceId,
    request_id: u32,
) -> impl Fn(WidgetInstallStatus) + 'a {
    move |status| {
        send(
            reply_tx,
            WidgetReply::WidgetInstallStatus {
                instance_id: instance_id.clone(),
                request_id,
                status,
            },
        );
    }
}

/// The running firmware's widget `package`, while it is not installed,
/// or why the store refuses it.
/// An install resolves any name in the signed index, system packages included;
/// a widget may only ask for what that same index lists as a widget.
async fn installable_widget<T: FirmwareIndex, U: BmcManager>(
    service: &SystemUpgradeService<T, U>,
    instance_id: &InstanceId,
    package: &str,
) -> Result<InstallableWidget, WidgetInstallStatus> {
    let offered = |widgets: Vec<(InstallableWidget, bool)>| {
        widgets
            .into_iter()
            .find(|(widget, installed)| widget.package_name == package && !installed)
            .map(|(widget, _)| widget)
    };
    let listing_failed = |error: &SystemUpgradeError| warn!(%error, widget = %instance_id, "listing catalogue widgets failed");
    let running = service
        .list_running_catalogue_widgets()
        .await
        .inspect_err(listing_failed)
        .map_err(|_| WidgetInstallStatus::Unavailable)?;
    if let Some(widget) = offered(running) {
        return Ok(widget);
    }
    let in_newer_firmware = service
        .list_catalogue_widgets()
        .await
        .inspect_err(listing_failed)
        .ok()
        .and_then(offered)
        .is_some();
    warn!(widget = %instance_id, package, in_newer_firmware, "refused a package the running firmware does not offer to install");
    Err(if in_newer_firmware {
        WidgetInstallStatus::NeedsFirmware
    } else {
        WidgetInstallStatus::Unavailable
    })
}

/// A failed placement leaves the install standing: the widget waits in the web app's picker.
async fn place(scenes: &SceneController, uid: uuid::Uuid) {
    match scenes.place_installed_widget(uid).await {
        Ok(scene_id) => info!(
            %uid,
            %scene_id, "placed an installed widget on a scene of its own"
        ),
        Err(error) => warn!(%uid, %error, "could not place an installed widget"),
    }
}

/// Whether a package file refused before its prompt failed through no fault of its own:
/// a full flash, or a profile the device cannot read.
fn blames_the_device(error: &WidgetInstallError) -> bool {
    matches!(
        error,
        WidgetInstallError::Install(bmc_nix::upgrade::InstallError::NotEnoughSpace { .. })
            | WidgetInstallError::ReadProfile(_)
    )
}

fn file_install_status(
    installed: &Result<InstalledWidget, WidgetInstallError>,
) -> WidgetInstallStatus {
    match installed {
        Ok(_) => WidgetInstallStatus::Succeeded,
        Err(WidgetInstallError::NotConfirmed) => WidgetInstallStatus::Declined,
        Err(WidgetInstallError::ProfileBusy) => WidgetInstallStatus::Busy,
        Err(
            WidgetInstallError::AlreadyInstalled { .. }
            | WidgetInstallError::BuiltIn { .. }
            | WidgetInstallError::UidOnScenes { .. }
            | WidgetInstallError::Rejected(_)
            | WidgetInstallError::Downgrade { .. }
            | WidgetInstallError::FolderTaken { .. }
            | WidgetInstallError::UidTaken { .. },
        ) => WidgetInstallStatus::Unavailable,
        Err(
            WidgetInstallError::UploadStalled
            | WidgetInstallError::UploadAborted
            | WidgetInstallError::ReadProfile(_)
            | WidgetInstallError::Staging(_)
            | WidgetInstallError::Store(_)
            | WidgetInstallError::Install(_)
            | WidgetInstallError::Failed(_),
        ) => WidgetInstallStatus::Failed,
    }
}

fn install_status(installed: Result<(), CatalogueChangeError>) -> WidgetInstallStatus {
    match installed {
        Ok(()) => WidgetInstallStatus::Succeeded,
        Err(CatalogueChangeError::Busy) => WidgetInstallStatus::Busy,
        // The running firmware's index dropped the package after the store checked it,
        // or carries only a build for a newer core.
        Err(CatalogueChangeError::NotForThisFirmware | CatalogueChangeError::NeedsSystemUpdate) => {
            WidgetInstallStatus::NeedsFirmware
        }
        Err(CatalogueChangeError::NotUpdatedForThisSystem) => WidgetInstallStatus::Unavailable,
        Err(CatalogueChangeError::Failed | CatalogueChangeError::NotInstalled) => {
            WidgetInstallStatus::Failed
        }
    }
}

/// Entries for the removable widget packages the catalogue does not list,
/// such as one installed from an uploaded package file.
/// `installed` gives a package's manifest name and version.
fn uploaded_entries(
    catalogued: &[String],
    removable: Vec<String>,
    installed: impl Fn(&str) -> Option<(String, String)>,
) -> Vec<InstallableWidgetEntry> {
    removable
        .into_iter()
        .filter(|package| !catalogued.contains(package))
        .map(|package| {
            let (name, version) =
                installed(&package).unwrap_or_else(|| (package.clone(), String::new()));
            InstallableWidgetEntry {
                package,
                name,
                description: String::new(),
                category: String::new(),
                version,
                installed: true,
            }
        })
        .collect()
}

fn entry(widget: InstallableWidget, installed: bool) -> InstallableWidgetEntry {
    let category = match widget.category {
        InstallableCategory::Known(category) => serde_json::to_value(category)
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_default(),
        InstallableCategory::Unknown => String::new(),
    };
    InstallableWidgetEntry {
        package: widget.package_name,
        name: widget.display_name,
        description: widget.description.unwrap_or_default(),
        category,
        version: widget.version,
        installed,
    }
}

fn send(reply_tx: &mpsc::UnboundedSender<WidgetReply>, reply: WidgetReply) {
    if reply_tx.send(reply).is_err() {
        warn!("widget reply receiver gone; dropping a store reply");
    }
}

#[cfg(test)]
mod tests;
