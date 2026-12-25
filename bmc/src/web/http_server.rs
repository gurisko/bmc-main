// Copyright (C) 2025  Braiins Systems s.r.o.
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

use std::{
    collections::BTreeMap,
    net::SocketAddr,
    path::{Component, PathBuf},
    sync::Arc,
    time::{Instant, UNIX_EPOCH},
};

use axum::{
    Router,
    body::Body,
    extract::{ConnectInfo, Path, Request, State},
    http::HeaderValue,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use bmc_intl::{Language, Translations};
use bmc_platform::HardwareCapabilities;
use http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use hyper::{
    HeaderMap, StatusCode,
    header::{self, CONTENT_LENGTH},
};
use mime_guess::from_path;
use serde::Serialize;
use tokio::fs::File;
use tokio::sync::RwLock;
use tokio_util::io::ReaderStream;
use tower_http::compression::CompressionLayer;
use tracing::info;
use uuid::Uuid;

use crate::{
    BmcManager,
    config::ConfigHandle,
    i18n::{I18nMarker, Languages},
    manager::BmcState,
    widget::WidgetRegistry,
};

use super::{ServerConfig, captive_portal::CaptivePortalLayer, grpc::listed_tag};

const ZERO: &str = "0";

const SUPPORT_ARCHIVE_FILENAME_PREFIX: &str = "support_archive_";
// NOTE: the suffix reflects the format the manager implementation produces —
// a standard zip whose entries are password-protected.
const SUPPORT_ARCHIVE_FILENAME_SUFFIX: &str = ".zip";
const SUPPORT_ARCHIVE_STREAM_CAPACITY: usize = 8 * 1024;

/// On-disk icon path for `/widgets/{uid}/icon`, or `None` (→ 404) for a bad uid,
/// unknown widget, or no icon. A missing file 404s later when the handler opens it.
fn widget_icon_path(registry: &WidgetRegistry, uid: &str) -> Option<PathBuf> {
    let uid = Uuid::parse_str(uid).ok()?;
    registry.get(&uid).and_then(|info| info.icon_path)
}

pub(crate) struct HttpServer<T: BmcManager> {
    config: ServerConfig,
    manager: Arc<T>,
    widget_registry: Arc<WidgetRegistry>,
    hardware_capabilities: HardwareCapabilities,
    device_config: Arc<RwLock<ConfigHandle>>,
}

#[derive(Clone)]
struct SystemScriptState {
    capabilities: HardwareCapabilities,
    i18n: I18nMarker,
    device_config: Arc<RwLock<ConfigHandle>>,
}

#[derive(Serialize)]
struct SystemInfo {
    capabilities: HardwareCapabilities,
    /// Written only with the [`I18nMarker`], so without it `system.js` is what it was before the languages.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    i18n: bool,
    /// Absent without the [`I18nMarker`] and once the setting is no longer offered: the web boots in English.
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<BootLanguage>,
}

/// The language the web boots in, with its catalog,
/// so the first render needs no request of its own.
#[derive(Serialize)]
struct BootLanguage {
    tag: String,
    /// Absent for a built-in English, which the web is written in.
    #[serde(skip_serializing_if = "Option::is_none")]
    messages: Option<BTreeMap<String, String>>,
}

/// `None` once the device no longer offers `language`,
/// so the web boots in English rather than in a language it has no catalog for.
fn boot_language(translations: &Translations, language: Language) -> Option<BootLanguage> {
    listed_tag(translations, language).map(|tag| BootLanguage {
        tag,
        messages: translations
            .web(language)
            .map(|messages| messages.into_iter().collect()),
    })
}

pub(crate) const WIFI_SETUP_URL_ENDPOINT: &str = "/init_connect";
pub(crate) const DEVICE_SETUP_URL_ENDPOINT: &str = "/init_setup";
pub(crate) const ROOT_URL_ENDPOINT: &str = "/";

impl<T: BmcManager> HttpServer<T> {
    const INDEX_PATH: &str = "index.html";
    const INITIAL_SETUP_INDEX_FILENAME: &str = "index-connect.html";
    const SUPPORT_ARCHIVE: &str = "/api/get_support_archive";
    const WIDGET_ICON: &str = "/widgets/{uid}/icon";
    const SYSTEM_SCRIPT: &str = "/system.js";

    pub(crate) fn new(
        config: ServerConfig,
        manager: Arc<T>,
        widget_registry: Arc<WidgetRegistry>,
        hardware_capabilities: HardwareCapabilities,
        device_config: Arc<RwLock<ConfigHandle>>,
    ) -> Self {
        Self {
            config,
            manager,
            widget_registry,
            hardware_capabilities,
            device_config,
        }
    }

    /// `session_routes` bring their own session layers; the routes built
    /// here are open.
    pub(crate) fn build(&self, session_routes: Router) -> Router {
        self.routes()
            .merge(session_routes)
            .layer(CompressionLayer::new())
            .layer(CaptivePortalLayer::new(self.manager.clone()))
            .layer(middleware::from_fn(Self::log_request))
    }

    /// Every route, without the layers [`Self::build`] wraps them in;
    /// the router tests drive this directly.
    fn routes(&self) -> Router {
        Router::new()
            .merge(self.system_router())
            .merge(self.static_file_router())
            .merge(self.general_api_router())
            .merge(self.widget_icon_router())
    }

    fn static_file_router(&self) -> Router {
        let www_storage = Storage::new(self.config.www_root_path.clone());
        let var_storage = Storage::new(self.config.www_var_path.clone());
        let assets_storage = Storage::new(self.config.www_assets_path.clone());

        let var_router = Router::new()
            .route("/var/{*file_path}", get(Storage::file_handler))
            .with_state(var_storage);

        let assets_router = Router::new()
            .route("/assets/{*file_path}", get(Storage::file_handler))
            .with_state(assets_storage);

        let index_state = IndexState::new(www_storage, self.manager.clone());

        Router::new()
            .route(ROOT_URL_ENDPOINT, get(Self::index_handler))
            .route(WIFI_SETUP_URL_ENDPOINT, get(Self::wifi_setup_index_handler))
            .route(DEVICE_SETUP_URL_ENDPOINT, get(Self::device_setup_handler))
            .route("/{*file_path}", get(Self::file_handler_with_index_fallback))
            .with_state(index_state)
            .merge(var_router)
            .merge(assets_router)
    }

    fn system_router(&self) -> Router {
        Router::new()
            .route(Self::SYSTEM_SCRIPT, get(Self::handle_system))
            .with_state(SystemScriptState {
                capabilities: self.hardware_capabilities,
                i18n: self.i18n(),
                device_config: self.device_config.clone(),
            })
    }

    fn i18n(&self) -> I18nMarker {
        I18nMarker::new(self.config.i18n_marker.clone())
    }

    async fn handle_system(
        State(SystemScriptState {
            capabilities,
            i18n,
            device_config,
        }): State<SystemScriptState>,
    ) -> impl IntoResponse {
        let i18n = i18n.languages() == Languages::Offered;
        let language = if i18n {
            let language = device_config.read().await.localization_config().language();
            boot_language(&Translations::shared(), language)
        } else {
            None
        };
        let json = serde_json::to_string(&SystemInfo {
            capabilities,
            i18n,
            language,
        })
        .expect("BUG: hardware capabilities contain only JSON-serializable values");
        let script = format!("window.SYSTEM = {json};\n");
        (
            [
                (CONTENT_TYPE, "text/javascript; charset=utf-8"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            script,
        )
    }

    fn general_api_router(&self) -> Router {
        Router::new()
            .route(Self::SUPPORT_ARCHIVE, get(Self::handle_support_archive))
            .with_state(self.manager.clone())
    }

    fn widget_icon_router(&self) -> Router {
        Router::new()
            .route(Self::WIDGET_ICON, get(Self::handle_widget_icon))
            .with_state(self.widget_registry.clone())
    }

    /// Serve a widget's manifest icon. The path comes from the installed manifest
    /// (the uid only selects the widget), so the URL adds no traversal.
    async fn handle_widget_icon(
        State(registry): State<Arc<WidgetRegistry>>,
        Path(uid): Path<String>,
    ) -> impl IntoResponse {
        let Some(icon_path) = widget_icon_path(&registry, &uid) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        let Ok(file) = File::open(&icon_path).await else {
            return StatusCode::NOT_FOUND.into_response();
        };

        let filename = icon_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("icon");
        let mut headers = Storage::get_file_headers(filename, &file).await;
        // The icon comes from the widget package: opened directly,
        // an SVG's script would otherwise run on the device's origin with its session.
        headers.insert(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        );
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("sandbox"),
        );
        // The file name comes from the package too;
        // quoted into a header it could smuggle parameters.
        headers.insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_static("inline"),
        );
        let body = Body::from_stream(ReaderStream::new(file));
        (headers, body).into_response()
    }

    async fn file_handler_with_index_fallback(
        State(index): State<IndexState<T>>,
        Path(file_path): Path<String>,
    ) -> Response {
        let response = Storage::file_handler(State(index.storage.clone()), Path(file_path))
            .await
            .into_response();

        if response.status() != StatusCode::NOT_FOUND {
            return response;
        }

        // A miss is one of our client-side routes, which resolve only once index.html runs.
        Self::index_handler(State(index)).await
    }

    async fn index_handler(State(IndexState { storage, .. }): State<IndexState<T>>) -> Response {
        let mut resp = Storage::file_handler(State(storage), Path(Self::INDEX_PATH.to_owned()))
            .await
            .into_response();

        // NOTE: Add cache-control headers to prevent storing the index file,
        // forcing the browser to always fetch the latest version from the server
        if let Ok(header) = HeaderValue::from_str("no-cache, no-store, must-revalidate") {
            resp.headers_mut().append(header::CACHE_CONTROL, header);
        }

        resp
    }

    async fn wifi_setup_index_handler(
        State(IndexState {
            storage, manager, ..
        }): State<IndexState<T>>,
    ) -> Response {
        let state = manager
            .network_manager()
            .provisioning()
            .device_state()
            .await;
        if !matches!(
            state,
            BmcState::FactoryDefault | BmcState::WifiReconfiguration
        ) {
            return (
                StatusCode::PERMANENT_REDIRECT,
                [(http::header::LOCATION.as_str(), "/")],
            )
                .into_response();
        }

        Storage::file_handler(
            State(storage),
            Path(Self::INITIAL_SETUP_INDEX_FILENAME.to_owned()),
        )
        .await
        .into_response()
    }

    async fn device_setup_handler(
        State(IndexState {
            storage, manager, ..
        }): State<IndexState<T>>,
    ) -> Response {
        if manager
            .network_manager()
            .provisioning()
            .device_state()
            .await
            != BmcState::SetupPending
        {
            return (
                StatusCode::PERMANENT_REDIRECT,
                [(http::header::LOCATION.as_str(), ROOT_URL_ENDPOINT)],
            )
                .into_response();
        }

        Storage::file_handler(State(storage), Path(Self::INDEX_PATH.to_owned()))
            .await
            .into_response()
    }

    async fn log_request(request: Request, next: Next) -> Response {
        let method = request.method().to_string();
        let uri = request.uri().to_string();
        let version = format!("{:?}", request.version());

        let client_ip = request
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(addr)| addr.to_string())
            .unwrap_or_default();

        let instant = Instant::now();
        let response = next.run(request).await;
        let latency = instant.elapsed().as_secs_f64();

        let status_code = response.status().as_u16();
        let response_size = response
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .unwrap_or(ZERO)
            .to_owned();

        let formatted_latency = format!("{latency:.6}");

        info!(
            "{} {} {} {} {} {} - {}",
            client_ip, method, uri, version, status_code, response_size, formatted_latency,
        );

        response
    }

    #[expect(clippy::unused_async, reason = "axum handlers must be async")]
    async fn handle_support_archive(State(manager): State<Arc<T>>) -> impl IntoResponse {
        let timestamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%z").to_string();
        let filename = format!(
            "{}_{}{}",
            SUPPORT_ARCHIVE_FILENAME_PREFIX,
            timestamp.as_str(),
            SUPPORT_ARCHIVE_FILENAME_SUFFIX
        );

        let reader = manager.support_archive();
        let body = Body::from_stream(ReaderStream::with_capacity(
            reader,
            SUPPORT_ARCHIVE_STREAM_CAPACITY,
        ));
        let content_disposition = format!("attachment; filename=\"{filename}\"");
        let headers = [
            (CONTENT_TYPE, "application/octet-stream"),
            (CONTENT_DISPOSITION, content_disposition.as_str()),
        ];
        (StatusCode::OK, headers, body).into_response()
    }
}

#[derive(Clone)]
struct Storage {
    mount_path: PathBuf,
}

impl Storage {
    fn new(mount_path: PathBuf) -> Self {
        Self { mount_path }
    }

    fn error_status(error: &std::io::Error) -> StatusCode {
        if error.kind() == std::io::ErrorKind::InvalidInput {
            StatusCode::BAD_REQUEST
        } else {
            StatusCode::NOT_FOUND
        }
    }

    async fn get_asset(&self, file_name: &str) -> std::io::Result<File> {
        let file_path = std::path::Path::new(file_name);
        if !file_path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "asset path must contain only normal components",
            ));
        }

        let path = self.mount_path.join(file_path);
        let file = File::open(path).await?;
        if !file.metadata().await?.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "asset path must be a regular file",
            ));
        }
        Ok(file)
    }

    async fn file_handler(
        State(storage): State<Storage>,
        Path(file_path): Path<String>,
    ) -> impl IntoResponse {
        let file = match storage.get_asset(&file_path).await {
            Ok(file) => file,
            Err(error) => return Self::error_status(&error).into_response(),
        };

        let headers = Self::get_file_headers(&file_path, &file).await;

        let stream = ReaderStream::new(file);
        let body = Body::from_stream(stream);
        (headers, body).into_response()
    }

    async fn get_file_headers(filename: &str, file: &File) -> HeaderMap {
        let mut headers = HeaderMap::new();

        if let Ok(metadata) = file.metadata().await {
            // Add Last-Modified header
            metadata
                .modified()
                .ok()
                .map(chrono::DateTime::<chrono::Utc>::from)
                .map(|datetime| datetime.format("%a, %d %b %Y %H:%M:%S GMT").to_string())
                .and_then(|formatted| HeaderValue::from_str(&formatted).ok())
                .map(|header| headers.append(header::LAST_MODIFIED, header));

            // Add ETag header
            Self::etag(&metadata)
                .and_then(|etag| HeaderValue::from_str(&etag).ok())
                .map(|header| headers.append(header::ETAG, header));
        }

        // Add Content-Type header
        let mime_type = from_path(filename).first_or_text_plain();

        if let Ok(header) = HeaderValue::from_str(mime_type.as_ref()) {
            headers.append(header::CONTENT_TYPE, header);
        }

        // Add Content-Disposition header
        if let Ok(header) = HeaderValue::from_str(&format!("inline; filename=\"{filename}\"")) {
            headers.append(header::CONTENT_DISPOSITION, header);
        }

        headers
    }

    // NOTE: Taken from https://github.com/actix/actix-web/blob/0ef246a846f478e8d85ad441ab979e13c010d152/actix-files/src/named.rs#L384
    // Copyright (c) the actix-web authors; licensed under MIT OR Apache-2.0,
    // used here under the MIT license.
    fn etag(metadata: &std::fs::Metadata) -> Option<String> {
        let modified = metadata.modified().ok();

        modified.as_ref().map(|mtime| {
            let ino = {
                #[cfg(unix)]
                {
                    #[cfg(unix)]
                    use std::os::unix::fs::MetadataExt as _;

                    metadata.ino()
                }

                #[cfg(not(unix))]
                {
                    0
                }
            };

            let dur = mtime.duration_since(UNIX_EPOCH).unwrap_or_default();

            format!(
                "{:x}:{:x}:{:x}:{:x}",
                ino,
                metadata.len(),
                dur.as_secs(),
                dur.subsec_nanos()
            )
        })
    }
}

struct IndexState<T: BmcManager> {
    storage: Storage,
    manager: Arc<T>,
}

impl<T: BmcManager> IndexState<T> {
    fn new(storage: Storage, manager: Arc<T>) -> Self {
        Self { storage, manager }
    }
}

impl<T: BmcManager> Clone for IndexState<T> {
    fn clone(&self) -> Self {
        Self {
            storage: self.storage.clone(),
            manager: self.manager.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr as _;

    use super::*;
    use crate::widget::{WidgetInfo, WidgetRegistry};
    use tower::ServiceExt as _;

    fn profile_translations() -> Translations {
        let profile =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../assets/intl/profile-languages");
        let (translations, report) = Translations::load(&[profile]);
        assert!(report.is_clean(), "{report}");
        translations
    }

    #[test]
    fn the_web_boots_in_a_pack_language_with_its_catalog() {
        let boot = boot_language(&profile_translations(), Language::ZH)
            .expect("BUG: the profile offers zh");
        assert_eq!(boot.tag, "zh");
        assert!(
            boot.messages.is_some_and(|messages| !messages.is_empty()),
            "zh's web catalog comes with it"
        );
    }

    #[test]
    fn the_web_boots_in_a_built_in_english_without_a_catalog() {
        let boot = boot_language(&profile_translations(), Language::EN_US)
            .expect("BUG: every device offers en-US");
        assert_eq!(boot.tag, "en-US");
        assert!(boot.messages.is_none(), "the web is written in English");
    }

    #[test]
    fn a_language_no_longer_offered_boots_the_web_in_english() {
        let gone = Language::parse("cs").expect("BUG: `cs` is a tag");
        assert!(boot_language(&profile_translations(), gone).is_none());
    }

    #[tokio::test]
    async fn file_router_rejects_traversal_as_bad_request() {
        let temp = tempfile::tempdir().expect("BUG: create temporary directory");
        let router = Router::new()
            .route("/{*file_path}", get(Storage::file_handler))
            .with_state(Storage::new(temp.path().to_path_buf()));

        for uri in [
            "/../../secret",
            "/%2e%2e/%2e%2e/secret",
            "/%2e%2e%2f%2e%2e%2fsecret",
        ] {
            let request = Request::get(uri)
                .body(Body::empty())
                .expect("BUG: build traversal request");
            let response = router
                .clone()
                .oneshot(request)
                .await
                .expect("BUG: router should respond");

            assert_eq!(response.status(), StatusCode::BAD_REQUEST, "URI: {uri}");
        }
    }

    #[tokio::test]
    async fn storage_rejects_paths_outside_mount() {
        let temp = tempfile::tempdir().expect("BUG: create temporary directory");
        let mount = temp.path().join("www");
        let nested = mount.join("nested");
        std::fs::create_dir_all(&nested).expect("BUG: create nested asset directory");
        std::fs::write(nested.join("asset"), "asset").expect("BUG: write nested asset");

        let outside = temp.path().join("secret");
        std::fs::write(&outside, "secret").expect("BUG: write file outside web root");

        let storage = Storage::new(mount);
        storage
            .get_asset("nested/asset")
            .await
            .expect("nested asset should open");

        for path in [
            "../secret".to_owned(),
            "nested/../../secret".to_owned(),
            outside.to_string_lossy().into_owned(),
        ] {
            let error = storage
                .get_asset(&path)
                .await
                .expect_err("path outside web root must be rejected");
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        }
    }

    #[tokio::test]
    async fn storage_rejects_directory_requests_as_not_found() {
        let temp = tempfile::tempdir().expect("BUG: create temporary directory");
        let mount = temp.path().join("www");
        let nested = mount.join("nested");
        std::fs::create_dir_all(&nested).expect("BUG: create nested asset directory");
        std::fs::write(nested.join("asset"), "asset").expect("BUG: write nested asset");

        let storage = Storage::new(mount);
        for path in ["nested", "nested/"] {
            let error = storage
                .get_asset(path)
                .await
                .expect_err("directory must not be served");
            assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "path: {path}");
        }
    }

    fn registry_with_icon(uid: Uuid, icon_path: Option<PathBuf>) -> WidgetRegistry {
        let json = format!(
            r#"{{
                "uid": "{uid}",
                "version": "1.0.0",
                "name": "T",
                "description": "T",
                "binary": "bin/test",
                "supported_viewports": [{{"type":"rectangular","min_width":317,"max_width":317,"min_height":238,"max_height":238}}]
            }}"#
        );
        let manifest = bmc_widget_manifest::Manifest::from_str(&json).expect("BUG: valid manifest");
        WidgetRegistry::new(vec![WidgetInfo::for_test(
            manifest,
            PathBuf::from("/widgets/t"),
            PathBuf::from("/widgets/t/bin/test"),
            icon_path,
        )])
    }

    #[test]
    fn widget_icon_path_rejects_malformed_uid() {
        let registry = registry_with_icon(Uuid::new_v4(), Some(PathBuf::from("/icon.svg")));
        assert!(widget_icon_path(&registry, "not-a-uuid").is_none());
    }

    #[test]
    fn widget_icon_path_unknown_uid_is_none() {
        let registry = registry_with_icon(Uuid::new_v4(), Some(PathBuf::from("/icon.svg")));
        assert!(widget_icon_path(&registry, &Uuid::new_v4().to_string()).is_none());
    }

    #[test]
    fn widget_icon_path_returns_icon_for_known_widget() {
        let uid = Uuid::new_v4();
        let registry = registry_with_icon(uid, Some(PathBuf::from("/widgets/t/icon.svg")));
        assert_eq!(
            widget_icon_path(&registry, &uid.to_string()),
            Some(PathBuf::from("/widgets/t/icon.svg"))
        );
    }

    async fn served_icon(icon: PathBuf) -> axum::response::Response {
        let uid = Uuid::new_v4();
        let router = Router::new()
            .route(
                HttpServer::<crate::test_support::StubManager>::WIDGET_ICON,
                get(HttpServer::<crate::test_support::StubManager>::handle_widget_icon),
            )
            .with_state(Arc::new(registry_with_icon(uid, Some(icon))));

        router
            .oneshot(
                Request::get(format!("/widgets/{uid}/icon"))
                    .body(Body::empty())
                    .expect("BUG: build icon request"),
            )
            .await
            .expect("BUG: router should respond")
    }

    #[tokio::test]
    async fn a_widget_icon_cannot_run_script_on_the_device_origin() {
        let dir = tempfile::tempdir().expect("BUG: tempdir");
        let icon = dir.path().join("icon.svg");
        std::fs::write(&icon, "<svg><script>fetch('/api')</script></svg>").expect("BUG: icon");

        let response = served_icon(icon).await;

        assert_eq!(response.status(), StatusCode::OK);
        let headers = response.headers();
        assert_eq!(
            headers.get(header::X_CONTENT_TYPE_OPTIONS),
            Some(&HeaderValue::from_static("nosniff")),
            "the browser must not reinterpret an icon as a page"
        );
        assert_eq!(
            headers.get(header::CONTENT_SECURITY_POLICY),
            Some(&HeaderValue::from_static("sandbox")),
            "an SVG opened directly must not run its script with the device's session"
        );
    }

    #[tokio::test]
    async fn a_widget_icon_file_name_stays_out_of_the_headers() {
        let dir = tempfile::tempdir().expect("BUG: tempdir");
        let icon = dir.path().join("icon\"; filename=page.html; x=\".svg");
        std::fs::write(&icon, "<svg/>").expect("BUG: icon");

        let response = served_icon(icon).await;

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get(header::CONTENT_DISPOSITION),
            Some(&HeaderValue::from_static("inline")),
            "a quote in the package's file name must not add header parameters"
        );
    }

    #[test]
    fn widget_icon_path_none_when_widget_has_no_icon() {
        let uid = Uuid::new_v4();
        let registry = registry_with_icon(uid, None);
        assert!(widget_icon_path(&registry, &uid.to_string()).is_none());
    }
    /// The routes driven end to end over a `www` root that holds `index.html`
    /// and one asset of ours.
    mod routes {
        use super::*;
        use bmc_net::NetworkManager as _;
        use bmc_net::mock::MockNetworkManager;
        use http::header::LOCATION;

        use crate::test_support::StubManager;

        async fn router_for(product: bmc_platform::Product) -> (Router, tempfile::TempDir) {
            let (server, www) = server_for(product, StubManager::default()).await;
            (server.routes(), www)
        }

        async fn device_config(dir: &std::path::Path) -> Arc<RwLock<ConfigHandle>> {
            let (handle, _accounts) = ConfigHandle::init(
                dir.join("bmc-config.json"),
                crate::config::ConfigDefaults::for_tests(bmc_platform::Product::Bmc100),
            )
            .await;
            Arc::new(RwLock::new(handle))
        }

        /// The device config lives in the `www` root too, and so does the i18n marker once a test writes it.
        async fn server_for<M: BmcManager>(
            product: bmc_platform::Product,
            manager: M,
        ) -> (HttpServer<M>, tempfile::TempDir) {
            let www = tempfile::tempdir().expect("BUG: create the www root");
            std::fs::write(www.path().join("index.html"), "<html>bmc</html>")
                .expect("BUG: write index.html");
            std::fs::create_dir_all(www.path().join("assets")).expect("BUG: create assets");
            std::fs::write(www.path().join("assets/ours.css"), "body{}")
                .expect("BUG: write our asset");
            std::fs::create_dir_all(www.path().join("var")).expect("BUG: create var");
            let config = ServerConfig {
                www_root_path: www.path().to_path_buf(),
                www_assets_path: www.path().join("assets"),
                www_var_path: www.path().join("var"),
                i18n_marker: www.path().join("i18n"),
            };
            let server = HttpServer::new(
                config,
                Arc::new(manager),
                Arc::new(WidgetRegistry::new(Vec::new())),
                bmc_platform::HardwareProfile::for_product(product).capabilities(),
                device_config(www.path()).await,
            );
            (server, www)
        }

        async fn send(router: &Router, request: Request) -> (StatusCode, HeaderMap, Vec<u8>) {
            let response = router
                .clone()
                .oneshot(request)
                .await
                .expect("BUG: the router always answers");
            let (parts, body) = response.into_parts();
            let body = axum::body::to_bytes(body, usize::MAX)
                .await
                .expect("BUG: read the response body");
            (parts.status, parts.headers, body.to_vec())
        }

        fn request(method: &str, uri: &str, body: &str) -> Request {
            Request::builder()
                .method(method)
                .uri(uri)
                .body(Body::from(body.to_owned()))
                .expect("BUG: build the request")
        }

        #[tokio::test]
        async fn system_script_exposes_the_platform_capabilities_locally() {
            use bmc_platform::{HardwareProfile, Product};

            let www = tempfile::tempdir().expect("BUG: create www root");
            std::fs::write(www.path().join("system.js"), "stale asset")
                .expect("BUG: write shadowing asset");

            for (product, has_slot_grid) in [
                (Product::Bmc100, true),
                (Product::Bmm100, false),
                (Product::Bmm101, false),
                (Product::Bfm100, false),
            ] {
                let caps = HardwareProfile::for_product(product).capabilities();
                let server = HttpServer::new(
                    ServerConfig {
                        www_root_path: www.path().to_path_buf(),
                        www_assets_path: www.path().join("assets"),
                        www_var_path: www.path().join("var"),
                        i18n_marker: www.path().join("i18n"),
                    },
                    Arc::new(StubManager::default()),
                    Arc::new(WidgetRegistry::new(Vec::new())),
                    caps,
                    device_config(www.path()).await,
                );
                let (status, headers, body) =
                    send(&server.routes(), request("GET", "/system.js", "")).await;
                assert_eq!(status, StatusCode::OK);
                assert_eq!(headers[CONTENT_TYPE], "text/javascript; charset=utf-8");
                assert_eq!(headers[header::CACHE_CONTROL], "no-store");
                let script = std::str::from_utf8(&body).expect("BUG: script is UTF-8");
                let json = script
                    .strip_prefix("window.SYSTEM = ")
                    .and_then(|value| value.strip_suffix(";\n"))
                    .expect("script must assign the browser global");
                let value: serde_json::Value =
                    serde_json::from_str(json).expect("script payload must be valid JSON");
                assert_eq!(
                    value,
                    serde_json::json!({"capabilities": caps}),
                    "{product:?}"
                );
                assert_eq!(!value["capabilities"]["slot_grid"].is_null(), has_slot_grid);
                assert_eq!(
                    value["capabilities"]["display"]["shape"],
                    if product == Product::Bfm100 {
                        "Round"
                    } else {
                        "Rectangular"
                    }
                );
                if product == Product::Bmc100 {
                    assert_eq!(
                        value,
                        serde_json::json!({"capabilities": {
                            "display": {
                                "width": 1_280,
                                "height": 480,
                                "shape": "Rectangular",
                                "dpi": 217,
                            },
                            "slot_grid": {"columns": 4, "rows": 2},
                            "sound_supported": true,
                            "led_supported": true,
                            "alarm_supported": true,
                            "wifi_supported": true,
                            "ethernet_supported": false,
                            "mining_supported": false,
                            "product_name": "Braiins Deck",
                        }}),
                        "browser clients rely on the platform JSON field names and values"
                    );
                }
            }
        }

        #[tokio::test]
        async fn the_root_serves_our_frontend() {
            let (router, _www) = router_for(bmc_platform::Product::Bmc100).await;
            let (status, _, body) = send(&router, request("GET", "/", "")).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(body, b"<html>bmc</html>");
        }

        #[tokio::test]
        async fn a_missing_file_falls_back_to_index_html_while_assets_stay_ours() {
            let (router, _www) = router_for(bmc_platform::Product::Bmc100).await;
            let (status, _, body) = send(&router, request("GET", "/settings", "")).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(body, b"<html>bmc</html>");

            let (_, _, body) = send(&router, request("GET", "/assets/ours.css", "")).await;
            assert_eq!(body, b"body{}");
        }

        #[tokio::test]
        async fn the_system_script_names_the_languages_only_with_the_marker() {
            async fn system(router: &Router) -> serde_json::Value {
                let (_, _, body) = send(router, request("GET", "/system.js", "")).await;
                let script = String::from_utf8(body).expect("BUG: the script is UTF-8");
                let json = script
                    .strip_prefix("window.SYSTEM = ")
                    .and_then(|rest| rest.strip_suffix(";\n"))
                    .expect("BUG: the script assigns the global");
                serde_json::from_str(json).expect("BUG: valid JSON")
            }

            let (server, www) =
                server_for(bmc_platform::Product::Bmc100, StubManager::default()).await;
            let router = server.routes();

            let (_, _, before) = send(&router, request("GET", "/system.js", "")).await;
            let capabilities = serde_json::to_string(&server.hardware_capabilities)
                .expect("BUG: capabilities serialize to JSON");
            assert_eq!(
                String::from_utf8(before).expect("BUG: the script is UTF-8"),
                format!("window.SYSTEM = {{\"capabilities\":{capabilities}}};\n"),
                "without the marker, as before the languages"
            );

            std::fs::write(www.path().join("i18n"), "").expect("BUG: write the marker");
            let fresh = system(&router).await;
            assert_eq!(fresh["i18n"], serde_json::Value::Bool(true));
            assert_eq!(
                fresh["language"],
                serde_json::json!({ "tag": "en-GB" }),
                "a fresh device's setting"
            );

            server
                .device_config
                .write()
                .await
                .set_language(Language::EN_US);
            assert_eq!(
                system(&router).await["language"],
                serde_json::json!({ "tag": "en-US" }),
                "the setting at request time"
            );
        }

        #[tokio::test]
        async fn the_root_opens_setup_until_the_device_is_operational() {
            let wifi_reconfiguration = MockNetworkManager::default();
            wifi_reconfiguration
                .provisioning()
                .mark_wifi_reconfig()
                .await
                .expect("BUG: the mock flag always moves");
            let cases = [
                (
                    "factory default",
                    MockNetworkManager::with_provisioning(true, false),
                    WIFI_SETUP_URL_ENDPOINT,
                ),
                (
                    "wifi reconfiguration",
                    wifi_reconfiguration,
                    WIFI_SETUP_URL_ENDPOINT,
                ),
                (
                    "setup pending",
                    MockNetworkManager::with_provisioning(false, true),
                    DEVICE_SETUP_URL_ENDPOINT,
                ),
            ];
            for (state, network, location) in cases {
                let (server, _www) = server_for(
                    bmc_platform::Product::Bmc100,
                    StubManager::with_network(network),
                )
                .await;
                let (status, headers, _) =
                    send(&server.build(Router::new()), request("GET", "/", "")).await;
                assert!(status.is_redirection(), "{state}: {status}");
                assert_eq!(
                    headers.get(LOCATION).map(HeaderValue::as_bytes),
                    Some(location.as_bytes()),
                    "{state}"
                );
            }
        }
    }
}
