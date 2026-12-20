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

//! A demo store: lists the device's catalogue widgets and installs or removes one on a tap,
//! or installs a widget package file it fetches from a LAN server.

#![cfg(target_arch = "wasm32")]

use std::cell::Cell;

use bmc_wasm_sdk::net::{FetchRequest, FetchResponse};
use bmc_wasm_sdk::store::{InstallableWidget, WidgetInstallStatus};
use bmc_wasm_sdk::*;

const REFRESH: &str = "refresh";
const PREVIOUS: &str = "previous";
const NEXT: &str = "next";
const FROM_FILE: &str = "from-file";
/// Keeps a row's action apart from the controls above, whatever its package is named.
const ROW_PREFIX: &str = "package:";
const ROWS_PER_PAGE: usize = 4;
/// A package file served from the developer's machine for the demo.
const PACKAGE_FILE_URL: &str = "http://10.0.0.167:8765/google-kalendar-0.7.0.nar";

/// What the package file fetch ended in.
#[derive(Clone, Copy)]
enum FileInstall {
    /// The store took the file under this request id.
    Asked(u32),
    /// The fetch succeeded but the store refused the file.
    Refused,
    /// The fetch failed with this HTTP status, 0 when no response came.
    FetchFailed(u32),
}

thread_local! {
    /// Taken by whichever runs first, a render or a system update,
    /// so a status that answers at once still finds its request.
    static FILE_INSTALL: Cell<Option<FileInstall>> = const { Cell::new(None) };
}

/// The install or removal in flight, under the id the host gave it.
struct Pending {
    request_id: u32,
    name: String,
    removing: bool,
}

struct AppStore {
    /// Whether the catalogue has been asked for since the last refresh.
    listing_requested: bool,
    page: usize,
    pending: Option<Pending>,
    fetching: bool,
    /// What the last finished install did, kept on screen until the next one.
    outcome: Option<String>,
}

#[widget]
impl Widget for AppStore {
    fn init(_: &Building<Self>) -> Self {
        Self {
            listing_requested: false,
            page: 0,
            pending: None,
            fetching: false,
            outcome: None,
        }
    }

    fn render(&mut self, _delta_ms: u32) {
        if !self.listing_requested {
            self.request_list();
        }
        self.take_file_install();

        let ws = widget_size();
        let catalogue = store::installable();
        let pages = catalogue
            .as_ref()
            .map_or(1, |widgets| widgets.len().div_ceil(ROWS_PER_PAGE).max(1));
        self.page = self.page.min(pages - 1);
        let shown = catalogue.as_deref().map(|widgets| {
            let start = self.page * ROWS_PER_PAGE;
            &widgets[start.min(widgets.len())..(start + ROWS_PER_PAGE).min(widgets.len())]
        });
        let root = col(
            props!(background: BLACK, padding: 16.0, gap: 10.0),
            [
                header(self.page, pages),
                body(shown, self.status_line().as_deref()),
            ],
        );
        let result = render_ui(ws.width, ws.height, root);

        if result.clicks.contains_key(REFRESH) {
            self.request_list();
        }
        if result.clicks.contains_key(PREVIOUS) {
            self.page = self.page.saturating_sub(1);
            request_frame();
        }
        if result.clicks.contains_key(NEXT) && self.page + 1 < pages {
            self.page += 1;
            request_frame();
        }
        // One request at a time: a second would take over the status line
        // and hide how the first one ends.
        if self.busy() {
            return;
        }
        if result.clicks.contains_key(FROM_FILE) {
            self.fetch_package_file();
        }
        let tapped = shown
            .into_iter()
            .flatten()
            .find(|widget| result.clicks.contains_key(row_id(&widget.package).as_str()));
        match tapped {
            Some(widget) if widget.installed => self.remove(widget),
            Some(widget) => self.install(widget),
            None => {}
        }
    }

    fn on_system_update(&mut self) {
        self.take_file_install();
        let Some(install) = store::latest_install() else {
            return request_frame();
        };
        let finished = self.pending.as_ref().is_some_and(|pending| {
            pending.request_id == install.request_id
                && install.status != WidgetInstallStatus::Accepted
        });
        if finished && let Some(pending) = self.pending.take() {
            self.outcome = Some(if pending.removing {
                removal_outcome(&pending.name, install.status)
            } else {
                outcome(&pending.name, install.status)
            });
            // The catalogue's installed flags changed with it.
            self.request_list();
        }
        request_frame();
    }

    fn on_touch(&mut self) {
        request_frame();
    }
}

impl AppStore {
    fn take_file_install(&mut self) {
        let Some(fetched) = FILE_INSTALL.with(Cell::take) else {
            return;
        };
        self.fetching = false;
        match fetched {
            FileInstall::Asked(request_id) => {
                self.pending = Some(Pending {
                    request_id,
                    name: "the package file".to_owned(),
                    removing: false,
                });
            }
            FileInstall::Refused => {
                self.outcome = Some("The store refused the package file".to_owned());
            }
            FileInstall::FetchFailed(status) => {
                self.outcome = Some(fmt!("Fetching the package file failed ({})", status));
            }
        }
    }

    /// Asks once per refresh, so a host without a store is not asked on every frame.
    fn request_list(&mut self) {
        self.listing_requested = true;
        if !store::request_list() {
            self.outcome = Some("The store is not available: tap refresh to retry".to_owned());
        }
    }

    fn busy(&self) -> bool {
        self.pending.is_some() || self.fetching
    }

    fn install(&mut self, widget: &InstallableWidget) {
        let request_id = store::install(&widget.package);
        self.ask(request_id, widget, false);
    }

    fn remove(&mut self, widget: &InstallableWidget) {
        let request_id = store::uninstall(&widget.package);
        self.ask(request_id, widget, true);
    }

    fn ask(&mut self, request_id: Option<u32>, widget: &InstallableWidget, removing: bool) {
        match request_id {
            Some(request_id) => {
                self.pending = Some(Pending {
                    request_id,
                    name: widget.name.clone(),
                    removing,
                });
            }
            None => {
                self.outcome = Some(fmt!(
                    "The store refused the request for {}: try again",
                    widget.name
                ));
            }
        }
        request_frame();
    }

    fn fetch_package_file(&mut self) {
        let sent = FetchRequest::get(PACKAGE_FILE_URL)
            .host_body()
            .send(on_package_file);
        self.fetching = sent.is_some();
        self.outcome = Some(if self.fetching {
            "Fetching the package file...".to_owned()
        } else {
            "The fetch was refused".to_owned()
        });
        request_frame();
    }

    fn status_line(&self) -> Option<String> {
        match &self.pending {
            Some(Pending {
                name,
                removing: true,
                ..
            }) => Some(fmt!("Removing {}: confirm on the device...", name)),
            Some(Pending { name, .. }) => {
                Some(fmt!("Installing {}: confirm on the device...", name))
            }
            None => self.outcome.clone(),
        }
    }
}

fn on_package_file(response: &FetchResponse) {
    let fetched = match response.body_ref() {
        Some(body) if response.ok() => {
            store::install_fetched(&body).map_or(FileInstall::Refused, FileInstall::Asked)
        }
        _ => FileInstall::FetchFailed(response.status),
    };
    FILE_INSTALL.with(|slot| slot.set(Some(fetched)));
    request_frame();
}

fn outcome(name: &str, status: WidgetInstallStatus) -> String {
    match status {
        WidgetInstallStatus::Succeeded => fmt!("{} is installed: swipe to its new scene", name),
        WidgetInstallStatus::Declined => fmt!("{} was not allowed", name),
        WidgetInstallStatus::NeedsFirmware => "Update the firmware first".to_owned(),
        WidgetInstallStatus::Busy => "Busy: another install is waiting".to_owned(),
        WidgetInstallStatus::Blocked => "Blocked from installing for an hour".to_owned(),
        WidgetInstallStatus::Unavailable => fmt!("{} cannot be installed here", name),
        WidgetInstallStatus::Failed | WidgetInstallStatus::Accepted => {
            fmt!("Installing {} failed", name)
        }
    }
}

fn removal_outcome(name: &str, status: WidgetInstallStatus) -> String {
    match status {
        WidgetInstallStatus::Succeeded => fmt!("{} is removed", name),
        WidgetInstallStatus::Declined => fmt!("{} was not removed", name),
        WidgetInstallStatus::Busy => "Busy: another request is waiting".to_owned(),
        WidgetInstallStatus::Blocked => "Blocked from asking for an hour".to_owned(),
        WidgetInstallStatus::Unavailable => fmt!("{} cannot be removed", name),
        WidgetInstallStatus::NeedsFirmware
        | WidgetInstallStatus::Failed
        | WidgetInstallStatus::Accepted => {
            fmt!("Removing {} failed", name)
        }
    }
}

fn header(page: usize, pages: usize) -> Node {
    row(
        props!(gap: 12.0),
        [
            text(
                "App Store",
                style!(size: 32, weight: FontWeight::BOLD, color: WHITE),
            ),
            spacer(1.0),
            button!(FROM_FILE, "Install from file", style: Secondary, size: Small),
            button!(PREVIOUS, "<", style: Tertiary, size: Small, disabled: page == 0),
            text(
                fmt!("{}/{}", page + 1, pages),
                style!(size: 20, color: GRAY_40),
            ),
            button!(NEXT, ">", style: Tertiary, size: Small, disabled: page + 1 >= pages),
            button!(REFRESH, "Refresh", style: Secondary, size: Small),
        ],
    )
}

fn body(shown: Option<&[InstallableWidget]>, status: Option<&str>) -> Node {
    let mut rows: Vec<Node> = match shown {
        None => vec![note("Loading the catalogue...")],
        Some([]) => vec![note("The catalogue offers no widgets")],
        Some(widgets) => widgets.iter().map(entry).collect(),
    };
    if let Some(status) = status {
        rows.push(text(status, style!(size: 20, color: YELLOW_40)));
    }
    col(props!(gap: 8.0, flex: 1.0), rows)
}

fn row_id(package: &str) -> String {
    fmt!("{}{}", ROW_PREFIX, package)
}

fn entry(widget: &InstallableWidget) -> Node {
    let action = if widget.installed {
        button!(row_id(&widget.package).as_str(), "Remove", style: Secondary, size: Small)
    } else {
        button!(row_id(&widget.package).as_str(), "Install", style: Primary, size: Small)
    };
    row(
        props!(gap: 12.0),
        [
            text(
                widget.name.as_str(),
                style!(size: 22, weight: FontWeight::BOLD, color: WHITE),
            ),
            text(
                widget.description.as_str(),
                style!(size: 16, color: GRAY_40),
            ),
            spacer(1.0),
            action,
        ],
    )
}

fn note(message: &str) -> Node {
    text(message, style!(size: 20, color: GRAY_40))
}
