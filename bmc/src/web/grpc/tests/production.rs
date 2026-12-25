// Copyright (C) 2026  Braiins Forge s.r.o.
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.
//
// Braiins Systems s.r.o. and Braiins Forge s.r.o. each reserve the right
// to grant any party a license to this program, or any part thereof,
// under any terms, and such a grant shall be considered distinct from
// the grant above.

//! The production gRPC routes of a full [`App`] over stub hardware.

use super::super::*;
use super::{grpc, grpc_web, transport, violation_fields};
use crate::backlight::DisplayBacklightDriver;
use crate::bootloader_config::BootloaderConfig;
use crate::compositor::SettingUpdate;
use crate::compositor::testing::RecordingCompositor;
use crate::i18n::Languages;
use crate::session;
use crate::test_support::{StubFirmwareIndex, StubPackageBackend};
use crate::{App, BmcManager, Configuration, UpgradeError, UpgradeMarker};
use axum_extra::extract::cookie::Cookie;
use bmc_button::{ButtonEventStream, Buttons};
use bmc_grpc::web::{
    InitialSetupServiceClient, NetworkConfig, NetworkConfigStatic, NetworkServiceClient,
    SettingsRequest, SystemServiceClient, UpgradeServiceClient, network_config::Protocol,
};
use bmc_led::led_driver::LedDriver;
use bmc_net::mock::MockNetworkManager;
use bmc_platform::{BosPlatform, BosVersion, HardwareProfile, Product};
use bmc_shared_time::time::Timezone;
use buffa_types::google::protobuf::Empty;
use connectrpc::ErrorCode;
use connectrpc::client::ServiceTransport;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::str::FromStr;
use tokio::sync::{Mutex, watch};

const UNREACHABLE: &str = "BUG: session manager is not called by these tests";
const MANAGER_UNREACHABLE: &str = "BUG: these tests do not call this manager method";

#[derive(Clone, Debug)]
pub(super) struct StubSession;

impl session::Handle for StubSession {
    fn is_valid(&self) -> bool {
        true
    }

    fn id(&self) -> String {
        "test-session".to_owned()
    }
}

#[derive(Debug, Default)]
pub(super) struct StubSessionManager;

#[async_trait::async_trait]
impl session::Manager for StubSessionManager {
    type Error = std::io::Error;
    type Session = StubSession;

    const SESSION_TIMEOUT: u32 = 0;

    async fn login(
        &self,
        _password: &str,
    ) -> Result<Cookie<'static>, session::LoginError<Self::Error>> {
        unimplemented!("{UNREACHABLE}")
    }

    async fn logout(&self, _session: Self::Session) -> Result<Cookie<'static>, Self::Error> {
        unimplemented!("{UNREACHABLE}")
    }

    async fn logout_all_related(&self, _session: Self::Session) -> Result<(), Self::Error> {
        unimplemented!("{UNREACHABLE}")
    }

    async fn extend(&self, _session: Self::Session) -> Result<Cookie<'static>, Self::Error> {
        unimplemented!("{UNREACHABLE}")
    }

    async fn find(&self, _cookies: &[Cookie<'_>]) -> Result<Self::Session, Self::Error> {
        unimplemented!("{UNREACHABLE}")
    }
}

#[derive(Clone, Debug)]
struct StubBacklightDriver;

impl DisplayBacklightDriver for StubBacklightDriver {
    fn init(&mut self) -> anyhow::Result<()> {
        Ok(())
    }

    fn change_state(&self, _enabled: bool) -> anyhow::Result<()> {
        Ok(())
    }

    fn state(&self) -> anyhow::Result<bool> {
        Ok(true)
    }

    fn brightness(&self) -> anyhow::Result<u8> {
        Ok(100)
    }

    fn max_brightness(&self) -> u8 {
        u8::MAX
    }

    fn set_brightness(&self, _value: u8) -> anyhow::Result<()> {
        Ok(())
    }
}

#[derive(Debug)]
struct StubButtons;

impl Buttons for StubButtons {
    fn to_stream(&self) -> anyhow::Result<ButtonEventStream> {
        Ok(Box::pin(futures::stream::empty()))
    }
}

#[derive(Debug)]
pub(super) struct StubBmcManager {
    network_manager: MockNetworkManager,
    timezone_sender: watch::Sender<Timezone>,
}

impl StubBmcManager {
    pub(super) fn with_network(network_manager: MockNetworkManager) -> Self {
        Self {
            network_manager,
            timezone_sender: watch::channel(Timezone::default()).0,
        }
    }
}

impl Default for StubBmcManager {
    fn default() -> Self {
        Self::with_network(MockNetworkManager::with_provisioning(false, true))
    }
}

#[async_trait::async_trait]
impl BmcManager for StubBmcManager {
    type SessionManager = StubSessionManager;
    type Error = std::io::Error;

    async fn version(&self) -> Option<BosVersion> {
        Some(BosVersion::new(&"current", &"current"))
    }

    async fn packages_version(&self) -> Option<String> {
        Some("2026.09.18-39e9db98-26.10".to_owned())
    }

    fn platform(&self) -> BosPlatform {
        BosPlatform::Bfm1
    }

    fn network_manager(&self) -> &dyn bmc_net::NetworkManager {
        &self.network_manager
    }

    async fn upgrade(
        &self,
        _keep_settings: bool,
        _upgrade_image_path: &Path,
        _progress: Option<tokio::sync::mpsc::UnboundedSender<String>>,
    ) -> Result<(), UpgradeError> {
        unimplemented!("{MANAGER_UNREACHABLE}")
    }

    async fn consume_upgrade_marker(&self) -> UpgradeMarker {
        UpgradeMarker::Absent
    }

    async fn consume_service_upgrade_marker(&self) -> UpgradeMarker {
        UpgradeMarker::Absent
    }

    fn session_manager(&self) -> Self::SessionManager {
        StubSessionManager
    }

    async fn check_password(&self, _password: Option<&str>) -> Result<bool, Self::Error> {
        Ok(true)
    }

    async fn set_password(&self, _password: Option<String>) -> Result<(), Self::Error> {
        unimplemented!("{MANAGER_UNREACHABLE}")
    }

    fn timezone(&self) -> Timezone {
        self.timezone_sender.borrow().clone()
    }

    fn publish_timezone(&self, _timezone: Timezone) -> bool {
        unimplemented!("{MANAGER_UNREACHABLE}")
    }

    async fn set_timezone(&self, _timezone: Timezone) -> anyhow::Result<()> {
        unimplemented!("{MANAGER_UNREACHABLE}")
    }

    fn watch_timezone_updates(&self) -> watch::Receiver<Timezone> {
        self.timezone_sender.subscribe()
    }

    async fn factory_reset(&self, _hard: bool) -> Result<(), Self::Error> {
        unimplemented!("{MANAGER_UNREACHABLE}")
    }

    async fn reboot(&self) -> anyhow::Result<()> {
        unimplemented!("{MANAGER_UNREACHABLE}")
    }

    async fn handle_graceful_shutdown(&self) {}

    fn support_archive(&self) -> impl tokio::io::AsyncRead + Send + Unpin + 'static {
        tokio::io::empty()
    }

    async fn sync_boot_environment(&self, _config: &BootloaderConfig) -> Result<(), Self::Error> {
        Ok(())
    }

    async fn control_service(&self, _service: &str, _actions: &[&str]) -> anyhow::Result<()> {
        Ok(())
    }
}

fn capabilities(product: Product) -> HardwareCapabilities {
    HardwareProfile::for_product(product).capabilities()
}

async fn stub_session(mut request: Request) -> Request {
    request.extensions_mut().insert(StubSession);
    request
}

/// `router` as the session layer leaves it for a logged-in caller.
pub(super) fn with_session(router: axum::Router) -> axum::Router {
    router.layer(axum::middleware::map_request(stub_session))
}

fn network_client(router: &axum::Router) -> NetworkServiceClient<ServiceTransport<axum::Router>> {
    NetworkServiceClient::new(transport(router.clone()), grpc())
}

fn upgrade_client(router: &axum::Router) -> UpgradeServiceClient<ServiceTransport<axum::Router>> {
    UpgradeServiceClient::new(transport(router.clone()), grpc())
}

/// Where the production app looks for the i18n marker, under the tempdir it returns.
pub(super) const I18N_MARKER: &str = "i18n";

pub(super) async fn production_router(product: Product) -> (tempfile::TempDir, axum::Router) {
    production_router_with_manager(product, StubBmcManager::default()).await
}

/// The production router for `product` over `manager`,
/// so a test can pick its setup state.
pub(super) async fn production_router_with_manager(
    product: Product,
    manager: StubBmcManager,
) -> (tempfile::TempDir, axum::Router) {
    let (tempdir, app) = production_app(
        Arc::new(manager),
        Arc::new(RecordingCompositor::with_hardware_capabilities(
            capabilities(product),
        )),
    )
    .await;
    (tempdir, app.build_grpc_router())
}

/// The production router for `product` on a device
/// that offered the languages when it booted.
pub(super) async fn production_router_offering_languages(
    product: Product,
) -> (tempfile::TempDir, axum::Router) {
    let (tempdir, app) = production_app_with_languages(
        Arc::new(StubBmcManager::default()),
        Arc::new(RecordingCompositor::with_hardware_capabilities(
            capabilities(product),
        )),
        Languages::Offered,
    )
    .await;
    (tempdir, app.build_grpc_router())
}

async fn production_app(
    manager: Arc<StubBmcManager>,
    compositor: Arc<RecordingCompositor>,
) -> (
    tempfile::TempDir,
    App<StubBmcManager, StubBacklightDriver, StubFirmwareIndex>,
) {
    production_app_with_languages(manager, compositor, Languages::Off).await
}

async fn production_app_with_languages(
    manager: Arc<StubBmcManager>,
    compositor: Arc<RecordingCompositor>,
    languages: Languages,
) -> (
    tempfile::TempDir,
    App<StubBmcManager, StubBacklightDriver, StubFirmwareIndex>,
) {
    let tempdir = tempfile::tempdir().expect("BUG: test tempdir creation must succeed");
    if languages == Languages::Offered {
        std::fs::write(tempdir.path().join(I18N_MARKER), "").expect("BUG: a writable tempdir");
    }
    let mut config = Configuration {
        address: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        upgrade_image_path: tempdir.path().join("firmware.tar"),
        config_path: tempdir.path().join("config.json"),
        sounds_dir: tempdir.path().join("sounds"),
        crontab_path: None,
        nix_servers_config_path: tempdir.path().join("servers.json"),
        nix_gc_config_path: tempdir.path().join("gc.json"),
        nix_profile_dir: tempdir.path().join("profile"),
        pending_install_path: tempdir.path().join("pending-install.json"),
        uploads_dir: tempdir.path().join("uploads"),
        ..Configuration::default()
    };
    // Absent unless the languages are offered,
    // so they are off until a test creates the file.
    config.server_config.i18n_marker = tempdir.path().join(I18N_MARKER);
    let (command_sender, _command_receiver) = tokio::sync::mpsc::channel(4);
    let app = App::init(
        config,
        manager,
        StubSessionManager,
        Arc::new(Mutex::new(StubBacklightDriver)),
        LedDriver { command_sender },
        StubFirmwareIndex,
        Arc::new(StubPackageBackend),
        Arc::new(Box::new(StubButtons)),
        compositor,
        None,
    )
    .await
    .expect("BUG: the test application initializes");

    (tempdir, app)
}

#[tokio::test]
async fn timezone_changes_reach_widgets_without_alarm_support() {
    let manager = Arc::new(StubBmcManager::default());
    let compositor = Arc::new(RecordingCompositor::with_hardware_capabilities(
        capabilities(Product::Bmm101),
    ));
    assert!(
        !capabilities(Product::Bmm101).alarm_supported,
        "the test needs a product whose alarm backend is unsupported"
    );
    let (_tempdir, app) = production_app(Arc::clone(&manager), Arc::clone(&compositor)).await;
    let next_alarm = app.subscribe_next_alarm();
    let _server = app.into_idle_server();
    assert!(
        next_alarm.has_changed().is_ok(),
        "the settings listener exits once the next-alarm channel closes"
    );

    let prague = Timezone::from_str("Europe/Prague").expect("BUG: valid test timezone");
    manager.timezone_sender.send_replace(prague);

    compositor
        .wait_for_setting(&SettingUpdate::Timezone("Europe/Prague".to_owned()))
        .await;
}

#[tokio::test]
async fn production_routes_reach_the_network_handler() {
    let (_tempdir, router) = production_router(Product::Bmc100).await;
    let network = network_client(&with_session(router));

    network
        .set_network_config(NetworkConfig {
            protocol: Some(Protocol::Dhcp(Empty::default())),
        })
        .await
        .expect("BUG: the production route reaches the network handler");
}

#[tokio::test]
async fn system_and_network_mutations_without_a_session_are_refused() {
    let (_tempdir, router) = production_router(Product::Bmc100).await;
    let dhcp = NetworkConfig {
        protocol: Some(Protocol::Dhcp(Empty::default())),
    };

    for (protocol, config) in [("gRPC", grpc()), ("gRPC-Web", grpc_web())] {
        let reboot = SystemServiceClient::new(transport(router.clone()), config.clone())
            .reboot(Empty::default())
            .await
            .expect_err("a reboot without a session is refused");
        assert_eq!(
            reboot.code,
            ErrorCode::Unauthenticated,
            "{protocol}: reboot"
        );

        let network = NetworkServiceClient::new(transport(router.clone()), config)
            .set_network_config(dhcp.clone())
            .await
            .expect_err("a network change without a session is refused");
        assert_eq!(
            network.code,
            ErrorCode::Unauthenticated,
            "{protocol}: network"
        );
    }
}

#[tokio::test]
async fn field_violations_reach_clients_over_grpc_and_grpc_web() {
    let (_tempdir, router) = production_router(Product::Bmc100).await;
    let router = with_session(router);
    let invalid_address = NetworkConfig {
        protocol: Some(Protocol::Static(NetworkConfigStatic {
            address: "not-an-address".to_owned(),
            netmask: "255.255.255.0".to_owned(),
            gateway: "192.168.1.1".to_owned(),
            dns_servers: vec!["192.168.1.1".to_owned()],
        })),
    };

    for (protocol, config) in [("gRPC", grpc()), ("gRPC-Web", grpc_web())] {
        let error = NetworkServiceClient::new(transport(router.clone()), config)
            .set_network_config(invalid_address.clone())
            .await
            .expect_err("an invalid address is refused");

        assert_eq!(error.code, ErrorCode::InvalidArgument, "{protocol}");
        assert_eq!(violation_fields(&error), ["address"], "{protocol}");
    }
}

#[tokio::test]
async fn production_routes_serve_initial_setup_without_a_session() {
    let (_tempdir, router) = production_router(Product::Bmc100).await;
    let initial_setup = InitialSetupServiceClient::new(transport(router), grpc());

    let settings = initial_setup
        .get_settings_data(Empty::default())
        .await
        .expect("BUG: the production route reaches the initial-setup handler")
        .into_owned();

    assert!(
        !settings.timezones.is_empty(),
        "initial setup must return its timezone choices"
    );

    let error = initial_setup
        .setup_device(SettingsRequest::default())
        .await
        .expect_err("an invalid setup request must reach field validation");
    assert_eq!(error.code, ErrorCode::InvalidArgument);
}

#[tokio::test]
async fn production_routes_reach_the_upgrade_handler() {
    let (_tempdir, router) = production_router(Product::Bmc100).await;
    let upgrade = upgrade_client(&with_session(router));

    upgrade
        .get_auto_upgrade(Empty::default())
        .await
        .expect("BUG: the production route reaches the upgrade handler");
}
