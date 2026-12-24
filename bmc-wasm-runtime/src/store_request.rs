//! Widget requests to browse the device's catalogue and install or uninstall widgets.

/// One store request the runtime publishes on the host-side channel.
/// The longest package name an install may give; longer is refused before it is read.
/// Well over the longest widget package, `widget-custom_` and a 64-byte widget name.
pub const MAX_STORE_PACKAGE_NAME_BYTES: u32 = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreRequest {
    ListInstallable,
    Install {
        request_id: u32,
        package: String,
    },
    /// A widget package archive a fetch brought in.
    InstallFile {
        request_id: u32,
        package: bmc_widget_protocol::PackageFile,
    },
    Uninstall {
        request_id: u32,
        package: String,
    },
}
