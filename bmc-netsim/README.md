# bmc-netsim

A generic **mDNS + REST network-resource simulator**. It advertises fake devices over real mDNS on the LAN and serves
their HTTP endpoints, so a widget (or anything else) discovers and polls them exactly as it would real hardware — no
physical devices required.

The engine knows nothing about any particular device. A **device profile** declares how a resource announces itself,
what endpoints it serves, and the shape of their responses. Profiles ship as slim, typed modules under `src/devices/`;
the engine (`announce`, `respond`, `value`, `render`) is device-agnostic.

## Scope: a subset modelled from upstream

Each device profile reproduces **only** the fields a consumer reads — the weather widget for the Nexus weather endpoint.
It is a deliberate subset, not a mirror of the upstream API.

So a field being absent from a profile is **not** evidence that the upstream API lacks it; it only means no consumer has
needed it yet. Before concluding a field is unavailable, check the upstream source of truth (the API's openapi/spec or
the firmware), never netsim. When a consumer starts reading a new field, model it here too.

## Quick start

```sh
# Run the devices a blueprint describes.
cargo run -p bmc-netsim -- run bmc-netsim/blueprints/example.json5

# Print the blueprint JSON schema (editor autocomplete / validation, CI drift guard).
cargo run -p bmc-netsim -- schema
```

Unpinned devices fill ports from `20000` upward in blueprint order, skipping any an instance pins via `port`. A widget
browsing the LAN finds an announced device over mDNS and polls its `host:port`; a cloud profile is reached by its port
alone.

## Blueprint

A blueprint is JSON5, loaded from disk: a list of device instances. Each names a `device`, supplies that device's typed
`params`, and optionally a `count` and a pinned `port` (a `count` fans out from the pinned base; pinning the same port
twice refuses the blueprint). Point `$schema` at the generated schema for editor autocomplete and validation.

```json5
{
  "$schema": "../blueprint.schema.json",
  instances: [
    { device: "weather" },                                    // a healthy forecast
    { device: "weather", params: { warmup_secs: 60 } },       // 503 until a minute in
    { device: "weather", params: { status: 404 }, port: 20502 }, // a location miss on a pinned port
  ],
}
```

Scenarios are just params — there is no scenario type. A failing deployment is `status: 503`; a slow start is
`warmup_secs`.

## Dynamic values

Any leaf of a response body may be dynamic, re-evaluated on every request:

```json5
{ "$value": { kind: "drift",  center: 100000, amp: 2000, period_s: 300, jitter: 400 } }
{ "$value": { kind: "ranged", min: 60, max: 70 } }
{ "$value": { kind: "fixed",  value: 65 } }
```

`drift` is a slow sine wander around `center` (with light `jitter`), `ranged` is a uniform draw, `fixed` is a constant.
Everything else in a body is served verbatim. Device profiles build these from their typed params.

## Devices

| `device`  | mDNS service             | endpoints                               |
| --------- | ------------------------ | --------------------------------------- |
| `weather` | — (cloud, not announced) | Nexus `/api/v1/data/weather/{location}` |

Each device's params live in its module and appear in the schema under `<Name>Params`, such as `WeatherParams`.

## Cloud profiles

A profile may also simulate a cloud API rather than a LAN device: it announces nothing (`announce: None`) and is reached
by its port alone — how a consumer routes traffic to that port is the consumer's business. `weather` is the one that
exists.

## Adding a device

1. Copy `src/devices/<name>.rs`: a `Params` struct (`#[derive(Deserialize, JsonSchema)]`, `#[serde(default)]`,
   `#[schemars(rename = "<Name>Params")]`) plus a `resource()` builder that returns its announce + endpoints. Assets, if
   any, go in `src/devices/<name>/`.
2. Register it: add `pub mod <name>;` to `src/devices.rs` and a `<Name>` variant to the `Instance` enum in
   `src/blueprint.rs`.
3. Regenerate the schema: `UPDATE_SCHEMA=1 cargo test -p bmc-netsim`.

## Schema and drift guard

`blueprint.schema.json` is a committed, generated artifact — the source of editor validation. A test
(`blueprint_schema_is_current`) regenerates it in memory and fails if the committed file is stale, so the schema and the
Rust types can never diverge. Regenerate with `UPDATE_SCHEMA=1 cargo test -p bmc-netsim` (or
`cargo run -p bmc-netsim -- schema`).
