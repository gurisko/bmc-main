# Default Scenes

Every Deck ships with a factory default scene set. The defaults give a freshly provisioned or factory-reset device
meaningful content out of the box, before the user configures anything.

## User stories

### Boot into relevant content out of the box

> As a user, I want a freshly provisioned device to show useful scenes immediately so I don't have to configure it
> before it does anything.

- The Deck (BMC100) defaults to three scenes: a digital clock, the weather, and a combined scene of an analog clock
  beside the weather.
- The default weather widgets show Prague until the user sets a location, with forecast times in the location's
  timezone.

### See the default scenes rotate automatically

> As a user, I want the default scenes to cycle on their own so the device shows all of its content without any
> interaction.

- Automatic scene cycling is enabled by default on all platforms.
- Each scene shows for 30 seconds and changes with a slide transition.

### Keep my own configuration untouched

> As a user, I want factory defaults to apply only when the device has no configuration so my own scenes are never
> overwritten.

- Platform defaults apply when no configuration file exists — on first boot or after a factory reset.
- An existing configuration is loaded as-is; defaults are never merged into it.
- A configuration that exists but cannot be loaded is backed up next to the original and replaced with the platform
  defaults.

## Constraints

- The default scene set is fixed per product at build time.
- Defaults reference only widgets shipped in the factory image; the init tarball carries every shippable widget so the
  default scenes are always satisfiable.
