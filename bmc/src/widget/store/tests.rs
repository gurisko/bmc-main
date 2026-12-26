use super::*;
use crate::compositor::{InstallAnswer, InstallConfirmAnswer};

#[test]
fn a_package_only_the_next_firmware_carries_needs_the_firmware() {
    assert_eq!(
        install_status(Err(CatalogueChangeError::NotForThisFirmware)),
        WidgetInstallStatus::NeedsFirmware
    );
}

#[test]
fn a_package_built_for_a_newer_core_needs_the_firmware() {
    assert_eq!(
        install_status(Err(CatalogueChangeError::NeedsSystemUpdate)),
        WidgetInstallStatus::NeedsFirmware
    );
}

#[test]
fn a_package_awaiting_a_build_for_the_running_core_is_unavailable() {
    assert_eq!(
        install_status(Err(CatalogueChangeError::NotUpdatedForThisSystem)),
        WidgetInstallStatus::Unavailable
    );
}

#[test]
fn a_package_file_named_like_a_built_in_is_refused_not_failed() {
    let built_in = Err(WidgetInstallError::BuiltIn {
        package_name: "widget-clock".to_owned(),
    });

    assert_eq!(
        file_install_status(&built_in),
        WidgetInstallStatus::Unavailable
    );
}

#[test]
fn a_package_file_the_user_refused_reads_as_declined() {
    assert_eq!(
        file_install_status(&Err(WidgetInstallError::NotConfirmed)),
        WidgetInstallStatus::Declined
    );
}

#[test]
fn a_package_file_of_an_installed_widget_is_refused_not_failed() {
    let installed = Err(WidgetInstallError::AlreadyInstalled {
        package_name: "widget-weather".to_owned(),
    });

    assert_eq!(
        file_install_status(&installed),
        WidgetInstallStatus::Unavailable
    );
}

#[test]
fn a_held_profile_reads_as_busy() {
    assert_eq!(
        install_status(Err(CatalogueChangeError::Busy)),
        WidgetInstallStatus::Busy
    );
}

fn confirm() -> Arc<InstallConfirm> {
    let (_answers, rx) = mpsc::unbounded_channel();
    let compositor: Arc<dyn crate::compositor::Compositor> =
        Arc::new(crate::compositor::testing::RecordingCompositor::default());
    Arc::new(InstallConfirm::new(compositor, rx))
}

fn app(uid: u128) -> Requester {
    Requester {
        uid: uuid::Uuid::from_u128(uid),
        name: "App".to_owned(),
    }
}

#[test]
fn a_repeated_errand_waits_for_the_running_one() {
    let errands = Errands::default();
    let instance = "app-store-1".to_owned();
    let _running = errands.start(&instance, Errand::Change);

    assert!(errands.start(&instance, Errand::Change).is_none());
}

#[test]
fn a_finished_errand_lets_the_next_one_run() {
    let errands = Errands::default();
    let instance = "app-store-1".to_owned();
    drop(errands.start(&instance, Errand::Change));

    assert!(errands.start(&instance, Errand::Change).is_some());
}

#[test]
fn a_running_errand_holds_back_no_other_errand_or_instance() {
    let errands = Errands::default();
    let _running = errands.start(&"app-store-1".to_owned(), Errand::Change);

    assert!(
        errands
            .start(&"app-store-1".to_owned(), Errand::List)
            .is_some()
            && errands
                .start(&"app-store-2".to_owned(), Errand::Change)
                .is_some()
    );
}

#[test]
fn a_change_running_turns_the_next_one_away_busy() {
    let errands = Errands::default();
    let (reply_tx, mut replies) = mpsc::unbounded_channel();
    let instance = "app-store-1".to_owned();
    let _running = start_change(&errands, &reply_tx, &instance, 1);

    assert!(start_change(&errands, &reply_tx, &instance, 2).is_none());
    assert!(matches!(
        replies.try_recv(),
        Ok(WidgetReply::WidgetInstallStatus {
            request_id: 2,
            status: WidgetInstallStatus::Busy,
            ..
        })
    ));
}

#[tokio::test]
async fn an_unknown_requester_is_unavailable() {
    assert_eq!(
        take_turn(&confirm(), None).err(),
        Some(WidgetInstallStatus::Unavailable)
    );
}

#[tokio::test]
async fn a_busy_prompt_reads_as_busy() {
    let confirm = confirm();
    let _held = take_turn(&confirm, Some(app(1))).expect("BUG: nothing holds the turn yet");

    assert_eq!(
        take_turn(&confirm, Some(app(2))).err(),
        Some(WidgetInstallStatus::Busy)
    );
}

/// An `InstallConfirm` on which `app(1)` was refused once, then refused with a block.
async fn blocking_app() -> Arc<InstallConfirm> {
    let (answers, rx) = mpsc::unbounded_channel();
    let compositor: Arc<dyn crate::compositor::Compositor> =
        Arc::new(crate::compositor::testing::RecordingCompositor::default());
    let confirm = Arc::new(InstallConfirm::new(compositor, rx));
    for (request_id, answer) in [
        (1, InstallAnswer::Decline),
        (2, InstallAnswer::DeclineAndBlock),
    ] {
        let turn = take_turn(&confirm, Some(app(1))).expect("BUG: nothing is blocked yet");
        let asking = turn.ask(
            "Weather".to_owned(),
            WidgetChange::Install {
                origin: InstallOrigin::Catalogue,
            },
        );
        let answering = async {
            tokio::task::yield_now().await;
            answers
                .send(InstallConfirmAnswer { request_id, answer })
                .expect("BUG: the router listens");
        };
        let (allowed, ()) = tokio::join!(asking, answering);
        assert!(!allowed);
    }
    confirm
}

fn weather() -> InstallableWidget {
    InstallableWidget {
        package_name: "widget-weather".to_owned(),
        uid: uuid::Uuid::from_u128(3).to_string(),
        version: "1.2.0".to_owned(),
        display_name: "Weather".to_owned(),
        subname: None,
        category: InstallableCategory::Unknown,
        description: None,
        icon: None,
        previews: Vec::new(),
        supported_viewports: Vec::new(),
    }
}

#[tokio::test(start_paused = true)]
async fn a_blocked_app_reads_as_blocked() {
    let confirm = blocking_app().await;

    assert_eq!(
        take_turn(&confirm, Some(app(1))).err(),
        Some(WidgetInstallStatus::Blocked)
    );
}

#[tokio::test(start_paused = true)]
async fn a_blocked_app_reads_no_catalogue() {
    let confirm = blocking_app().await;
    let read = std::sync::atomic::AtomicBool::new(false);

    let _ = reserve_listed(&confirm, Some(app(1)), async {
        read.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(weather())
    })
    .await;

    assert!(
        !read.load(std::sync::atomic::Ordering::SeqCst),
        "an app looping on requests while blocked must cost no catalogue read"
    );
}

#[tokio::test]
async fn a_package_the_catalogue_lacks_is_unavailable() {
    let refused = reserve_listed(&confirm(), Some(app(1)), async {
        Err(WidgetInstallStatus::Unavailable)
    })
    .await;

    assert_eq!(refused.err(), Some(WidgetInstallStatus::Unavailable));
}

#[tokio::test]
async fn listing_the_catalogue_holds_no_turn() {
    let confirm = confirm();
    let mut another_app = None;

    let _ = reserve_listed(&confirm, Some(app(1)), async {
        another_app = Some(take_turn(&confirm, Some(app(2))).err());
        Err(WidgetInstallStatus::Unavailable)
    })
    .await;

    assert_eq!(
        another_app,
        Some(None),
        "an app looping on a package nobody offers must not keep the others busy"
    );
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Removal {
    Scenes(uuid::Uuid),
    Package(String),
}

/// A profile holding [`WEATHER`], the widget [`weather_uid`] on 2 scenes,
/// which `app(1)` asks to remove.
struct FakeProfile {
    requester: std::sync::Mutex<Option<Requester>>,
    removable: Vec<String>,
    widget: Option<(uuid::Uuid, String)>,
    uid_on_disk: Option<uuid::Uuid>,
    loaded_elsewhere: Option<uuid::Uuid>,
    profile_held: bool,
    scene_removal: Result<(), CatalogueChangeError>,
    package_removal: Result<(), CatalogueChangeError>,
    lookups: std::sync::atomic::AtomicUsize,
    removals: std::sync::Mutex<Vec<Removal>>,
}

const WEATHER: &str = "widget-weather";

fn weather_uid() -> uuid::Uuid {
    uuid::Uuid::from_u128(3)
}

impl Default for FakeProfile {
    fn default() -> Self {
        Self {
            requester: std::sync::Mutex::new(Some(app(1))),
            removable: vec![WEATHER.to_owned()],
            widget: Some((weather_uid(), "Weather".to_owned())),
            uid_on_disk: Some(weather_uid()),
            loaded_elsewhere: None,
            profile_held: false,
            scene_removal: Ok(()),
            package_removal: Ok(()),
            lookups: std::sync::atomic::AtomicUsize::new(0),
            removals: std::sync::Mutex::default(),
        }
    }
}

impl FakeProfile {
    fn removals(&self) -> Vec<Removal> {
        self.removals.lock().expect("BUG: removals lock").clone()
    }
}

impl WidgetRemoval for FakeProfile {
    async fn requester(&self, _instance_id: &InstanceId) -> Option<Requester> {
        self.requester.lock().expect("BUG: requester lock").clone()
    }

    async fn removable_packages(&self) -> Result<Vec<String>, CatalogueChangeError> {
        self.lookups
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(self.removable.clone())
    }

    fn installed_widget(&self, package: &str) -> Option<(uuid::Uuid, String)> {
        (package == WEATHER).then(|| self.widget.clone()).flatten()
    }

    fn installed_widget_uid(&self, package: &str) -> Option<uuid::Uuid> {
        (package == WEATHER).then_some(self.uid_on_disk).flatten()
    }

    fn loads_widget(&self, uid: uuid::Uuid) -> bool {
        self.widget
            .as_ref()
            .is_some_and(|(loaded, _)| *loaded == uid)
            || self.loaded_elsewhere == Some(uid)
    }

    async fn scenes_with_widget(&self, uid: uuid::Uuid) -> usize {
        if uid == weather_uid() { 2 } else { 0 }
    }

    async fn remove(
        &self,
        package: String,
        uid: Option<uuid::Uuid>,
    ) -> Result<(), CatalogueChangeError> {
        if self.profile_held {
            return Err(CatalogueChangeError::Busy);
        }
        if let Some(uid) = uid {
            let mut requester = self.requester.lock().expect("BUG: requester lock");
            if requester
                .as_ref()
                .is_some_and(|requester| requester.uid == uid)
            {
                // The requester's own instance is stopped and leaves the config.
                *requester = None;
            }
            self.removals
                .lock()
                .expect("BUG: removals lock")
                .push(Removal::Scenes(uid));
            self.scene_removal?;
        }
        self.removals
            .lock()
            .expect("BUG: removals lock")
            .push(Removal::Package(package));
        self.package_removal
    }
}

struct Prompts {
    confirm: Arc<InstallConfirm>,
    compositor: Arc<crate::compositor::testing::RecordingCompositor>,
    answers: mpsc::UnboundedSender<InstallConfirmAnswer>,
}

impl Prompts {
    fn new() -> Self {
        let (answers, rx) = mpsc::unbounded_channel();
        let compositor = Arc::new(crate::compositor::testing::RecordingCompositor::default());
        let confirm = Arc::new(InstallConfirm::new(
            Arc::clone(&compositor) as Arc<dyn crate::compositor::Compositor>,
            rx,
        ));
        Self {
            confirm,
            compositor,
            answers,
        }
    }

    fn shown(&self) -> Vec<crate::compositor::InstallPrompt> {
        self.compositor
            .install_prompts
            .lock()
            .expect("BUG: install prompt lock")
            .clone()
    }

    /// Run an uninstall of `package`, giving `answer` to the prompt it shows, if any.
    async fn uninstall(
        &self,
        profile: &FakeProfile,
        package: &str,
        answer: Option<InstallAnswer>,
    ) -> Vec<WidgetInstallStatus> {
        let statuses = std::sync::Mutex::new(Vec::new());
        let instance_id = "instance-1".to_owned();
        let uninstalling = uninstall(
            profile,
            &self.confirm,
            |status| statuses.lock().expect("BUG: statuses lock").push(status),
            &instance_id,
            package.to_owned(),
        );
        let answering = async {
            let Some(answer) = answer else {
                return;
            };
            let request_id = loop {
                if let Some(prompt) = self.shown().first() {
                    break prompt.request_id;
                }
                tokio::task::yield_now().await;
            };
            self.answers
                .send(InstallConfirmAnswer { request_id, answer })
                .expect("BUG: the router listens");
        };
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            tokio::join!(uninstalling, answering)
        })
        .await
        .expect("BUG: an uninstall must finish once its prompt is answered");
        statuses.into_inner().expect("BUG: statuses lock")
    }
}

#[tokio::test]
async fn uninstalling_removes_scenes_then_the_package() {
    let profile = FakeProfile::default();

    let statuses = Prompts::new()
        .uninstall(&profile, WEATHER, Some(InstallAnswer::Accept))
        .await;

    assert_eq!(
        (statuses, profile.removals()),
        (
            vec![
                WidgetInstallStatus::Accepted,
                WidgetInstallStatus::Succeeded
            ],
            vec![
                Removal::Scenes(weather_uid()),
                Removal::Package(WEATHER.to_owned())
            ],
        ),
        "a scene left holding a removed widget would show nothing"
    );
}

#[tokio::test]
async fn the_prompt_names_the_widget_and_counts_its_scenes() {
    let prompts = Prompts::new();

    prompts
        .uninstall(
            &FakeProfile::default(),
            WEATHER,
            Some(InstallAnswer::Decline),
        )
        .await;

    let shown = prompts.shown();
    assert_eq!(
        (shown[0].name.as_str(), &shown[0].change),
        ("Weather", &WidgetChange::Uninstall { scenes: 2 })
    );
}

#[tokio::test]
async fn a_widget_the_registry_lacks_leaves_its_scenes_by_the_manifest_uid() {
    let profile = FakeProfile {
        widget: None,
        ..FakeProfile::default()
    };
    let prompts = Prompts::new();

    let statuses = prompts
        .uninstall(&profile, WEATHER, Some(InstallAnswer::Accept))
        .await;

    let shown = prompts.shown();
    assert_eq!(
        (
            statuses.last(),
            shown[0].name.as_str(),
            &shown[0].change,
            profile.removals()
        ),
        (
            Some(&WidgetInstallStatus::Succeeded),
            WEATHER,
            &WidgetChange::Uninstall { scenes: 2 },
            vec![
                Removal::Scenes(weather_uid()),
                Removal::Package(WEATHER.to_owned())
            ]
        )
    );
}

#[tokio::test]
async fn a_uid_another_package_loads_keeps_its_scenes() {
    let profile = FakeProfile {
        widget: None,
        loaded_elsewhere: Some(weather_uid()),
        ..FakeProfile::default()
    };
    let prompts = Prompts::new();

    let statuses = prompts
        .uninstall(&profile, WEATHER, Some(InstallAnswer::Accept))
        .await;

    assert_eq!(
        (
            statuses.last(),
            &prompts.shown()[0].change,
            profile.removals()
        ),
        (
            Some(&WidgetInstallStatus::Succeeded),
            &WidgetChange::Uninstall { scenes: 0 },
            vec![Removal::Package(WEATHER.to_owned())]
        ),
        "the tiles of that uid are the other package's widget"
    );
}

#[tokio::test]
async fn a_package_whose_widget_has_no_uid_is_not_removed() {
    let profile = FakeProfile {
        widget: None,
        uid_on_disk: None,
        ..FakeProfile::default()
    };
    let prompts = Prompts::new();

    let statuses = prompts.uninstall(&profile, WEATHER, None).await;

    assert_eq!(
        (statuses, prompts.shown().len(), profile.removals()),
        (vec![WidgetInstallStatus::Unavailable], 0, vec![]),
        "removing it would leave its tiles for a later package of the same uid"
    );
}

#[tokio::test]
async fn a_declined_uninstall_removes_nothing() {
    let profile = FakeProfile::default();

    let statuses = Prompts::new()
        .uninstall(&profile, WEATHER, Some(InstallAnswer::Decline))
        .await;

    assert_eq!(
        (statuses, profile.removals()),
        (
            vec![WidgetInstallStatus::Accepted, WidgetInstallStatus::Declined],
            Vec::new()
        )
    );
}

#[tokio::test]
async fn an_unremovable_package_is_never_prompted() {
    let prompts = Prompts::new();
    let profile = FakeProfile::default();

    let statuses = [
        prompts.uninstall(&profile, "core", None).await,
        prompts.uninstall(&profile, "widget-unknown", None).await,
    ];

    assert_eq!(
        (statuses, prompts.shown().len()),
        (
            [
                vec![WidgetInstallStatus::Unavailable],
                vec![WidgetInstallStatus::Unavailable]
            ],
            0
        )
    );
}

#[tokio::test(start_paused = true)]
async fn a_blocked_app_cannot_uninstall() {
    let prompts = Prompts {
        confirm: blocking_app().await,
        ..Prompts::new()
    };
    let profile = FakeProfile::default();

    let statuses = prompts.uninstall(&profile, WEATHER, None).await;

    assert_eq!(
        (
            statuses,
            profile.lookups.load(std::sync::atomic::Ordering::SeqCst)
        ),
        (vec![WidgetInstallStatus::Blocked], 0),
        "an app looping on requests while blocked must cost no profile read"
    );
}

#[tokio::test]
async fn uninstall_waits_its_turn() {
    let prompts = Prompts::new();
    let _standing =
        take_turn(&prompts.confirm, Some(app(9))).expect("BUG: nothing holds the turn yet");

    let statuses = prompts
        .uninstall(&FakeProfile::default(), WEATHER, None)
        .await;

    assert_eq!(statuses, vec![WidgetInstallStatus::Busy]);
}

#[tokio::test]
async fn a_widget_can_remove_itself() {
    let profile = FakeProfile {
        requester: std::sync::Mutex::new(Some(Requester {
            uid: weather_uid(),
            name: "Weather".to_owned(),
        })),
        ..FakeProfile::default()
    };

    let statuses = Prompts::new()
        .uninstall(&profile, WEATHER, Some(InstallAnswer::Accept))
        .await;

    assert_eq!(
        (statuses.last(), profile.removals().last()),
        (
            Some(&WidgetInstallStatus::Succeeded),
            Some(&Removal::Package(WEATHER.to_owned()))
        ),
        "the package must go once the requester itself is stopped"
    );
}

#[tokio::test]
async fn a_failed_removal_reports_failed() {
    let profile = FakeProfile {
        package_removal: Err(CatalogueChangeError::Failed),
        ..FakeProfile::default()
    };

    let statuses = Prompts::new()
        .uninstall(&profile, WEATHER, Some(InstallAnswer::Accept))
        .await;

    assert_eq!(
        (statuses, profile.removals().first()),
        (
            vec![WidgetInstallStatus::Accepted, WidgetInstallStatus::Failed],
            Some(&Removal::Scenes(weather_uid()))
        )
    );
}

#[tokio::test]
async fn a_failed_scene_removal_keeps_the_package() {
    let profile = FakeProfile {
        scene_removal: Err(CatalogueChangeError::Failed),
        ..FakeProfile::default()
    };

    let statuses = Prompts::new()
        .uninstall(&profile, WEATHER, Some(InstallAnswer::Accept))
        .await;

    assert_eq!(
        (statuses, profile.removals()),
        (
            vec![WidgetInstallStatus::Accepted, WidgetInstallStatus::Failed],
            vec![Removal::Scenes(weather_uid())]
        ),
        "a package removed under scenes still holding it would leave them showing nothing"
    );
}

#[tokio::test]
async fn busy_scenes_read_as_busy_and_keep_the_package() {
    let profile = FakeProfile {
        scene_removal: Err(CatalogueChangeError::Busy),
        ..FakeProfile::default()
    };

    let statuses = Prompts::new()
        .uninstall(&profile, WEATHER, Some(InstallAnswer::Accept))
        .await;

    assert_eq!(
        (statuses, profile.removals()),
        (
            vec![WidgetInstallStatus::Accepted, WidgetInstallStatus::Busy],
            vec![Removal::Scenes(weather_uid())]
        )
    );
}

#[tokio::test]
async fn a_held_profile_reads_as_busy_and_keeps_the_scenes() {
    let profile = FakeProfile {
        profile_held: true,
        ..FakeProfile::default()
    };

    let statuses = Prompts::new()
        .uninstall(&profile, WEATHER, Some(InstallAnswer::Accept))
        .await;

    assert_eq!(
        (statuses, profile.removals()),
        (
            vec![WidgetInstallStatus::Accepted, WidgetInstallStatus::Busy],
            Vec::new()
        )
    );
}

#[test]
fn a_package_gone_before_its_removal_reads_as_unavailable() {
    assert_eq!(
        uninstall_status(Err(CatalogueChangeError::NotInstalled)),
        WidgetInstallStatus::Unavailable
    );
}

fn installed_summary(package: &str) -> Option<(String, String)> {
    (package == "widget-uploaded").then(|| ("Uploaded".to_owned(), "0.3.1".to_owned()))
}

#[test]
fn an_uploaded_widget_is_listed_as_installed() {
    let entries = uploaded_entries(
        &["widget-weather".to_owned()],
        vec!["widget-weather".to_owned(), "widget-uploaded".to_owned()],
        installed_summary,
    );

    assert_eq!(
        entries,
        vec![InstallableWidgetEntry {
            package: "widget-uploaded".to_owned(),
            name: "Uploaded".to_owned(),
            description: String::new(),
            category: String::new(),
            version: "0.3.1".to_owned(),
            installed: true,
        }]
    );
}

#[test]
fn an_uploaded_widget_the_registry_lacks_is_listed_under_its_package() {
    let entries = uploaded_entries(&[], vec!["widget-orphan".to_owned()], installed_summary);

    assert_eq!(
        entries.first().map(|entry| entry.name.as_str()),
        Some("widget-orphan")
    );
}

#[test]
fn a_full_flash_blames_the_device() {
    assert!(blames_the_device(&WidgetInstallError::Install(
        bmc_nix::upgrade::InstallError::NotEnoughSpace {
            free_bytes: 0,
            required_bytes: 1,
            unpacked_bytes: 1,
        }
    )));
}

#[test]
fn an_oversized_package_file_blames_the_app() {
    assert!(!blames_the_device(&WidgetInstallError::Rejected(
        bmc_upgrade::widget_package::WidgetPackageError::TooLarge
    )));
}

fn package_file_preview() -> UploadPreview {
    UploadPreview {
        package_name: "widget-test_hello".to_owned(),
        uid: weather_uid(),
        display_name: "Hello".to_owned(),
    }
}

#[tokio::test(start_paused = true)]
async fn a_package_file_of_a_uid_with_tiles_is_refused_unasked() {
    let prompts = Prompts::new();
    let turn = prompts
        .confirm
        .reserve(app(1))
        .expect("BUG: a fresh app gets a turn");
    let prompted = AtomicBool::new(false);

    let answer = confirm_package_file(1, turn, package_file_preview(), &prompted).await;

    assert!(
        matches!(answer, Err(WidgetInstallError::UidOnScenes { .. })) && prompts.shown().is_empty(),
        "the package would take over the tiles' settings and accounts"
    );
}

#[tokio::test(start_paused = true)]
async fn a_package_file_refused_for_its_tiles_counts_as_never_shown() {
    let prompts = Prompts::new();
    let turn = prompts
        .confirm
        .reserve(app(1))
        .expect("BUG: a fresh app gets a turn");
    let prompted = AtomicBool::new(false);

    let _ = confirm_package_file(1, turn, package_file_preview(), &prompted).await;

    assert!(
        !prompted.load(Ordering::Relaxed),
        "nobody saw the archive unpacked for it"
    );
}

#[tokio::test]
async fn a_package_file_of_a_new_uid_is_asked_about() {
    let prompts = Prompts::new();
    let turn = prompts
        .confirm
        .reserve(app(1))
        .expect("BUG: a fresh app gets a turn");
    let prompted = AtomicBool::new(false);
    let answers = prompts.answers.clone();

    let asking = confirm_package_file(0, turn, package_file_preview(), &prompted);
    let answering = async {
        while prompts.shown().is_empty() {
            tokio::task::yield_now().await;
        }
        let request_id = prompts.shown()[0].request_id;
        answers
            .send(InstallConfirmAnswer {
                request_id,
                answer: InstallAnswer::Accept,
            })
            .expect("BUG: the prompt listens for answers");
    };
    let (answer, ()) = tokio::join!(asking, answering);

    assert!(answer.is_ok() && prompted.load(Ordering::Relaxed));
}
