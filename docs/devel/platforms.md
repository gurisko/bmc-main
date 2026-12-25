# Supported Platforms

The application runs on one product, the Braiins Deck (`BMC100`). The source of truth is `bmc-platform`: it parses the
BOS platform string, maps that platform to a product, and expands the product into a `HardwareProfile`.

## Platform Detection

`bmc-openwrt` defaults to automatic detection:

```text
--hardware-profile auto
```

With `auto`, `bmc_platform::BmcInfo::load` reads `/etc/bos_platform`, trims the file, and parses the value as
`BosPlatform`. `Manager::platform()` then returns the detected platform. If detection was not available and no override
was provided, `bmc-openwrt` fails loudly through a `BUG:` expectation rather than silently assuming Deck hardware. Any
other board string fails to parse, so the application refuses to start on hardware it does not support.

For development and recovery, `bmc-openwrt` accepts the Deck's product code as an override:

```text
--hardware-profile BMC100
```

The override maps to the Deck's `BosPlatform`, then follows the same product/profile path as autodetection. `bmc-mock`
uses the same parser, and its `auto` value falls back to `BMC100`.

## Platform And Product Mapping

`BosPlatform` is the detected BOS/platform identity. `Product` is the hardware profile key used by the application. Each
has a single variant, and they remain separate types so a future platform string can resolve to a product with extra
runtime identification if needed.

| `/etc/bos_platform`    | `BosPlatform` | Product  | CLI override |
| ---------------------- | ------------- | -------- | ------------ |
| `stm32mp157c-ii3-bmc1` | `Bmc1`        | `BMC100` | `BMC100`     |

`Bmc1` maps to the upgrade index's `stm32mp157c-ii3-bmc1` platform.

## Hardware Profiles

`HardwareProfile::for_product` contains the display profile, optional slot grid, optional LED strip, and platform paths.
Hardware that is not present is modeled as `None`, not as a boolean.

| Product  | Logical display | Shape       | Scanout | Touch | Slot grid | LED strip       |
| -------- | --------------- | ----------- | ------- | ----- | --------- | --------------- |
| `BMC100` | `1280x480`      | rectangular | 270 deg | 0 deg | `4x2`     | APA102, 10 LEDs |

Display details:

| Product  | Advertised mode | Visible area   | Logical display | Seam overlap | DPI   |
| -------- | --------------- | -------------- | --------------- | ------------ | ----- |
| `BMC100` | `600x1280`      | `0,0 480x1280` | `1280x480`      | `4px`        | `217` |

Definitions:

- Advertised mode is the DRM mode dimensions before visible-area crop and scanout transform.
- Visible area is the subrectangle of the advertised mode that is actually visible.
- Logical display size is the visible area after the scanout transform's axis swap. The compositor, widgets, and display
  capability code use logical dimensions.
- Scanout transform is the rotation applied when the composed logical buffer is presented to the panel.
- DPI is part of the model and reports the panel's real density. Treat it as advisory for layout, not a value widgets
  must rely on for correctness.

The Deck's logical display differs from the advertised mode: it crops the `600x1280` mode to a `480x1280` visible area,
then the 270 degree scanout transform exposes it to the compositor as `1280x480`. See
[Display Scanout](display-scanout.md) for how a frame reaches the panel.

## Capabilities

`HardwareProfile::capabilities()` projects the profile into the `HardwareCapabilities` value used by `bmc` core.
`display` is the logical display information delivered to widgets, while `slot_grid` controls combined-scene support.
The value also reports sound and LED support and derives `alarm_supported` from `sound_supported` alone; an LED strip by
itself does not make an alarm. Browser clients receive the value before login as `window.SYSTEM.capabilities` from
`/system.js`.

An absent `slot_grid` means combined scenes are not supported on that hardware.

The frontend derives combined-scene support from the presence of `slot_grid` in `window.SYSTEM.capabilities` and uses it
to hide or redirect the combined-scene editor. Scene-management RPCs also reject combined-scene operations with
`FailedPrecondition` when no slot grid is available.

## Behavior

The Deck offers fullscreen scenes, combined scenes on the 4x2 slot grid, LED effects and alarms. The capability fields
stay in the model, and browser clients still gate alarm UI on `window.SYSTEM.capabilities.alarm_supported`; when it is
`false`, BMC does not initialize the alarm runtime, does not register `AlarmService`, and leaves persisted alarms
untouched.

Widget manifest matching uses the active platform capabilities:

- Fullscreen placement derives a viewport descriptor from the active display: shape, logical width, logical height, and
  DPI.
- Slot-span placement is only meaningful when a slot grid is present. The slot descriptors are the BMC100 spans: `1x1`
  -> `317x238`, `2x1` -> `638x238`, and `2x2` -> `638x480`, all rectangular with `dpi = 1`.
- A widget is supported only if one of its `supported_viewports` constraints matches the derived descriptor.

The scene-management gRPC API and frontend still expose the legacy `WidgetSize` labels: `Small`, `Medium`, `Large`, and
`Full`. The backend maps those labels to internal placement (`SlotSpan` or `Fullscreen`) and computes the reported
`supported_sizes` from the manifest's `supported_viewports`. This is a compatibility surface for the current editor and
widget layout model, not the hardware model itself.
