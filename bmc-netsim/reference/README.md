# Vendored upstream API references

The netsim device profiles (`bmc-netsim/src/devices/`) are modelled against upstream APIs. This directory records the
miner firmware contracts so the shapes can be checked in-repo, without spelunking other repositories — see the "Scope"
note in [`../README.md`](../README.md).

These are **snapshots, not living copies**: each carries its provenance below. Refresh when a consumer needs a field the
current snapshot predates.

## Device capabilities at a glance

What each family's API actually exposes — recorded here so it need not be re-derived from the upstream sources every
time:

| family    | MAC address                              | temperature sensors                              |
| --------- | ---------------------------------------- | ------------------------------------------------ |
| **BOS+**  | `mac_address` on `/api/v1/miner/details` | one per hashboard → a genuine min/avg/max spread |
| **AxeOS** | `macAddr` on `/api/system/info`          | `temp`, plus `temp2` on multi-sensor boards      |
| **uBOS**  | **none** — the API carries no MAC field  | a **single** `temperatureCelsius`                |

BOS+ and AxeOS expose a MAC, uBOS does not. Only multi-sensor devices have a real temperature spread; single-sensor uBOS
reports one value — the model should not fabricate a min/avg/max from it.

## `boser-openapi.json` — BOS+ (BOSminer) REST API

- **Spec**: Braiins OS Public REST API, `v1.3.0` (OpenAPI 3.1).
- **Source**: `git@gitlab.ii.zone:bos/bos-main.git`, path `open/boser/openapi.json`.
- **Commit**: `14b4e3d975` on branch `mfi/BOM-1584/mbos+ubos` (a feature branch as of 2026-07-14; refresh from `master`
  once it lands).
- **Retrieved**: 2026-07-14, pretty-printed through `jq`.

Refresh:

```sh
git -C <bos-main> show mfi/BOM-1584/mbos+ubos:open/boser/openapi.json | jq . > bmc-netsim/reference/boser-openapi.json
```

Consumed by the offline overlay's poller (`system-overlays/bmc-overlay-offline/src/bos.rs`, which reads
`/api/v1/performance/tuner-state` and `/api/v1/miner/hw/hashboards`) and `src/devices/bos.rs`. MAC and hostname live on
`GetMinerDetailsResponse` (`/api/v1/miner/details`) and `GetNetworkInfoResponse`; hashboard temperatures on the
`Hashboard` / `Temperature` schemas.

## AxeOS (ESP-Miner) — not vendored

Open source. The `/api/system/info` contract (including `macAddr`, `temp`, `temp2`) is specified in
[`main/http_server/openapi.yaml`](https://github.com/bitaxeorg/ESP-Miner/blob/master/main/http_server/openapi.yaml).
Snapshot it here if an offline copy is wanted.

## uBOS (micro-BOS) — source located, not vendored

The uBOS API lives in a **separate repo**, `gitlab.ii.zone/jan.krejci/rusty-boards`, under
`boards/ubos-main/ubos/ubos-api/src` (linked from ticket BDK-506). `bos-main`'s `testing/ubos/` is only a stratum device
simulator, not the device-facing REST API. Its `SystemInfo` (`/api/system/info`) and `SystemNetwork`
(`/api/system/network`) schemas expose `ip`, `hostname`, and a single `temperatureCelsius` — **no MAC**, one sensor.

Caveat: that firmware is migrating to a Bitaxe-shaped `/api/system/info` (`apiVariant: "ubos-0.1"`, camelCase, no power
field), while `src/devices/ubos.rs` still serves the legacy `/api/info` (`power_out_mw`, `temperature`, `name`). Vendor
a snapshot here once a consumer targets the new endpoint.
