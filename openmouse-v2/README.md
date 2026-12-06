# OpenMouse v2

Native configurator for gaming mice and keyboards: a headless daemon owns the
hardware, a CLI talks to it over a local socket, and a GPU desktop UI is a
thin client of the same daemon. Pure Rust, no JavaScript anywhere in the tree
(`tools/import-protocols` is a standalone offline importer, not a workspace
member).

| Binary | Crate | Role |
|---|---|---|
| `openmoused` | `openmouse-daemon` | Background daemon: core worker thread, HID, RPC + legacy sockets. Zero GPU dependencies. |
| `omctl` | `openmouse-cli` | Scriptable CLI client (status, list, set, profiles, sniff). |
| `openmouse` (installed name) / `openmouse-ui` (cargo name) | `openmouse-ui` | Rune/wgpu desktop UI. Thin RPC client; falls back to an embedded in-process worker when the daemon is unreachable, and runs fully embedded under `OPENMOUSE_MOCK`. |
| — | `openmouse-core` | Headless engine: one worker thread owns device lifecycle, write queue, profiles, rules, settings, logging. |
| — | `openmouse-protocol` | Device drivers + declarative TOML device specs + mock devices. |
| — | `openmouse-hid` | hidapi transport: device groups/splits, feature routing, reader threads, wire tap. |
| — | `openmouse-platform` | OS integration: single-instance socket, autostart, hotplug, Hyprland focus, game watcher/scanner, tray, capped HTTP, updater. |

## Build, run, test

Toolchain is pinned by `mise.toml` (stable Rust via `mr-boxington`/mbx, plus
`cargo-nextest`, `cargo-deny`, `cargo-machete`). Run everything from
`openmouse-v2/`:

```sh
mise run check       # cargo check --workspace --all-targets
mise run test        # cargo nextest run --workspace --all-features
mise run lint        # clippy -D warnings, cargo deny, cargo machete, scripts/guardrails.sh
mise run guardrails  # architecture checks only (view-file ≤400 LOC, UI must not import openmouse-hid, Select requires current_label)
mise run cache-stats # explain last mbx build-cache result
```

Direct cargo (same toolchain):

```sh
MBX_DISPLAY=plain mise exec -- cargo build --release   # target/release/{openmoused,omctl,openmouse-ui}
MBX_DISPLAY=plain mise exec -- cargo build --profile release-quick  # faster, unoptimized-for-size builds
./target/release/openmoused                            # daemon (usually via systemd user unit, below)
./target/release/openmouse-ui                          # GUI (auto-spawns openmoused if missing)
./target/release/omctl status                          # CLI
```

Hardware smoke examples (read-only unless flags given):

```sh
cargo run -p openmouse-hid --example enumerate          # enumerate/open/close/reopen
cargo run -p openmouse-protocol --example compx_probe   # 0x1d57 read/write verification probe
```

### Mock mode (no hardware)

`OPENMOUSE_MOCK` takes a comma-separated token list; each token yields one
mock device. A trailing `!` on any token suppresses real HID enumeration.

| Token | Mock device |
|---|---|
| `slx` | Logitech G Pro X Superlight (046d:c547), battery 82% |
| `ulx` | Logitech G Pro Ultralight (046d:c53a), battery 47% |
| `mag` | MCHOSE GX87 Magnetic keyboard (373b:0104) |
| `kb` | VIA keyboard (feed:0001) |
| `mchose` | MCHOSE keyboard fixture |
| `x3` | Attack Shark X3 fixture |

```sh
OPENMOUSE_MOCK=slx,kb ./target/release/openmouse-ui
OPENMOUSE_MOCK=slx! ./target/release/openmouse-ui     # mock only, no real HID
```

In mock mode the daemon/UI run the embedded worker and the Hardware Lab
labels its synthetic signal with a **Mock Signal** badge (see below).

### Environment overrides

| Variable | Effect |
|---|---|
| `OPENMOUSE_MOCK` | Mock device tokens (above). |
| `OPENMOUSE_SETTINGS_FILE` | Settings JSON path (default `$XDG_CONFIG_HOME/openmouse/settings.json`). |
| `OPENMOUSE_PROFILES_FILE` | Profiles JSON path (default `$XDG_CONFIG_HOME/openmouse/profiles.json`). |
| `OPENMOUSE_RESTORES_FILE` | Game-profile restore snapshots path (same config dir by default). |
| `OPENMOUSE_LOG_DIR` | Log directory (default `$XDG_STATE_HOME/openmouse`, else `~/.local/state/openmouse`). |
| `OPENMOUSE_ALLOW_PROVISIONAL=1` | Allows writes for specs whose `write_verified` is false (compx family). The bundled Attack Shark R1 spec is verified. |
| `OPENMOUSE_UPDATE_URL` | Updater endpoint override. |
| `XDG_RUNTIME_DIR` | Socket directory base: `$XDG_RUNTIME_DIR/openmouse/{openmouse-daemon.sock,instance.sock}` (fallback: system temp dir). |
| `HYPRLAND_INSTANCE_SIGNATURE` | Hyprland socket2 source for the focus watcher. |

## `omctl` CLI reference

`omctl` talks newline-delimited JSON RPC to
`$XDG_RUNTIME_DIR/openmouse/openmouse-daemon.sock`. Exit codes: `0` success,
`1` no device / daemon unreachable (mutating commands), `2` usage error.
Status-family outputs are JSON and exit `0` even when offline.

| Command | Behavior |
|---|---|
| `omctl` (bare) | Same as `omctl status --json`. |
| `omctl list` | One tab-separated line per device: `key<TAB>name[<TAB>battery%][<TAB>dpi DPI][<TAB>hz Hz]`. Offline/none: `no devices (daemon offline or none connected)`. |
| `omctl status [--json]` | One-line `StatusSnapshot` JSON (schema below), or `{"connected":false}` when no snapshot is available. Falls back to the legacy single-instance socket when the daemon RPC socket does not answer. |
| `omctl status --waybar` | Waybar JSON (schema below); `{"text":"","class":"offline"}` when disconnected. |
| `omctl status --watch` | Persistent subscription: streams every daemon `RpcEvent` line as-is. Prints one `{"connected":false}` line per disconnect episode; reconnects with 500 ms → 2 s capped backoff. |
| `omctl set <control> <value> [--device <key>]` | Writes one control on the first listed device (or `--device`). `polling` is accepted as an alias for `polling_rate`. Value parsing: integer → JSON int, float → float, `true`/`false` → bool, else string. Sent unconfirmed; dangerous edits are gated daemon-side by the confirmation rules (see ARCHITECTURE.md) and complete via the write queue read-back. |
| `omctl profile apply <game>` | Apply the stored profile for `<game>` to its device(s). |
| `omctl profile release` | Release the active override on the first listed device (restores the pre-apply snapshot). |
| `omctl sniff [--device <key>]` | Prints up to 8 wire packet-diff lines captured by the daemon for the device (default device key `046d:c547` when omitted). Offline: `no packet diffs captured (daemon offline?)`. |
| `omctl sniff --device <key> --emit-toml` | Prints a starter TOML device spec for the key (name/brand from the daemon device list when known). |

### Status JSON schema

`StatusSnapshot` (also the payload of RPC `State` events):

```json
{
  "connected": true,
  "device_name": "Attack Shark R1",
  "battery_pct": 84,
  "charging": false,
  "dpi": 1600,
  "polling_hz": 1000,
  "active_game": "VALORANT",
  "low_battery_threshold": 20,
  "event": null
}
```

`device_name`, `battery_pct`, `dpi`, `polling_hz`, `active_game`, `event` are
nullable; `charging` is a bool; `low_battery_threshold` defaults to 20.

### Waybar JSON schema

From `omctl status --waybar` (and identically from the UI binary's
`openmouse-ui status --waybar` legacy path):

```json
{"text":"󰝼 84%","percentage":84,"class":"connected","tooltip":"Attack Shark R1\n1600 DPI · 1000 Hz\nProfile: VALORANT"}
```

- Battery present: `text` = mouse glyph + percent, `percentage` set;
  `class` is `warning` at/below `low_battery_threshold`, else `connected`.
- Wired (no battery): `text` = glyph + `Wired`, no `percentage` key.
- Disconnected: `{"text":"","class":"offline"}` (no other keys).
- `tooltip`: device name, then `"<dpi> DPI · <hz> Hz"` when known, then
  `"Profile: <game>"` when a game profile is active.

The installed `openmouse` binary also accepts `status [--waybar] [--watch]`
against the legacy socket, for existing bar configs.

## UI overview

Launch: `openmouse` (installed name) or `cargo run -p openmouse-ui`. With no
daemon running it auto-spawns `openmoused` next to the UI binary, then keeps a
reconnecting RPC bridge (capped backoff 500 ms → 5 s, re-subscribes and
re-fetches state after a daemon restart). If no daemon is reachable the UI
falls back to an embedded worker; under `OPENMOUSE_MOCK` it always embeds.

Navigation (sidebar; keys `1`–`4`):

| View | Key | Contents |
|---|---|---|
| Devices | `1` | Device tiles + workspace: telemetry toolbar, game-override banner, device tabs, control grid. DPI edits happen in the stage-curve editor (log-scale curve, draggable stage nodes, active-stage strip). Button maps use the vector mouse map with clickable zones; dangerous remaps go through the confirmation gate. |
| Profiles | `2` | Capture a profile from the selected device, list profiles with auto-apply switches and lock toggles, delete (disabled while locked). |
| Settings | `3` | Appearance & Omarchy (opacity/blur/vibrancy, theme sync, density), Hardware (low-battery + battery-saver thresholds), System (autostart, apply-instantly), Updates & Diagnostics. |
| Hardware Lab | `4` | Four instruments (below). |

Hardware Lab instruments (`om/lab/*`): polling-rate oscilloscope (HID
interval waveform), switch health (click-interval histogram; <15 ms zone
flagged as bounce), USB root-hub contention radar (mouse dongle sharing a bus
with high-bandwidth devices), DPI deviation calibrator (guided 10 cm swipe).
With a real daemon these feed from `LabSample` wire telemetry; under
`OPENMOUSE_MOCK` they run on a synthetic feed labeled with a **Mock Signal**
badge. Empty buffers prompt `Move mouse to sample…` / `Click to measure…` —
the Lab never fabricates data silently.

Staged writes: with *Apply instantly* off (default), edits accumulate in a
staging bar (`dpi`, `dpi_stage.N`, `polling_rate`, toggles, experts). Apply
runs an atomic pre-flight: if any staged edit triggers a confirmation
warning, **nothing is sent** and the warning dialog appears; confirming sends
the whole batch. Failed writes return to staging. `Esc` dismisses the warning
and discards the pending confirmation (staging is kept).

Keyboard shortcuts:

| Keys | Action |
|---|---|
| `Ctrl+K` | Command palette toggle (`Esc` closes). |
| `Ctrl+R` | Rescan devices. |
| `Ctrl+I` or `Ctrl+Tab` | Inspector toggle. |
| `Esc` | Close palette, else clear pending warning. |
| `1` `2` `3` `4` | Devices / Profiles / Settings / Lab. |
| `j`/`k`, `↓`/`↑` | Cycle device selection (only when no field has focus). |

## Install & desktop integration

Build first, then run the installer from the repo root of `openmouse-v2/`:

```sh
cargo build --release
packaging/linux/install-linux.sh        # optional arg: binary dir (default ../../target/release relative to the script)
```

It installs (one sudo prompt for the udev rule; the daemon is enabled and
started as a user service — disable it any time with
`systemctl --user disable --now openmoused`):

- `openmoused`, `omctl`, and `openmouse-ui` **as `openmouse`** into `~/.local/bin/`.
- `packaging/linux/openmoused.service` → `~/.config/systemd/user/` and enables `--user` service `openmoused` (`ExecStart=%h/.local/bin/openmoused`, restart on failure). Enable manually: `systemctl --user enable --now openmoused`.
- `packaging/omarchy/openmouse.desktop` → `~/.local/share/applications/`.
- udev rule `KERNEL=="hidraw*", SUBSYSTEM=="hidraw", MODE="0660", TAG+="uaccess"` → `/etc/udev/rules.d/99-openmouse.rules` (sudo; reloads rules and retriggers hidraw devices). The rule grants access
only to the vendor IDs claimed by a driver or bundled spec — no blanket
hidraw access. Log in again or replug devices afterwards.

Omarchy/Hyprland (`packaging/omarchy/hyprland.lua`, for Omarchy 4
`~/.config/hypr/hyprland.lua`): floats app class `^openmouse$` at 920×620,
centered.

Waybar (`packaging/omarchy/waybar-snippet.jsonc`): merge `custom/openmouse`
into `modules-right` — `exec: omctl status --waybar`, `return-type: json`,
`interval: 15`, `on-click: openmouse`, `tooltip: true`.

Quickshell (`packaging/quickshell/`): copy the three QML files into your
Quickshell config. `OpenMouseService.qml` is a singleton that runs
`omctl status --watch` and exposes `connected`, `deviceName`, `batteryPct`
(-1 = unknown), `charging`, `dpi`, `pollingHz`, `activeGame`,
`lowBatteryThreshold`, `lowBattery`, plus `openApp()` which launches
`openmouse`. `OpenMouseBarPill.qml` and `OpenMouseOsd.qml` are the pill/OSD
surfaces built on it.

Uninstall: `packaging/linux/uninstall-linux.sh` (disables the user service,
removes the three binaries from `~/.local/bin`, the unit, the desktop file,
and the udev rule; user config/state is kept).

## Files & logs

- Config/state: `$XDG_CONFIG_HOME/openmouse/{settings.json,profiles.json}` (+ restore snapshots file; see ARCHITECTURE.md for exact paths and write rules).
- Logs: `$XDG_STATE_HOME/openmouse/` (log file plus rotated `.old.log`; crash dumps `crash-<millis>.txt`, newest 10 kept). Lines are redacted (home paths, device paths, serials, hex dumps) before writing.
- Sockets: `$XDG_RUNTIME_DIR/openmouse/openmouse-daemon.sock` (RPC), `$XDG_RUNTIME_DIR/openmouse/instance.sock` (legacy single-instance).

## Troubleshooting

- UI shows the embedded/mock path but no hardware: the daemon did not spawn
  or is unreachable — check `omctl list` and the daemon log file.
- Device attaches but reads fail after idle: 2.4 GHz mice sleep; move the
  mouse and retry (staging queries retry while the radio link wakes).
- Writes refused as provisional: the device spec is not hardware-verified.
  Verify with `omctl sniff`, then set `write_verified = true` in the spec, or
  override per-session with `OPENMOUSE_ALLOW_PROVISIONAL=1`.
- Wrong behavior after config edits: corrupt JSON files are quarantined to
  `<name>.bad` and defaults are used; check the config directory for `.bad`.