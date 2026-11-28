# OpenMouse Desktop

A native desktop app for configuring gaming mice, with keyboard support
planned. It is built with [GPUI](https://www.gpui.rs/) and talks to mice through
the drivers in
[`@openmouse/protocol`](https://github.com/OpenMouse-Project/mouse-protocol),
which run inside an embedded QuickJS runtime on top of a native HID layer.
Keyboard drivers will come from
[`@openmouse/keyboard-protocol`](https://github.com/OpenMouse-Project/keyboard-protocol).

## Checklist

The goal is to support every device in the mouse and keyboard protocols with
its controls, and to let the app update itself.

### Mice

`@openmouse/protocol` 0.62.0 has 109 driver entries. The app picks them up
automatically, but each control has to be wired in by hand.

- [x] Edit DPI stages (value, X and Y, count, colour, active stage) on the 48
  drivers that can write them; six write-only SteelSeries drivers stay read-only
- [x] Wire up the settings that need no editor of their own: 32 of 618 driver
  setting methods have no control
- [ ] The 32 left over:
  - [ ] Macro and key editors (ATK, Ajazz, K'snake, LEOBOG,
    WALLHACK, Xiaomi)
  - [ ] Names and profile contents (Logitech, Finalmouse)
  - [ ] SteelSeries button and wheel maps, which need the app to keep the whole
    map, because the mouse cannot report it
  - [ ] Logitech bunny hop and SteelSeries proximity, which need a way to tell
    whether a mouse supports them
  - Twelve are internal or duplicates of controls that exist
- [x] Live magnetic button travel, Keychron Nape key and dial remapping, and
  factory or button resets where a driver has them
- [ ] Enable Wooting mice, which are hidden in `gpui/js/native-hid/brands.ts`
- [ ] Check each brand on real hardware or a mock, and track which are verified

### Keyboards

Keyboards come from `@openmouse/keyboard-protocol` 1.8.0. Each shows what it
reports about itself. Wuque Studio boards can also change polling rate, per-key
actuation and rapid trigger sensitivity, key assignments and lighting (checked on
a BABAO60 HE).

- [x] Detect keyboards using its driver registry
- [x] Detect VIA boards (not yet tried on one)
- [x] Add keyboard cards and pages to the UI
- [ ] Build shared controls, as each driver allows:
  - [x] Actuation, rapid trigger sensitivity, key remapping, layers and
    lighting (Wuque Studio)
  - [ ] Switching rapid trigger on and off, which needs the Wuque mode values
  - [ ] Profiles, macros and advanced keys
  - [ ] The same for other brands, including VIA remapping (needs each board's
    definition file)
- [ ] Support each driver:
  - [ ] Wooting
  - [ ] Razer
  - [ ] Logitech
  - [ ] SteelSeries
  - [ ] Keychron
  - [ ] ATK
  - [ ] MCHOSE
  - [ ] Glorious
  - [ ] Arbiter Studio
  - [ ] Wuque Studio
  - [ ] Kochi
  - [ ] VIA
- [x] Add keyboard mocks and tests

### Desktop app updates

The app already checks for a new version at startup and every 6 hours, has a
manual check button and a notification, and a Windows release workflow publishes
the installer with its SHA-256.

- [ ] Publish a first release, so the check has something to find
- [ ] Download the installer inside the app, with progress
- [ ] Verify its SHA-256 before running it
- [ ] Close the app, install and relaunch (confirm the installer copes with a
  running app)
- [ ] Handle failed or interrupted updates
- [ ] Code-sign the Windows build; a checksum from the same release does not
  prove who published it
- [ ] Add macOS to releases, with signing and notarization (the DMG is only
  ad-hoc signed)
- [x] Fix "View release" on macOS, which launches Windows `cmd`
- [ ] Add an automatic updates setting

### Logging and crash reporting

- [x] Write log files with a size limit, including device connections, failed
  reads and writes, and update checks
- [x] Capture errors from the embedded JavaScript drivers
- [x] Add a panic handler that saves a crash report with the app version, OS and
  backtrace
- [x] Offer to show or export the report on the next launch; send nothing
  without the user's consent
- [x] Add an "Open logs folder" button
- [x] Keep serial numbers and personal file paths out of logs and reports
- [ ] Keep function names in release backtraces (release builds strip symbols)

### Safe device writes

- [x] Show an error when a write fails or is unsupported
- [x] Re-read the setting after a write, so the UI shows what the device has
- [x] Ask for confirmation before resets and other risky changes
- [ ] Check writes and read-backs on real hardware, brand by brand

### Report my device

- [ ] Add a "Report my device" button for hardware we do not own
- [ ] Export the vendor and product IDs, HID descriptors and app version,
  without serial numbers
- [ ] Show the report to the user before anything is shared

### Linux

- [ ] Build and run the app on Linux
- [ ] Get HID access without root, with udev rules
- [ ] Check the platform features: tray, autostart, overlay, wallpaper theme,
  game detection and opening links
- [ ] Add a Linux build workflow
- [ ] Package it and include it in releases and app updates

## Layout

- `gpui/` — the app. `gpui/js/` is the TypeScript bundled into the app
  (control layouts, device scanning, game profiles); `gpui/installer/` builds
  the Windows installer.
- `crates/openmouse-hid` — native HID transport. `crates/openmouse-presence` —
  Discord Rich Presence.
- `public/` — `games.json` (served from the CDN) and device artwork.

## Building

Needs Rust, Node.js and the repo's npm dependencies.

```sh
npm ci                 # esbuild + the protocol drivers (used by gpui/build.rs)
cd gpui
cargo run              # debug build
cargo test
cargo build --release
```

Memory and CPU figures from `cargo run` are not representative: the debug
profile keeps roughly three times the resident memory of an optimized build.
For profiling, build the CI profile and run that binary:

```sh
cargo build --profile ci
./target/ci/openmouse-gpui
```

`OPENMOUSE_MOCK=slx` (or `ulx`, `x3`, comma separated; a trailing `!` hides
real devices) lists fake devices for looking at their UI without hardware.

Releases are cut by pushing a `v*.*.*` tag; see `.github/workflows/release.yml`.
