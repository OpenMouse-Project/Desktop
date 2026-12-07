# OpenMouse Hardware Quirks & Silicon Reference

This document captures verified live silicon facts and hardware quirks for devices supported by `openmouse-v2`.

---

## 1. `1d57:fa60` (CompX / Beken BK2425 2.4 GHz Wireless Receiver)

### USB Interfaces (4 hidraw nodes on Attack Shark R1 `bcdDevice 0114`)
- **`input0` (`usage_page 0x01, usage 0x06`):** Keyboard
- **`input1` (`usage_page 0x01, usage 0x02`):** Standard HID Mouse — used read-only by `WakeMonitor` **ONLY** while asleep for zero-CPU wake detection without interfering with kernel `evdev`/cursor.
- **`input2` (Vendor interface, 236-byte descriptor):** The **ONLY** interface opened by `InterfaceFilter::Auto` for control/telemetry. Declares exact feature lengths:
  - `0x04 = 52B` (DPI)
  - `0x05 = 13B` (Power)
  - `0x06 = 9B` (Polling)
  - `0x0B = 8B` (Version)
  - `0xA0 = 8B` (Query staging)
  - `0x23 = 262B`
  
  > [!WARNING]
  > Never pad feature reports to `.max()` (262B) — always use exact per-report-ID declared length.

- **`input3` (`usage_page 0x01, usage 0x06`):** NKRO Keyboard

---

### Receiver Model Byte (`0x03` Vendor Input Stream `[03, model, 0x40, 0x01, val]`)
- `0x10` = Attack Shark R1 (52B `0x04`, 13B `0x05`, supports full `0xA0` readback, battery reported in tenths `0..=10` -> `0..=100%`, 30 s default sleep timeout).
- `0x55` = Attack Shark X11 (56B `0x04`, 15B `0x05`, supports full `0xA0` readback, battery direct `0..=100%`).
- `0x20` = Delux M600 Pro (write-only firmware; `0xA0` readback stalls EP0 — must skip `0xA0` and report `values_verified = false`).

> [!NOTE]
> `0x03` battery/model packets arrive *after* feature traffic or mouse activity, not reliably during a pre-connect idle wait.

---

### `0xA0` Query Staging & USB EP0 STALL (`EPIPE`) Behavior
- **Protocol Length:** Byte 2 of `0xA0` request MUST be the logical protocol length (`0x38` for `0x04`, `0x0F` for `0x05`, `0x09` for `0x06`, `0x08` for `0x0B`) even when hidraw descriptor length is 52B/13B! Passing `52` (`0x34`) or `13` (`0x0D`) stalls with `EPIPE`.
- **Response Timing:** `GET_FEATURE 0xA0` sets `reply[1] == 0x01` in **30–45 ms** on live hardware when awake (poll every `15 ms` instead of sleeping `520 ms`).
- **Transport Error:** `EPIPE` (`ioctl (SFEATURE): Broken pipe`) is a **USB control STALL**, NOT a USB disconnect (`ENODEV`) — keep the FD open (`HidError::Transport`).
- **First-Write Recovery:** Deterministically on `1d57:fa60`, the first `SET_FEATURE 0xA0` immediately after a `GET_FEATURE` returns an instant (`< 50 ms`) EP0 `EPIPE` STALL and succeeds `80 ms` later. Allow at most **one** `80 ms` fast STALL recovery per query, while strictly enforcing **`>= 1000 ms` between every two accepted `SET_FEATURE` wire writes** (writes `< ~400–500 ms` apart can lock up the 2.4 GHz dongle until USB replug!).

---

### `0x04` DPI Report Preservation
- Hidraw read returns length byte `0x3A` (`0x38 + 2`). When building `0x04` writes, preserve unknown base bytes `25..50` verbatim and recalculate big-endian checksum over `buf[3..50]` into `buf[50..52]`.

---

## 2. Other Host Devices Observed
- **`3434:d030` (Keychron Link):** Matched by `GenericMouseDriver` (`requires_hid_open() == false`) — never open its hidraw FD.
- **`1d6b:a4a7` (root-only hidraw):** Surfaces `HidError::PermissionDenied`, never panics or retries in a tight loop.
- **FIDO / WebAuthn (`usage_page 0xF1D0`):** Excluded across ALL Top-Level Collections in `openmouse-hid`.

---

## 3. Quick Live Diagnostic Commands
- **Inspect `/sys/class/hidraw` descriptors:**
  ```bash
  for d in /sys/class/hidraw/hidraw*; do echo "=== $(basename $d) ==="; cat "$d/device/uevent"; done
  ```
- **Open `openmoused` hidraw FDs:**
  ```bash
  ls -l /proc/$(pgrep -x openmoused)/fd | grep hidraw
  ```
- **Check daemon status / DPI:**
  ```bash
  omctl status
  omctl dpi
  ```
- **Run live hardware gates:**
  ```bash
  just gate-live
  just gate-live-awake
  ```
