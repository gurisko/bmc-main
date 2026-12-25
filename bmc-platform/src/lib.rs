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

#[cfg(feature = "backlight")]
pub mod backlight;
#[cfg(feature = "backlight")]
pub mod generic_backlight_driver;
#[cfg(feature = "linux-input")]
pub mod linux_input;
pub mod serial_number;

use index_bmc::BmcPlatform as IndexBmcPlatform;
use serde::Serialize;
use serial_number::{BoardSerial, PcbVersion};
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::{fs, io};
use strum::{EnumIter, EnumMessage, EnumString};
use thiserror::Error;

#[derive(Error, Debug)]
pub enum LoadError {
    #[error("I/O error loading {path}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error(transparent)]
    Parse(#[from] strum::ParseError),
}

#[derive(Debug, Clone, Copy, EnumString, Eq, PartialEq, EnumMessage, EnumIter, Hash)]
pub enum BosPlatform {
    #[strum(serialize = "stm32mp157c-ii3-bmc1")]
    Bmc1,
}

impl Display for BosPlatform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Write first serialization, if available (should be always true).
        // In an unlikely case of no serialization, report the platform as unknown.
        write!(
            f,
            "{}",
            self.get_serializations().first().unwrap_or(&"unknown")
        )
    }
}

impl From<BosPlatform> for IndexBmcPlatform {
    fn from(value: BosPlatform) -> Self {
        match value {
            BosPlatform::Bmc1 => IndexBmcPlatform::Stm32mp157cIi3Bmc1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Product {
    Bmc100,
}

impl Product {
    #[must_use]
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Bmc100 => "Braiins Deck",
        }
    }
}

impl BosPlatform {
    #[must_use]
    pub fn product(self) -> Product {
        match self {
            Self::Bmc1 => Product::Bmc100,
        }
    }
}

/// A parsed `--hardware-profile` value: either a specific product code or
/// `auto`, which defers to the platform detected at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardwareProfileSelection {
    Auto,
    Platform(BosPlatform),
}

impl FromStr for HardwareProfileSelection {
    type Err = UnknownProfile;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_uppercase().as_str() {
            "AUTO" => Ok(Self::Auto),
            "BMC100" => Ok(Self::Platform(BosPlatform::Bmc1)),
            _ => Err(UnknownProfile(value.to_owned())),
        }
    }
}

impl From<HardwareProfileSelection> for Option<BosPlatform> {
    fn from(selection: HardwareProfileSelection) -> Self {
        match selection {
            HardwareProfileSelection::Auto => None,
            HardwareProfileSelection::Platform(platform) => Some(platform),
        }
    }
}

#[derive(Error, Debug)]
#[error("unknown hardware profile: {0}")]
pub struct UnknownProfile(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DisplayShape {
    Rectangular,
    Round,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayTransform {
    Deg0,
    Deg90,
    Deg270,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchTransform {
    Deg0,
    Deg90,
    Deg270,
}

/// Mesa's etnaviv debug flags, which the compositor sets for itself and keeps from its clients.
pub const ETNA_MESA_DEBUG_ENV: &str = "ETNA_MESA_DEBUG";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisibleArea {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Panel-only display snapshot delivered to widgets via the Wayland
/// `display_info` event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DisplayInfo {
    pub width: u32,
    pub height: u32,
    pub shape: DisplayShape,
    pub dpi: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayProfile {
    pub logical_width: u32,
    pub logical_height: u32,
    pub advertised_width: u32,
    pub advertised_height: u32,
    pub shape: DisplayShape,
    pub dpi: u32,
    pub scanout_transform: DisplayTransform,
    pub touch_transform: TouchTransform,
    pub visible_area: VisibleArea,
    /// Scene-transition overlap compensating for GC400 edge-sampling under rotated scanout.
    pub seam_overlap_px: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SlotGrid {
    pub columns: usize,
    pub rows: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedStripKind {
    Apa102,
}

#[derive(Debug, Clone)]
pub struct LedStripProfile {
    pub kind: LedStripKind,
    pub device: PathBuf,
    pub led_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "hardware capability flags model a product profile, not a state machine"
)]
pub struct HardwareCapabilities {
    pub display: DisplayInfo,
    pub slot_grid: Option<SlotGrid>,
    pub sound_supported: bool,
    pub led_supported: bool,
    pub alarm_supported: bool,
    pub wifi_supported: bool,
    pub ethernet_supported: bool,
    pub product_name: &'static str,
}

impl HardwareCapabilities {
    /// Whether the platform's cable hotplug, rather than bmc, owns the setup access point
    /// and takes it down while a cable is up.
    #[must_use]
    pub fn cable_parks_setup_ap(&self) -> bool {
        self.wifi_supported && self.ethernet_supported
    }
}

/// Realtek USB WiFi behind the on-board USB hub (BMC100 hubbed revision).
const WIFI_USB_HUBBED: &str =
    "/sys/devices/platform/soc/5800d000.usbh-ehci/usb3/3-1/3-1.1/3-1.1:1.0";
/// Realtek USB WiFi wired directly to the EHCI root port (BMC100 hubless revision).
const WIFI_USB_HUBLESS: &str = "/sys/devices/platform/soc/5800d000.usbh-ehci/usb3/3-1/3-1:1.0";

/// BMC100 boards carry the USB hub from PCB version `000200` on;
/// later revisions are expected to keep it.
const BMC100_FIRST_HUBBED_VERSION: PcbVersion = PcbVersion::new(0, 0x02, 0);

/// The WiFi radio a board carries and where it sits on the bus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WifiChip {
    /// USB-attached nl80211 radio.
    UsbNl80211 { syspath: PathBuf },
}

impl WifiChip {
    fn usb(syspath: &str) -> Self {
        Self::UsbNl80211 {
            syspath: PathBuf::from(syspath),
        }
    }

    #[must_use]
    pub fn syspath(&self) -> &Path {
        match self {
            Self::UsbNl80211 { syspath } => syspath,
        }
    }
}

enum WifiLocation {
    Fixed(WifiChip),
    Probe(Vec<WifiChip>),
}

impl WifiLocation {
    fn locate_with(self, exists: impl Fn(&Path) -> bool) -> WifiChip {
        match self {
            Self::Fixed(chip) => chip,
            Self::Probe(candidates) => candidates
                .iter()
                .find(|chip| exists(chip.syspath()))
                .cloned()
                .or_else(|| candidates.into_iter().next())
                .expect("BUG: probe candidate lists are built non-empty"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PlatformPaths {
    pub backlight: Option<PathBuf>,
    pub scanout_node: PathBuf,
    pub render_node: PathBuf,
}

#[derive(Debug, Clone)]
pub struct HardwareProfile {
    pub product: Product,
    pub display: DisplayProfile,
    pub slot_grid: Option<SlotGrid>,
    pub led_strip: Option<LedStripProfile>,
    pub paths: PlatformPaths,
}

impl HardwareProfile {
    #[must_use]
    pub fn for_product(product: Product) -> Self {
        let paths = PlatformPaths {
            backlight: Some(PathBuf::from("/sys/class/backlight/display-bl")),
            scanout_node: PathBuf::from("/dev/dri/card1"),
            render_node: PathBuf::from("/dev/dri/renderD128"),
        };
        match product {
            Product::Bmc100 => Self {
                product,
                display: DisplayProfile {
                    logical_width: 1_280,
                    logical_height: 480,
                    advertised_width: 600,
                    advertised_height: 1_280,
                    shape: DisplayShape::Rectangular,
                    dpi: 217,
                    scanout_transform: DisplayTransform::Deg270,
                    touch_transform: TouchTransform::Deg0,
                    visible_area: VisibleArea {
                        x: 0,
                        y: 0,
                        width: 480,
                        height: 1_280,
                    },
                    seam_overlap_px: 4,
                },
                slot_grid: Some(SlotGrid {
                    columns: 4,
                    rows: 2,
                }),
                led_strip: Some(LedStripProfile {
                    kind: LedStripKind::Apa102,
                    device: PathBuf::from("/dev/spidev0.0"),
                    led_count: 10,
                }),
                paths,
            },
        }
    }

    /// The board's WiFi radio.
    ///
    /// A Deck serial pins BMC100 to the hubbed or hubless syspath
    /// by PCB revision; without one the candidates are probed for existence,
    /// falling back to the primary when the radio has not enumerated yet;
    /// the syspath is opened lazily.
    #[must_use]
    pub fn locate_wifi_chip(&self, serial: Option<&BoardSerial>) -> WifiChip {
        self.wifi_location(serial).locate_with(Path::exists)
    }

    fn wifi_location(&self, serial: Option<&BoardSerial>) -> WifiLocation {
        match self.product {
            Product::Bmc100 => {
                let deck_version = serial
                    .filter(|serial| serial.product() == serial_number::PRODUCT_DECK)
                    .map(BoardSerial::pcb_version);
                match deck_version {
                    Some(version) if version >= BMC100_FIRST_HUBBED_VERSION => {
                        WifiLocation::Fixed(WifiChip::usb(WIFI_USB_HUBBED))
                    }
                    Some(_) => WifiLocation::Fixed(WifiChip::usb(WIFI_USB_HUBLESS)),
                    None => WifiLocation::Probe(vec![
                        WifiChip::usb(WIFI_USB_HUBBED),
                        WifiChip::usb(WIFI_USB_HUBLESS),
                    ]),
                }
            }
        }
    }

    #[must_use]
    pub fn capabilities(&self) -> HardwareCapabilities {
        let (sound_supported, wifi_supported, ethernet_supported) = match self.product {
            Product::Bmc100 => (true, true, false),
        };
        let led_supported = self.led_strip.is_some();
        HardwareCapabilities {
            display: DisplayInfo {
                width: self.display.logical_width,
                height: self.display.logical_height,
                shape: self.display.shape,
                dpi: self.display.dpi,
            },
            slot_grid: self.slot_grid,
            sound_supported,
            led_supported,
            alarm_supported: sound_supported,
            wifi_supported,
            ethernet_supported,
            product_name: self.product.display_name(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct BosVersion {
    pub full: String,
    pub major: String,
    pub is_bos_plus: bool,
}

impl BosVersion {
    const BOS_PLUS_SUFFIX: &str = "-plus";

    pub fn new<T: ToString>(full: &T, major: &T) -> Self {
        // TODO: do better parsing of BOS version
        let full = full.to_string();
        let major = major.to_string();
        Self {
            is_bos_plus: full.contains(Self::BOS_PLUS_SUFFIX),
            full,
            major,
        }
    }
}

#[derive(Debug, Clone)]
pub struct BmcInfo {
    pub bmc_platform: BosPlatform,
    pub bos_version: BosVersion,
}

impl BmcInfo {
    const BOS_PLATFORM_PATH: &str = "etc/bos_platform";
    const BOS_VERSION_PATH: &str = "etc/bos_version";
    const BOS_MAJOR_VERSION_PATH: &str = "etc/bos_major";

    /// Standard BosInfo loader that ignores any path prefix
    pub fn load() -> Result<Self, LoadError> {
        Self::load_with_path_prefix::<&Path>(None)
    }

    /// Optional `path_prefix` to be appended to the configuration path of each element
    pub fn load_with_path_prefix<P: AsRef<Path>>(
        path_prefix: Option<P>,
    ) -> Result<Self, LoadError> {
        let path_prefix = path_prefix
            .map_or(PathBuf::from(std::path::MAIN_SEPARATOR.to_string()), |p| {
                p.as_ref().to_owned()
            });
        Ok(Self {
            bmc_platform: BosPlatform::from_str(&Self::read_to_string(
                &path_prefix,
                Self::BOS_PLATFORM_PATH,
            )?)?,
            bos_version: BosVersion::new(
                &Self::read_to_string(&path_prefix, Self::BOS_VERSION_PATH)?,
                &Self::read_to_string(&path_prefix, Self::BOS_MAJOR_VERSION_PATH)
                    .unwrap_or_default(),
            ),
        })
    }

    fn read_to_string(
        path_prefix: impl AsRef<Path>,
        info_path: &'static str,
    ) -> Result<String, LoadError> {
        let final_path = path_prefix.as_ref().join(info_path);
        fs::read_to_string(&final_path)
            .map(|s| s.trim().to_owned())
            .map_err(|e| LoadError::Io {
                source: e,
                path: final_path,
            })
    }

    #[must_use]
    pub fn new(bmc_platform: BosPlatform, bos_version: BosVersion) -> Self {
        Self {
            bmc_platform,
            bos_version,
        }
    }

    #[inline]
    #[must_use]
    pub fn is_bos_plus(&self) -> bool {
        self.bos_version.is_bos_plus
    }
}

const PACKAGES_VERSION_PATH: &str = "etc/bmc_version";

/// The packages version the installed core ships in `/etc/bmc_version`.
/// Read on every call: a package upgrade replaces the file without restarting the application.
/// `Ok(None)` when the file is missing or blank; any other read failure is the caller's to report.
pub fn read_packages_version(root: impl AsRef<Path>) -> io::Result<Option<String>> {
    let path = root.as_ref().join(PACKAGES_VERSION_PATH);
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    let trimmed = contents.trim();
    Ok((!trimmed.is_empty()).then(|| trimmed.to_owned()))
}

#[cfg(test)]
mod test;
