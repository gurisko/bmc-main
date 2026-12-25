# Config Migration on Upgrade

The device config carries a schema version. Whenever a BMC Application upgrade ships a newer config schema, the config
already on disk is migrated up to it automatically — once, on first start of the new version, with no prompt and no
manual step. The user never has to know that the schema changed, or that a file moved.

Migration is a chain of one-hop upgrade steps: each schema version knows how to read the version directly below it and
produce the next one. A config that is several versions behind is walked up one step at a time until it matches the
version the running BMC Application expects. Today the chain reaches schema version `2`: version `0` is the legacy
slint-monolith config, version `1` the first manifest-driven widget schema, and version `2` moves saved accounts to
typed credential instances. Every later schema bump adds one more step to the same chain, and the guarantees below
(automatic, transparent, and validated before write) hold for every future upgrade the same way.

## User stories

### Transparent upgrade

> As a user, I want my scenes and widget layouts to survive a BMC Application upgrade without having to re-create them.

- The migration runs once on first boot of the new BMC Application. No prompt, no manual step.
- The upgrade is applied in memory; the config on disk is left unchanged until the first time a setting is actually
  changed, at which point the upgraded config is written.
- Device settings survive too: alarms, night mode, brightness, sound volume, localization, scene cycling, the LED and
  boot-sound switches, and auto-upgrade preferences all carry over unchanged.
- Scene IDs, widget positions, and widget sizes are preserved. The grid the user built still looks the same.
- The v0 migration keeps at most 56 widgets active. When an enabled scene would cross that limit, the whole scene is
  retained but disabled; its widgets and settings remain available to the user.
- Migration continues examining later scenes after disabling an overflowing scene. A later scene remains enabled when
  all of its widgets fit within the remaining capacity.
- Each upgrade step translates the widgets it has an equivalent for and drops the rest. Only the clock and weather
  widgets ship, so the v0 → v1 step carries over only the legacy clock, with its settings, and the legacy Braiins Forge
  weather widget, with its location. Their positions carry over and they work immediately.
- Every other legacy widget is dropped, with a `warn!` line naming the unsupported kind or URL. Dropped widgets are not
  preserved as empty placeholders.
- Saved accounts survive too. The version `1` → `2` step migrates a Braiins Pool account to the typed-credential shape,
  keeping its name and token; the user never re-enters it.

### Widget settings across a widget upgrade

> As a user, I want a widget's settings to carry over when a widget release changes what the widget can be configured
> with, so I do not have to set up my scenes again.

- Each configured widget remembers which widget version its settings were saved for.
- Settings saved for an older version are converted before the widget starts, at boot and after a widget upgrade.
- When the conversion succeeds, the widget never runs on settings it no longer understands.
- A widget whose settings changed shape ships its own conversion.
- A widget without a conversion keeps every setting it still knows and gets defaults for new ones. If a saved setting no
  longer fits, it starts on its saved settings as they are. Its saved settings change only when it is edited.
- Downgrading a widget leaves its settings as the newer version wrote them, so upgrading again finds them intact.
- A running widget whose own package did not change picks up its converted settings without restarting.
- While an upgrade applies, a scene or widget edit from the web UI waits for it to finish:
  - after eight seconds the edit is refused as temporarily unavailable;
  - retrying succeeds once the upgrade has applied.
- A conversion can fail, run longer than five seconds, or produce settings the widget refuses. Then:
  - the stored settings stay as they were and the device logs why;
  - the widget starts on them;
  - the conversion is tried again at the next boot or upgrade.
