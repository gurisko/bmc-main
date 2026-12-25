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

use super::*;
use std::str::FromStr;

#[test]
fn the_deck_board_parses_and_maps_to_the_deck() {
    let platform = BosPlatform::from_str("stm32mp157c-ii3-bmc1").expect("BUG: parse platform");
    assert_eq!(platform, BosPlatform::Bmc1);
    assert_eq!(platform.product(), Product::Bmc100);
}

#[test]
fn another_board_fails_to_parse() {
    assert!(BosPlatform::from_str("stm32mp157c-ii2-bmm1").is_err());
}

#[test]
fn bmc100_profile_has_grid_and_led() {
    let bmc = HardwareProfile::for_product(Product::Bmc100);
    assert_eq!(
        (bmc.display.logical_width, bmc.display.logical_height),
        (1_280, 480)
    );
    assert_eq!(bmc.slot_grid.map(|g| (g.columns, g.rows)), Some((4, 2)));
    assert_eq!(bmc.led_strip.as_ref().map(|l| l.led_count), Some(10));
    assert_eq!(bmc.display.seam_overlap_px, 4);
}

#[test]
fn capabilities_mirror_the_profile() {
    let caps = HardwareProfile::for_product(Product::Bmc100).capabilities();
    assert_eq!((caps.display.width, caps.display.height), (1_280, 480));
    assert_eq!(caps.display.shape, DisplayShape::Rectangular);
    assert_eq!(caps.slot_grid.map(|g| (g.columns, g.rows)), Some((4, 2)));
}

#[test]
fn the_deck_has_wifi_sound_and_leds_but_no_ethernet() {
    let caps = HardwareProfile::for_product(Product::Bmc100).capabilities();
    assert_eq!(
        (
            caps.wifi_supported,
            caps.ethernet_supported,
            caps.sound_supported,
            caps.led_supported,
            caps.alarm_supported,
        ),
        (true, false, true, true, true),
        "(wifi, ethernet, sound, led, alarm)"
    );
    assert!(
        !caps.cable_parks_setup_ap(),
        "without a port, bmc owns the setup access point"
    );
}

#[test]
fn alarm_support_follows_sound_not_the_led_strip() {
    let sound_only = HardwareProfile {
        led_strip: None,
        ..HardwareProfile::for_product(Product::Bmc100)
    }
    .capabilities();
    assert!(sound_only.sound_supported);
    assert!(!sound_only.led_supported);
    assert!(sound_only.alarm_supported);
}

/// A synthetic Deck serial `BF0001B00yy00B0000000000`
/// with the given packed `yy` version component.
fn deck_serial(version_yy: u8) -> BoardSerial {
    let mut raw = [
        0xBF, 0x00, 0x01, 0xB0, 0x00, 0x00, 0x0B, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    raw[4] |= version_yy >> 4;
    raw[5] = version_yy << 4;
    BoardSerial::parse(raw).expect("BUG: synthetic deck serial must parse")
}

fn usb_chip(syspath: &str) -> WifiChip {
    WifiChip::UsbNl80211 {
        syspath: PathBuf::from(syspath),
    }
}

#[test]
fn serial_revision_pins_bmc100_wifi_chip() {
    let cases = [
        (0x01, WIFI_USB_HUBLESS),
        (0x02, WIFI_USB_HUBBED),
        (0x03, WIFI_USB_HUBBED),
    ];
    for (version_yy, expected) in cases {
        let chip = HardwareProfile::for_product(Product::Bmc100)
            .locate_wifi_chip(Some(&deck_serial(version_yy)));
        assert_eq!(chip, usb_chip(expected), "version yy={version_yy:#04x}");
    }
}

#[test]
fn bmc100_without_serial_probes_first_existing_candidate() {
    let location = HardwareProfile::for_product(Product::Bmc100).wifi_location(None);
    let chip = location.locate_with(|path| path == Path::new(WIFI_USB_HUBLESS));
    assert_eq!(chip, usb_chip(WIFI_USB_HUBLESS));
}

#[test]
fn bmc100_probe_falls_back_to_hubbed_when_nothing_exists() {
    let location = HardwareProfile::for_product(Product::Bmc100).wifi_location(None);
    let chip = location.locate_with(|_| false);
    assert_eq!(
        chip,
        usb_chip(WIFI_USB_HUBBED),
        "hubbed is the primary candidate"
    );
}

#[test]
fn bmc100_probe_prefers_hubbed_when_both_exist() {
    let location = HardwareProfile::for_product(Product::Bmc100).wifi_location(None);
    let chip = location.locate_with(|_| true);
    assert_eq!(chip, usb_chip(WIFI_USB_HUBBED), "hubbed outranks hubless");
}

#[test]
fn non_deck_serial_probes_bmc100_candidates() {
    let mut raw = [
        0xBF, 0x00, 0x01, 0xB0, 0x00, 0x20, 0x0B, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    raw[2] = 0x02;
    let foreign = BoardSerial::parse(raw).expect("BUG: product 0002 serial must parse");
    let location = HardwareProfile::for_product(Product::Bmc100).wifi_location(Some(&foreign));
    let chip = location.locate_with(|path| path == Path::new(WIFI_USB_HUBLESS));
    assert_eq!(
        chip,
        usb_chip(WIFI_USB_HUBLESS),
        "a foreign serial must fall back to probing, not pin a path"
    );
}

#[test]
fn profile_override_maps_codes_and_auto() {
    assert_eq!(
        "auto"
            .parse::<HardwareProfileSelection>()
            .expect("BUG: \"auto\" is a valid profile override"),
        HardwareProfileSelection::Auto
    );
    assert_eq!(
        "BMC100"
            .parse::<HardwareProfileSelection>()
            .expect("BUG: \"BMC100\" is a valid profile override"),
        HardwareProfileSelection::Platform(BosPlatform::Bmc1)
    );
    assert!("bmm101".parse::<HardwareProfileSelection>().is_err());
    assert_eq!(
        Option::<BosPlatform>::from(HardwareProfileSelection::Auto),
        None
    );
    assert_eq!(
        Option::<BosPlatform>::from(HardwareProfileSelection::Platform(BosPlatform::Bmc1)),
        Some(BosPlatform::Bmc1)
    );
}

/// A core without a version ships no file, and a blank file says no more.
#[test]
fn read_packages_version_reads_trimmed_file_and_treats_missing_or_empty_as_none() {
    let tmp = tempfile::tempdir().expect("BUG: tempdir");
    let etc = tmp.path().join("etc");
    std::fs::create_dir_all(&etc).expect("BUG: create etc");

    let read =
        || read_packages_version(tmp.path()).expect("a readable or absent file is not an error");
    assert_eq!(read(), None);

    std::fs::write(etc.join("bmc_version"), "\n").expect("BUG: write empty");
    assert_eq!(read(), None);

    std::fs::write(etc.join("bmc_version"), "2026.09.18-39e9db98-26.10\n").expect("BUG: write");
    assert_eq!(read().as_deref(), Some("2026.09.18-39e9db98-26.10"));
}

/// The caller must learn why the rows vanished, not see an absent file.
#[test]
fn read_packages_version_reports_a_read_failure_other_than_absence() {
    let tmp = tempfile::tempdir().expect("BUG: tempdir");
    std::fs::create_dir_all(tmp.path().join("etc/bmc_version"))
        .expect("BUG: create a dir at the file path");

    let err =
        read_packages_version(tmp.path()).expect_err("a directory at the path is a read failure");

    assert_ne!(err.kind(), std::io::ErrorKind::NotFound);
}
