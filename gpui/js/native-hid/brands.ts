// Which drivers can drive a device, and which collection they talk on, come
// from `@openmouse/protocol` itself - its `DEVICE_DRIVERS` registry
// (brand, supports, create, score) and its `SUPPORTED_HID_FILTERS`.
//
// This file used to carry a hand-maintained copy of all of that: 35 driver
// imports, brand names, candidate order, product-id exclusions, and a guessed
// Razer control collection. It had to, because the registry matches devices
// with `isSupported(device)`, which reads `device.collections` - and the Tauri
// transport could not supply collections (see tauri-hid-device.ts's own docs
// saying so). That gap is closed: src-tauri/src/hid_descriptor.rs parses each
// interface's report descriptor and the collections reach the device object, so
// the library's registry is authoritative here. A brand or protocol added
// upstream now arrives in this app with no change at all.

import { DEVICE_DRIVERS as KEYBOARD_DRIVERS } from "@openmouse/keyboard-protocol/drivers/registry";
import { LOGITECH_RECEIVER_PRODUCTS } from "@openmouse/keyboard-protocol/logitech";
import { DEVICE_DRIVERS } from "@openmouse/protocol/drivers/registry";
import { SUPPORTED_HID_FILTERS, VENDOR_ID } from "@openmouse/protocol/drivers/vendors";
import { RAZER_PRODUCTS } from "@openmouse/protocol/razer-devices";
import { BITMOUSE_PRODUCTS, BITMOUSE_USAGE, BITMOUSE_USAGE_PAGE } from "@openmouse/protocol/bitmouse";
import type { MouseStatus } from "@openmouse/protocol/drivers/mouse-types";
import { TauriHidDevice, type HidInterfaceInfo } from "./tauri-hid-device";

/** The shared shape the library's driver classes implement. */
export interface SupportedClient {
  open(onReport?: (report: unknown) => void): Promise<void>;
  close(): Promise<void>;
  /** Only the Attack Shark X11 driver reads the flag; others ignore it. */
  readStatus(readX11Configuration?: boolean): Promise<MouseStatus>;
}

export interface BrandedCandidate {
  /** The brand the registry attributes this driver to. */
  brand: string;
  /** Builds the driver for a device - the registry's own `create`. */
  create: (device: HIDDevice) => SupportedClient | null;
  /** The registry's confidence that this driver fits, highest wins. */
  score: (device: HIDDevice) => number;
  /** Whether this driver claims the device: reads `device.collections`. */
  supports: (device: HIDDevice) => boolean;
  /** The collection the library declares for this device, if it declares one. */
  preferredCollection?: { usagePage: number; usage: number };
}

/**
 * Brands the library has a driver for that this app does not offer yet. Their
 * devices are not listed and no driver is tried on them. Remove a name here to
 * bring the brand back.
 */
const HIDDEN_BRANDS = new Set(["Wooting"]);

/** Every vendor id the protocol library knows about, for a single HID scan. */
export function allKnownVendorIds(): number[] {
  return [
    ...new Set(
      SUPPORTED_HID_FILTERS.flatMap((filter) => (filter.vendorId === undefined ? [] : [filter.vendorId])),
    ),
  ];
}

/**
 * The collection a device's driver talks on, when the library declares one.
 *
 * A request *filter* that names a usage is exactly that declaration - the
 * library narrows those devices because it knows which collection the driver
 * uses (Logitech's HID++ interfaces on usage page 0xFF00, the Razer Viper V3's
 * Generic Desktop Mouse collection, and so on). A filter with no usage says the
 * opposite: "which interface carries the control channel has not been
 * established, offer each one and let the driver reject what cannot answer" -
 * and the transport does exactly that, fanned over every interface.
 *
 * Do not broaden this to the vendor's *other* entries. It looks tempting (seven
 * Razer filters name 0x01/0x02, and a DeathAdder V3 HyperSpeed's own filter is
 * bare), but MEASURED on that hardware: the interface which answers Razer's
 * commands is the composite one, not the single-collection Generic Desktop
 * Mouse interface those filters name - a request written to the latter came
 * back as a stale queued report and never as an answer. Ranking it first would
 * cost the connection that works.
 */
function preferredCollectionFor(
  vendorId: number,
  productId: number,
): { usagePage: number; usage: number } | undefined {
  const exact = SUPPORTED_HID_FILTERS.find(
    (filter) => filter.vendorId === vendorId && filter.productId === productId,
  );
  const brandWide = SUPPORTED_HID_FILTERS.find(
    (filter) => filter.vendorId === vendorId && filter.productId === undefined,
  );
  for (const filter of [exact, brandWide]) {
    if (filter?.usagePage !== undefined && filter.usage !== undefined) {
      return { usagePage: filter.usagePage, usage: filter.usage };
    }
  }
  return undefined;
}

/**
 * Every driver the library offers, in registry order, with the collection
 * preference its filters declare for this device. Callers keep the drivers that
 * `supports(device)` claims and order them by `score(device)` - the same
 * decision the library makes in a browser, which is why no brand list lives
 * here any more.
 *
 * `create` is cast through `unknown`: a few driver classes (LogitechHidppClient,
 * for one) mark `open()` private in their own `.d.ts` since nothing inside
 * mouse-protocol calls it externally, but every class does implement it -
 * OpenMouse-Bridge's `native-hid/src/hid-device-adapter.mjs` already calls it
 * this way at runtime, from plain JS where compile-time privacy does not exist.
 * The cast tells TS to trust that, once, here.
 */
export function candidatesForVendorId(vendorId: number, productId: number): BrandedCandidate[] {
  const preferredCollection = preferredCollectionFor(vendorId, productId);
  return DEVICE_DRIVERS.filter((driver) => !HIDDEN_BRANDS.has(driver.brand)).map((driver) => ({
    brand: driver.brand,
    create: driver.create as unknown as (device: HIDDevice) => SupportedClient | null,
    score: driver.score,
    supports: driver.supports,
    preferredCollection,
  }));
}

function matches(driver: Pick<BrandedCandidate, "supports">, device: HIDDevice): boolean {
  try {
    return driver.supports(device);
  } catch {
    return false;
  }
}

function isKeyboard(device: HIDDevice): boolean {
  const sharedReceiver = device.vendorId === VENDOR_ID.logitech && LOGITECH_RECEIVER_PRODUCTS.has(device.productId);
  return !sharedReceiver && KEYBOARD_DRIVERS.some((driver) => driver.brand !== "VIA" && matches(driver, device));
}

/**
 * The drivers to try for one interface, best first.
 *
 * The library decides: `supports(device)` - which reads `device.collections` -
 * then `score(device)`. Where nothing claims the device, eligibility falls back
 * to the *vendor*, because on this host the collections are not always
 * available (hidapi cannot read a report descriptor on macOS, see
 * hid_descriptor.rs) and every one of those predicates needs them. The vendor
 * gate is derived from the library on both sides - `VENDOR_ID`'s keys matched
 * against the registry's brand names, normalised, since the library spells them
 * "Endgame Gear" there and `endgameGear` here.
 *
 * Trying every driver instead is not a safe fallback: CONFIRMED against real
 * hardware, where the Logitech stopped answering after all forty drivers had
 * been given a turn opening it.
 */
export function candidatesForDevice(info: HidInterfaceInfo): BrandedCandidate[] {
  const all = candidatesForVendorId(info.vendorId, info.productId);
  // A driver whose predicate throws is one that cannot drive this device.
  const probe = new TauriHidDevice(info, all[0]?.preferredCollection);
  if (isKeyboard(probe)) return [];
  // WebHID exposes each USB HID interface as its own HIDDevice, whereas
  // openmouse-hid merges every interface of a (vendorId, productId) into one
  // HidInterface. Drivers that expect a single-collection interface (such as
  // RazerViperV4ProHidClient's `device.collections.length === 1`) fail against
  // the merged view, so also test each collection individually - matching what
  // a browser hands `isSupported()`.
  const singleProbes =
    info.collections && info.collections.length > 1
      ? info.collections.map(
          (collection) =>
            new TauriHidDevice({ ...info, collections: [collection] }, all[0]?.preferredCollection),
        )
      : [];
  const probes = [probe, ...singleProbes];
  const claimed = all.filter((candidate) => probes.some((target) => matches(candidate, target)));
  // ATK's BITMOUSE driver is the one `isSupported` in the protocol that also
  // requires the collection to *list* output report 8 (a browser always
  // does). The Rust side merges collections from per-interface descriptors
  // and, for an interface whose descriptor could not be read, contributes
  // only its `(usage_page, usage)` - so a BITMOUSE mouse can arrive with
  // the ff05 collection present but no report ids, claim nothing, and be
  // dropped below as unknown (the A9 Plus 2.0+ on Windows). The pid list
  // comes from ATK HUB and the driver verifies the paired mouse's identity
  // before reporting or writing through a receiver, so pid + ff05
  // collection is specific enough to offer the driver; its own reads then
  // decide whether it answers.
  const bitmouse = bitmouseFallback(info, all, probe);
  const razerNative = razerNativeOnlyFallback(info, all, probe);
  const withBitmouse = bitmouse && !claimed.includes(bitmouse) ? [...claimed, bitmouse] : claimed;
  const offered = razerNative && !withBitmouse.includes(razerNative) ? [...withBitmouse, razerNative] : withBitmouse;
  // The vendor fallback only exists for hosts that cannot read report
  // descriptors. Where collections are known, a device no driver claims is not
  // in the protocol and must not be offered (it showed up as "Unknown device").
  const eligible = offered.length > 0
    ? offered
    : info.collections && info.collections.length > 0
      ? []
      : all.filter((candidate) => brandServesVendor(candidate.brand, info.vendorId));
  const bestScore = (candidate: BrandedCandidate): number => {
    const matched = probes.filter((target) => matches(candidate, target));
    const targets = matched.length > 0 ? matched : [probe];
    return Math.max(
      ...targets.map((target) => {
        try {
          return candidate.score(target);
        } catch {
          return 0;
        }
      }),
    );
  };
  const scored = eligible.map((candidate) => ({ candidate, score: bestScore(candidate) }));
  scored.sort((a, b) => b.score - a.score);
  return scored.map((entry) => entry.candidate);
}

/**
 * The ATK BITMOUSE candidate for a known BITMOUSE pid carrying the ff05
 * configuration collection, or null when this device is not one. Identified
 * by the client its `create` builds, the same constructor-name check
 * `scan.ts` already uses for the Attack Shark X11.
 */
function bitmouseFallback(
  info: HidInterfaceInfo,
  all: BrandedCandidate[],
  probe: TauriHidDevice,
): BrandedCandidate | null {
  if (info.vendorId !== VENDOR_ID.atk || !BITMOUSE_PRODUCTS.has(info.productId)) return null;
  const hasConfigCollection = (collections: readonly HIDCollectionInfo[]): boolean =>
    collections.some(
      (collection) =>
        (collection.usagePage === BITMOUSE_USAGE_PAGE && collection.usage === BITMOUSE_USAGE)
        || (collection.children && hasConfigCollection(collection.children)),
    );
  if (!info.collections || !hasConfigCollection(info.collections)) return null;
  return (
    all.find((candidate) => {
      try {
        return candidate.create(probe)?.constructor.name === "AtkBitmouseHidClient";
      } catch {
        return false;
      }
    }) ?? null
  );
}

/**
 * Razer products the library flags `nativeOnly`: their control collection is
 * stripped by Chrome, so they never appear in SUPPORTED_HID_FILTERS and no
 * WebHID driver may claim them. This host talks hidapi natively, where the
 * collection is reachable — verified on hardware with a Viper Ultimate
 * (`1532:007b`, status read returning battery, DPI, polling rate and firmware
 * over the Generic Desktop Mouse interface). Offer the generic Razer driver
 * for those PIDs' mouse-collection interfaces so native hosts are not blind
 * to devices the library already knows how to drive.
 */
const RAZER_NATIVE_ONLY_PRODUCTS = new Set(
  [...RAZER_PRODUCTS.entries()]
    .filter(([, product]) => product.nativeOnly)
    .map(([productId]) => productId),
);

function razerNativeOnlyFallback(
  info: HidInterfaceInfo,
  all: BrandedCandidate[],
  probe: TauriHidDevice,
): BrandedCandidate | null {
  if (info.vendorId !== VENDOR_ID.razer || !RAZER_NATIVE_ONLY_PRODUCTS.has(info.productId)) return null;
  const hasMouseCollection = info.collections?.some(
    (collection) => collection.usagePage === 0x01 && collection.usage === 0x02,
  );
  if (!hasMouseCollection) return null;
  return (
    all.find((candidate) => {
      try {
        return candidate.create(probe)?.constructor.name === "RazerHidClient";
      } catch {
        return false;
      }
    }) ?? null
  );
}

/** Registry brand name → the vendor ids `VENDOR_ID` lists for that brand. */
function brandServesVendor(brand: string, vendorId: number): boolean {
  const normalise = (value: string) => value.toLowerCase().replace(/[^a-z0-9]/g, "");
  return Object.entries(VENDOR_ID).some(
    ([key, id]) => normalise(key) === normalise(brand) && id === vendorId,
  );
}

/**
 * Drivers that attach model-specific setters during `readStatus()` and retain
 * write-only shadow state (DPI table, button map, lighting) across calls.
 * Keep the JS instance per interface while still opening/closing its HID
 * transport around every read or write.
 */
const RETAINED_DRIVER_NAMES = new Set(["KmartHidClient"]);
const retainedClients = new Map<string, { interfaceKey: string; connectionToken: string; client: SupportedClient }>();

export function createCandidateClient(
  info: HidInterfaceInfo,
  candidate: BrandedCandidate,
): SupportedClient | null {
  const cacheKey = `${info.key}::${candidate.brand}`;
  const token = info.connectionToken ?? "";
  const existing = retainedClients.get(cacheKey);
  if (existing && existing.connectionToken === token) return existing.client;
  if (existing) retainedClients.delete(cacheKey);
  const device = new TauriHidDevice(info, candidate.preferredCollection);
  const client = candidate.create(device);
  // Only narrow input for drivers whose report formats we know. In particular
  // other clients on the same physical receiver keep their own subscriptions.
  if (client && candidate.brand === "Logitech" && "onDpiStageChange" in client) device.inputProtocol = "hidpp";
  if (client && candidate.brand === "Razer" && "onDpiChange" in client) device.inputProtocol = "razer-dpi";
  if (client && RETAINED_DRIVER_NAMES.has(client.constructor.name)) {
    retainedClients.set(cacheKey, { interfaceKey: info.key, connectionToken: token, client });
  }
  return client;
}

export function displayBrand(info: HidInterfaceInfo, candidate: BrandedCandidate): string {
  try {
    const client = candidate.create(new TauriHidDevice(info, candidate.preferredCollection));
    return (client as { deviceBrand?: () => string } | null)?.deviceBrand?.() || candidate.brand;
  } catch {
    return candidate.brand;
  }
}

/** Drop all retained driver instances for an interface (on disconnect / transport loss). */
export function dropRetainedClients(interfaceKey: string): void {
  for (const [cacheKey, entry] of retainedClients) {
    if (entry.interfaceKey === interfaceKey) retainedClients.delete(cacheKey);
  }
}

/** Evict retained driver instances whose physical interface disappeared or changed connection token. */
export function pruneRetainedClients(activeTokens: ReadonlyMap<string, string>): void {
  for (const [cacheKey, entry] of retainedClients) {
    const token = activeTokens.get(entry.interfaceKey);
    if (token === undefined || token !== entry.connectionToken) {
      retainedClients.delete(cacheKey);
    }
  }
}

/** True only when an error indicates physical disconnect / transport loss (not sleep or validation). */
export function isTransportDisconnectError(message: string): boolean {
  return /disconnect|no such device|not found|not open|gone|input\/output error|io error|device.*closed|failed to open/i.test(message);
}
