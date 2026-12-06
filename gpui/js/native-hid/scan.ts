// Two separate operations, deliberately kept apart:
//
// - `listCandidateInterfaces()` only enumerates HID interfaces (a plain
//   hidapi device-list refresh) - it never opens anything, so it's safe to
//   call freely and never risks the mouse-freeze bug a previous version of
//   this file had from opening devices during a blind auto-scan.
// - `connectToInterface()` actually opens ONE specific interface the user
//   picked and tries each of its candidate driver classes in turn - mirrors
//   `probe()`/`main()` in OpenMouse-Bridge's `native-hid/src/apply.mjs`,
//   minus the Node subprocess: this runs directly in the Tauri webview
//   against `TauriHidDevice`.
//
// `isSupported()` gating is skipped deliberately (see brands.ts) - a
// candidate is accepted once its `open()` and `readStatus()` both succeed
// within their own budgets below, the same "does it actually answer" bar
// apply.mjs uses.

import type { MouseStatus } from "@openmouse/protocol/drivers/mouse-types";
import { allKnownVendorIds, candidatesForDevice, type SupportedClient } from "./brands";
import { listHidInterfaces, TauriHidDevice, type HidInterfaceInfo } from "./tauri-hid-device";
import { withHidOpenLock } from "./hid-open-lock";

// `open()` never touches the wire (see TauriHidDevice.open()/LogitechHidppClient.open())
// - it just claims the HID handle and registers a listener - so it has no
// business sharing a timeout sized for a multi-step protocol exchange.
// Kept short so a genuinely broken open() fails fast.
const OPEN_TIMEOUT_MS = 3000;

// `readStatus()` is a full protocol walk, and two independent costs stack
// inside it, confirmed live against real hardware:
//
// 1. Device-index discovery. For a known Logitech receiver,
//    `resolveDeviceIndex()` (mouse-protocol/src/drivers/logitech/hidpp.ts)
//    probes `hidppDeviceIndexCandidates()` in turn - 7 candidates (pairing
//    slots 0x01-0x06, then the direct index) - and on a non-Bolt receiver
//    each one that doesn't answer burns its own full `REQUEST_TIMEOUT_MS`
//    (6000ms), not the much shorter `BOLT_INDEX_PROBE_TIMEOUT_MS` (800ms)
//    Bolt gets. A receiver whose paired mouse sits on a late slot - or is
//    simply out of range - can legitimately need 7 * 6000ms = 42000ms
//    before `resolveDeviceIndex()` gives up. (A direct wired connection
//    only has 2 candidates, so this cost is small there.)
// 2. The feature walk itself, once resolved. `readStatus()` reads name,
//    firmware, battery, DPI, DPI capabilities, report rate, onboard
//    profiles, analog buttons, haptics, friendly name, hosts, wheel state,
//    mode status - 20-30+ separate request/response round trips on a
//    feature-rich mouse (a PRO X Superlight, live-tested here). Each one
//    still pays the same-vendor-id multi-split fallback in `try_each`
//    (src-tauri/src/hid.rs) before landing on the split that actually
//    answers.
//
// 8000ms, then 45000ms sharing this timeout with `open()` were both tried
// first and both cut `readStatus()` off mid-walk on real hardware: a
// Lightspeed receiver (needs #1's full budget) and a wired PRO X
// Superlight (needs #2's - confirmed making real progress, resolving the
// device name and reading DPI/report-rate data, but still not finished at
// 45000ms). Sized generously enough to cover both costs landing in the same
// connect attempt, not tuned to either one alone.
const READ_STATUS_TIMEOUT_MS = 120000;

// The Attack Shark X11 family's DPI units: the 2.4 GHz receiver (0xfa60, model
// id 0x55 behind it) and the wired form (0xfa55) - exactly the product ids the
// protocol driver's `x11DpiSupported` admits. The family's third pid, 0xfa61
// (R1), drives a different DPI table and stays out of the X11 DPI path.
const ATTACK_SHARK_VENDOR_ID = 0x1d57;
const X11_DPI_PRODUCT_IDS = new Set([0xfa55, 0xfa60]);

/**
 * Whether this candidate is the driver's `1d57-x11` family - the one family
 * whose `readStatus` accepts the configuration flag below. The driver
 * classifies the family itself from the report descriptor (`detectFamily` in
 * the protocol's attackshark driver), so its own verdict wins when it exposes
 * one; the constructor name (preserved by js/build.mjs's `keepNames`) is the
 * fallback for a build that renames the field. Vendor/product alone are not
 * enough: the same receiver pid can be a GearHub (`25a7`) or R1 (`1d57`) unit,
 * and those must never be handed the X11 pass.
 */
function readsX11Configuration(info: HidInterfaceInfo, client: SupportedClient): boolean {
  if (info.vendorId !== ATTACK_SHARK_VENDOR_ID || !X11_DPI_PRODUCT_IDS.has(info.productId)) {
    return false;
  }
  const family = (client as unknown as { family?: unknown }).family;
  if (typeof family === "string") return family === "1d57-x11";
  return client.constructor.name === "AttackSharkHidClient";
}

export interface CandidateInterface {
  info: HidInterfaceInfo;
  /** Brand(s) whose driver(s) might answer on this interface. */
  brands: string[];
}

export interface ConnectedDevice {
  /** The interface this snapshot came from - `HidInterfaceInfo.key` (stable `vendorId:productId`). */
  key: string;
  brand: string;
  status: MouseStatus;
  /**
   * `driver` of the class that actually answered, so
   * capability questions - the sleep / low-power / debounce option lists only
   * the driver class knows - can be put to the class whose validation this
   * exact device obeys. Razer alone registers five candidate classes for one
   * vendor id and its Viper V4 Pro overrides the generic sleep list with a
   * subset, so asking the wrong class offers values the mouse rejects.
   */
  driver: string;
}

function withTimeout<T>(promise: Promise<T>, ms: number, label: string): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`${label} timed out after ${ms}ms`)), ms);
    promise.then(
      (value) => { clearTimeout(timer); resolve(value); },
      (error) => { clearTimeout(timer); reject(error); },
    );
  });
}

let lastUnmatchedSignature: string | null = null;

/**
 * Every currently-connected HID interface that at least one known brand's
 * driver might answer on. Read-only - nothing here opens a device.
 */
export async function listCandidateInterfaces(): Promise<CandidateInterface[]> {
  const interfaces = await listHidInterfaces(allKnownVendorIds());
  const matched: CandidateInterface[] = [];
  const unmatched: string[] = [];
  for (const info of interfaces) {
    const brands = [...new Set(candidatesForDevice(info).map((candidate) => candidate.brand))];
    if (brands.length > 0) {
      matched.push({ info, brands });
    } else {
      const pages = (info.collections ?? [])
        .map((c) => `0x${c.usagePage.toString(16)}:0x${c.usage.toString(16)}`)
        .join(",");
      unmatched.push(
        `${info.key} ${info.productString || "(no name)"} [${pages || "no collections"}]`,
      );
    }
  }
  unmatched.sort();
  const signature = unmatched.join("; ");
  if (signature !== lastUnmatchedSignature) {
    lastUnmatchedSignature = signature;
    if (unmatched.length > 0) {
      console.warn(`[device] unmatched known-vendor interfaces: ${signature}`);
    }
  }
  return matched;
}

/**
 * Opens one specific interface (as picked from `listCandidateInterfaces()`),
 * tries each of its candidate driver classes in turn until one answers, and
 * closes it again immediately after reading its status once - this never
 * stays open in the background. Reproduced on real hardware: leaving a
 * device open with a continuously-running background reader (needed for
 * request/response protocols that reply via input reports, not feature
 * reports) froze the device's own input for as long as the connection
 * stayed open, on more than one brand/collection - not tied to a specific
 * usage page after all. Read once, release immediately, and re-open only
 * for an explicit user action (a manual refresh, or eventually a write)
 * until that's understood well enough to hold a connection open safely.
 * Throws with the attempted candidates' errors when none answer.
 */
export async function connectToInterface(info: HidInterfaceInfo): Promise<ConnectedDevice> {
  return withHidOpenLock(info.key, () => connectToInterfaceLocked(info));
}

/**
 * The status read for one opened candidate.
 *
 * Attack Shark X11 units (see `readsX11Configuration`) keep their DPI table
 * behind a separate configuration pass that `readStatus()` only runs when
 * asked - without it a confirmed X11 reports DPI 0 and no stages, which is
 * what hid the Sensitivity card and DPI Stages section entirely. The pass is
 * asked for here, once, and awaited before the status is published, so the
 * returned status is the loaded one. Inside the driver the pass is gated on
 * the receiver having named the mouse (model id 0x55) - it waits for that
 * packet itself before deciding - so other mice behind the same receiver pid
 * (X3, M600 Pro, ...) return their ordinary status and never pay the pass's
 * spaced receiver queries. No other family is asked: every other driver's
 * `readStatus` ignores the flag, and the receiver scan gap it costs must
 * never land on an unrelated device.
 *
 * A failed pass must not lose the device, and must never surface as a DPI of
 * zero with editable controls: `writeX11Dpi` rewrites the whole table, so
 * stages built on factory defaults would overwrite the mouse's real ones.
 * The driver already suppresses DPI/stages until its table is read back, so
 * on failure this falls back to the plain read (assembly only - the flag-off
 * read runs no configuration queries for this family, so there is no second
 * pass and no duplicate reads). The status note then matches what came back:
 * verified stages (DPI read before a later block failed) stay shown with an
 * incomplete-configuration note, unconfirmed stages are called out as
 * defaults, and otherwise DPI editing stays hidden and the note says why.
 */
async function readInitialStatus(
  info: HidInterfaceInfo,
  client: SupportedClient,
  name: string,
): Promise<MouseStatus> {
  if (!readsX11Configuration(info, client)) {
    return withTimeout(client.readStatus(), READ_STATUS_TIMEOUT_MS, `${name}.readStatus()`);
  }
  try {
    return await withTimeout(
      client.readStatus(true),
      READ_STATUS_TIMEOUT_MS,
      `${name}.readStatus(true)`,
    );
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    console.warn(
      `[device] ${info.key} (${name}) X11 configuration read-back failed: ${message} - continuing with the plain status read`,
    );
    let status: MouseStatus;
    try {
      status = await withTimeout(client.readStatus(), READ_STATUS_TIMEOUT_MS, `${name}.readStatus()`);
    } catch (fallbackError) {
      const fallbackMessage = fallbackError instanceof Error ? fallbackError.message : String(fallbackError);
      throw new Error(`${message}; status read without the X11 configuration pass also failed: ${fallbackMessage}`);
    }
    // The pass reads DPI first, so a failure in a later block can still leave
    // verified stages in the fallback status. The note must match what the
    // controls show: only claim DPI editing is unavailable when no stages
    // came back, and only call shown stages a read-back when the driver's
    // confirmed-X11 flag (`x11ConfigurationAvailable`) backed them - without
    // it the driver presents its factory table instead.
    const hasStages = Array.isArray(status.dpiStages) && status.dpiStages.length > 0;
    const verifiedStages = hasStages && status.ui?.x11ConfigurationAvailable === true;
    const note = verifiedStages
      ? "The mouse's full configuration could not be read. Wake it and refresh to load the remaining settings; " +
        "the DPI stages shown were read back from the mouse."
      : hasStages
        ? "The mouse's full configuration could not be read. Wake it and refresh to load the remaining settings; " +
          "the DPI values shown are defaults, not settings read back from the mouse."
        : "DPI settings could not be read from the mouse. Wake it and refresh to load its DPI stages; " +
          "DPI editing stays unavailable until they are read back.";
    const existing = status.ui?.statusNote;
    status.ui = { ...status.ui, statusNote: existing ? `${existing} ${note}` : note };
    return status;
  }
}

async function connectToInterfaceLocked(info: HidInterfaceInfo): Promise<ConnectedDevice> {
  const attempts: string[] = [];
  const candidates = candidatesForDevice(info);
  if (candidates.length === 0) {
    throw new Error("No driver claims this interface.");
  }
  for (const candidate of candidates) {
    const device = new TauriHidDevice(info, candidate.preferredCollection);
    const client = candidate.create(device);
    if (!client) continue;
    const name = client.constructor.name || candidate.brand;
    try {
      await withTimeout(client.open(), OPEN_TIMEOUT_MS, `${name}.open()`);
      const status = await readInitialStatus(info, client, name);
      await client.close().catch(() => undefined);
      return { key: info.key, brand: candidate.brand, status, driver: name };
    } catch (error) {
      await client.close().catch(() => undefined);
      const message = error instanceof Error ? error.message : String(error);
      attempts.push(`${name}: ${message}`);
    }
  }
  throw new Error(`No driver answered on this interface. Tried:\n  ${attempts.join("\n  ")}`);
}
