// Keyboards, found and read through `@openmouse/keyboard-protocol`. Every board
// shows what it says about itself. Brand-specific editors use the same
// native transport.
//
// A driver is only offered a board whose report collections it claims: there is
// no guessing by vendor, so nothing unknown is ever opened. Any vendor can ship
// VIA, so those are found by VIA's own collection.

import { invoke } from "@tauri-apps/api/core";
import { AULA_F99_PRO_LIGHTING_EFFECTS } from "@openmouse/keyboard-protocol/aula";
import { VIA_USAGE, VIA_USAGE_PAGE } from "@openmouse/keyboard-protocol/via";
import { WUQUE_FEATURES, wuqueOp } from "./keyboard-wuque";
import { VIA_FEATURES, viaMacroOp, viaMacroPanel, viaOp, viaSections, viaWrite } from "./keyboard-via";
import { isMchoseKeyboardControl, MCHOSE_FEATURES, mchoseOp, mchoseSections, writeMchoseKeyboard } from "./keyboard-mchose";
import { attacksharkFeatures, attacksharkOp } from "./keyboard-attackshark";
import { AULA_FEATURES, aulaLightingSections, aulaOp, aulaSections, isAulaHfdClient, isAulaKeyboardControl, writeAulaKeyboard } from "./keyboard-aula";
import { IROK_FEATURES, forgetIrokConnections, irokOp, irokSections, isIrokKeyboardControl, isIrokMg68, writeIrokKeyboard } from "./keyboard-irok";
import { DEVICE_DRIVERS, type DeviceDriver } from "@openmouse/keyboard-protocol/drivers/registry";
import { SUPPORTED_HID_FILTERS } from "@openmouse/keyboard-protocol/drivers/vendors";
import { listHidInterfaces, TauriHidDevice, type HidInterfaceInfo } from "./native-hid/tauri-hid-device";
import { isHidBusyError, withHidOpenLock } from "./native-hid/hid-open-lock";
import { forgetLogitechConnections, forgetLogitechEffects, isLogitechKeyboardControl, logitechKeyboardSections, writeLogitechKeyboard } from "./keyboard-logitech";
import { isRazerKeyboardControl, razerSections, writeRazerKeyboard } from "./keyboard-razer";
import { connectTartarusV2, isTartarusControl, isTartarusControlInterface, isTartarusV2Info, writeTartarusV2 } from "./razer-tartarus";
import { forgetWootingConnections, isWootingKeyboardControl, wootingFeatures, wootingOp, wootingSections, writeWootingKeyboard } from "./keyboard-wooting";
import { forgetSteelseriesConnections, isSteelseriesKeyboardControl, steelseriesFeatures, steelseriesOp, steelseriesSections, writeSteelseriesKeyboard } from "./keyboard-steelseries";
import { KEYCHRON_FEATURES, forgetKeychronConnections, isKeychronKeyboardControl, keychronOp, keychronSections, writeKeychronKeyboard } from "./keyboard-keychron";

type KeyboardInterface = HidInterfaceInfo & { receiverKey?: string };

export interface KeyboardCandidate {
  info: KeyboardInterface;
  brands: string[];
  kind: "keyboard";
}

type Filter = { vendorId?: number; productId?: number; usagePage?: number; usage?: number };
const filters = SUPPORTED_HID_FILTERS as Filter[];

/** Longest a board may take to describe itself. */
const READ_TIMEOUT_MS = 20000;

const RATES: Record<string, number> = {
  r8khz: 8000, r4khz: 4000, r2khz: 2000, r1khz: 1000, r500hz: 500, r250hz: 250, r125hz: 125,
};

function deviceFor(info: HidInterfaceInfo): TauriHidDevice {
  // The board's own entry first; VIA's, which names no vendor, otherwise.
  const filter = filters.find(
    (f) => f.vendorId === info.vendorId && (f.productId === undefined || f.productId === info.productId),
  ) ?? filters.find((f) => f.vendorId === undefined);
  const preferred = filter?.usagePage !== undefined && filter.usage !== undefined
    ? { usagePage: filter.usagePage, usage: filter.usage }
    : undefined;
  return new TauriHidDevice(info, preferred);
}

function driverFor(info: HidInterfaceInfo): DeviceDriver | undefined {
  const device = deviceFor(info);
  return DEVICE_DRIVERS.find((driver) => {
    try {
      return driver.supports(device);
    } catch {
      return false;
    }
  });
}

/** How long a keyboard found on a shared receiver stays listed before it is asked again. */
const RECEIVER_KEYBOARD_TTL_MS = 60000;
const receiverKeyboards = new Map<string, { name: string; at: number; connectionToken?: string }>();

/**
 * Names the supported G915 keyboard paired to a receiver. Listing runs on every
 * rescan, so a recent answer is reused and a new one reads the identity only.
 */
async function sharedReceiverKeyboard(info: HidInterfaceInfo, listed: string | undefined): Promise<string | undefined> {
  const known = receiverKeyboards.get(info.key);
  if (known && known.connectionToken === info.connectionToken && Date.now() - known.at < RECEIVER_KEYBOARD_TTL_MS) return known.name;
  try {
    const name = await withKeyboard(info, async client => {
      // Drivers older than identify() can only answer with a full status read.
      const identity = typeof client.identify === "function"
        ? await client.identify()
        : await client.readStatus().then((status: any) => ({ productId: status.logitech?.productId, name: status.name }));
      // C541's validated G915 can report any of its three transport IDs.
      // C547 carries the G915 X TKL (0x40b6) and the PRO X TKL (0xb382, 0x40b0, 0xc352).
      const supported = info.productId === 0xc541
        ? [0xb354, 0x407c, 0xc33e].includes(identity?.productId)
        : [0xb382, 0x40b0, 0xc352, 0x40b6].includes(identity?.productId);
      return supported ? identity.name as string : undefined;
    });
    if (name) receiverKeyboards.set(info.key, { name, at: Date.now(), connectionToken: info.connectionToken });
    else receiverKeyboards.delete(info.key);
    return name;
  } catch (error) {
    // The mouse on the same receiver is being read. Keep what was listed.
    if (isHidBusyError(error)) return listed;
    receiverKeyboards.delete(info.key);
    return undefined;
  }
}

const isC541Receiver = (info: HidInterfaceInfo) => info.vendorId === 0x046d && info.productId === 0xc541;

/** Try C541's keyboard identity only after its mouse driver rejects an answering non-mouse. */
export async function discoverKeyboardReceiver(info: HidInterfaceInfo, error: unknown): Promise<boolean> {
  return isC541Receiver(info) && String(error).toLowerCase().includes("is not a mouse")
    && Boolean(await sharedReceiverKeyboard(info, undefined));
}

/** Lists keyboards, including the keyboard endpoint of a shared receiver. */
export async function listKeyboards(taken: Set<string>, previous: ReadonlyMap<string, { info: HidInterfaceInfo }>): Promise<KeyboardCandidate[]> {
  const via = await invoke<number[]>("hid_vendors_with_usage", { usagePage: VIA_USAGE_PAGE, usage: VIA_USAGE });
  const vendors = [...new Set([...filters.flatMap((f) => (f.vendorId === undefined ? [] : [f.vendorId])), ...via])];
  const found: KeyboardCandidate[] = [];
  const interfaces = await listHidInterfaces(vendors);
  for (const key of receiverKeyboards.keys()) {
    if (!interfaces.some(info => info.key === key)) receiverKeyboards.delete(key);
  }
  for (const info of interfaces) {
    if (taken.has(info.key)) {
      const known = receiverKeyboards.get(info.key);
      if (info.vendorId === 0x046d && (info.productId === 0xc547 ||
          (info.productId === 0xc541 && known && known.connectionToken === info.connectionToken))) {
        const key = `${info.key}/keyboard`;
        const prior = previous.get(key)?.info;
        const name = await sharedReceiverKeyboard(info, prior?.connectionToken === info.connectionToken ? prior?.productString : undefined);
        if (name) {
          found.push({ info: { ...info, key, receiverKey: info.key, productString: name },
            brands: ["Logitech"], kind: "keyboard" });
        }
      }
      continue;
    }
    if (isTartarusControlInterface(info)) {
      if (!found.some((c) => isTartarusV2Info(c.info))) {
        found.push({
          info: { ...info, productString: "Razer Tartarus V2" },
          brands: ["Razer"],
          kind: "keyboard",
        });
      }
      continue;
    }
    const driver = driverFor(info);
    if (driver) found.push({ info, brands: [driver.brand], kind: "keyboard" });
  }
  if (!found.some((c) => isTartarusV2Info(c.info))) {
    const fallback = [...interfaces].reverse().find((info) => !taken.has(info.key) && isTartarusV2Info(info));
    if (fallback) {
      found.push({
        info: { ...fallback, productString: "Razer Tartarus V2" },
        brands: ["Razer"],
        kind: "keyboard",
      });
    }
  }
  const active = new Set(found.map((candidate) => connectionScope(candidate.info)));
  forgetLogitechConnections(active);
  forgetSteelseriesConnections(active);
  forgetWootingConnections(active);
  forgetKeychronConnections(active);
  forgetIrokConnections(active);
  return found;
}

/** Opens the board, does one thing with its driver, and closes it again. */
async function withKeyboard<T>(info: KeyboardInterface, work: (client: any, brand: string) => Promise<T>): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    withHidOpenLock(info.receiverKey ?? info.key, async () => {
      const driver = driverFor(info);
      const client = driver?.create(deviceFor(info)) as any;
      if (!driver || !client) throw new Error("No keyboard driver claims this device.");
      const timer = setTimeout(() => reject(new Error("The keyboard took too long to answer.")), READ_TIMEOUT_MS);
      try {
        await client.open();
        return await work(client, driver.brand);
      } finally {
        clearTimeout(timer);
        if (!client.keepOpen) await client.close().catch(() => undefined);
      }
    }).then(resolve, reject);
  });
}

/** The current rate and the ones on offer, where this app can set them. */
async function polling(client: any): Promise<{ pollingRateHz: number | null; supportedPollingRates: number[] }> {
  if (typeof client.readReportRates !== "function" || typeof client.writeReportRate !== "function") {
    return { pollingRateHz: null, supportedPollingRates: [] };
  }
  const names: (string | null)[] = await client.readReportRates();
  const current: string | null = await client.readReportRate();
  return {
    pollingRateHz: (current && RATES[current]) || null,
    supportedPollingRates: names.flatMap((name) => (name && RATES[name]) || []).sort((a, b) => a - b),
  };
}

const SHARED = "kb.shared.";
const isSharedKeyboardControl = (action: string) => action.startsWith(`control:${SHARED}`);

function sharedRates(status: any): { pollingRateHz: number | null; supportedPollingRates: number[] } | null {
  if (!status.supportedPollingRates?.length) return null;
  return { pollingRateHz: status.pollingRateHz ?? null, supportedPollingRates: [...status.supportedPollingRates] };
}

function sharedSections(client: any, status: any) {
  const sections: { title: string; controls: any[] }[] = [];
  const count = status.profileCount ?? 0;
  if (count > 1 && typeof client.setActiveProfile === "function") {
    sections.push({ title: "Profile", controls: [{
      id: `${SHARED}profile`, label: "Active profile", kind: "choice", current: status.activeProfile ?? null,
      options: Array.from({ length: count }, (_, slot) => ({ value: slot, label: status.profileNames?.[slot] || `Profile ${slot + 1}` })),
    }] });
  }
  const lighting: any[] = [];
  if (status.brightness && typeof client.setBrightness === "function") {
    const { value, min, max } = status.brightness;
    lighting.push({ id: `${SHARED}brightness`, label: "Brightness", kind: "number", min, max, step: 1, current: value });
  }
  if (status.lightingEffects?.length && typeof client.setLightingEffect === "function") {
    lighting.push({
      id: `${SHARED}effect`, label: "Effect", kind: "choice", current: status.lightingEffect ?? null,
      options: status.lightingEffects.map(({ id, label }: { id: string; label: string }) => ({ value: id, label })),
      description: status.lightingEffect == null ? "The keyboard does not report which effect is active." : undefined,
    });
  }
  if (lighting.length) sections.push({ title: "Lighting", controls: lighting });
  return sections;
}

const connectionScope = (info: KeyboardInterface) => `${info.key}|${info.connectionToken ?? ""}`;

async function genericSections(client: any, brand: string, status: any, scope: string) {
  const extras = brand === "Razer" ? await razerSections(client, status) : brand === "Keychron" ? await keychronSections(client, status, scope)
    : brand === "SteelSeries" ? await steelseriesSections(client, status, scope)
    : brand === "Wooting" ? await wootingSections(client, status, scope) : [];
  return [...sharedSections(client, status), ...extras];
}

async function writeSharedKeyboard(client: any, action: string, value: unknown): Promise<number | void> {
  const id = action.slice(`control:${SHARED}`.length);
  if (id === "profile") {
    if (!Number.isInteger(value)) throw new RangeError("Pick a profile.");
    await client.setActiveProfile(value);
  } else if (id === "brightness") {
    if (!Number.isInteger(value)) throw new RangeError("Pick a whole-number brightness.");
    return await client.setBrightness(value);
  } else if (id === "effect") {
    if (typeof value !== "string") throw new RangeError("Pick an effect.");
    await client.setLightingEffect(value);
  } else {
    throw new Error(`Unknown keyboard control ${id}.`);
  }
}

function batteryStateLabel(status: unknown): string | undefined {
  switch (status) {
    case "charging":
    case "charging-slow":
      return "Charging";
    case "charging-nearly-full":
      return "Almost full";
    case "full":
      return "Full";
    case "discharging":
      return "Discharging";
    default:
      return undefined;
  }
}

function batterySummary(battery: any): string | null {
  if (!battery || typeof battery !== "object") return null;
  const parts: string[] = [];
  if (typeof battery.percent === "number") parts.push(`${Math.round(battery.percent)}%`);
  if (typeof battery.level === "string") parts.push(battery.level);
  if (typeof battery.status === "string") parts.push(battery.status.replace(/-/g, " "));
  if (typeof battery.voltageMv === "number") parts.push(`${(battery.voltageMv / 1000).toFixed(2)} V`);
  return parts.length ? parts.join(" · ") : null;
}

function keyboardBatteryFields(status: any): Record<string, unknown> {
  const battery = status.logitech?.battery ?? status.battery;
  if (battery && typeof battery === "object") {
    const percent = typeof battery.percent === "number" ? battery.percent : null;
    const state = batteryStateLabel(battery.status);
    if (percent != null || state) {
      return {
        ...(percent != null ? { batteryPercent: percent } : {}),
        ...(state ? { batteryState: state } : {}),
      };
    }
  }
  if (status.aula?.battery) {
    return {
      batteryPercent: status.aula.battery.percent,
      batteryState: status.aula.battery.full ? "Full" : status.aula.battery.charging ? "Charging" : "Discharging",
    };
  }
  return {};
}

// Several unrelated AULA drivers share a brand. Only the HERO reports this state.
function isAulaHero(brand: string, status: any): boolean {
  return brand === "AULA" && Boolean(status.aula);
}

function isAulaPaged(brand: string, status: any): boolean {
  return isAulaHero(brand, status) || (brand === "AULA" && Boolean(status.aulaHfd));
}

/** A board's status in the shape the app's pages read. */
export function describeKeyboard(key: string, brand: string, status: any) {
  const info = status.wuque?.device?.info;
  const facts: [string, string | null | undefined][] = [
    ["Serial number", status.serial ?? info?.sn],
    ["App version", info?.appVersion],
    ["Circuit board version", info?.pcbVersion],
    ["Layout", status.layout],
    ["Active profile", status.activeProfile == null ? null : String(Number(status.activeProfile) + 1 || status.activeProfile)],
  ];
  const logitech = status.logitech;
  if (logitech) {
    facts.push(["Battery", batterySummary(logitech.battery)]);
    facts.push(["Connection", [status.connectionType, status.connectionDetail].filter(Boolean).join(" · ")]);
    facts.push(["Firmware", logitech.firmware]);
    facts.push(["Polling rate", typeof status.pollingRateHz === "number" ? `${status.pollingRateHz} Hz` : null]);
    facts.push(["Product ID", typeof logitech.productId === "number" ? `0x${logitech.productId.toString(16).toUpperCase().padStart(4, "0")}` : null]);
    facts.push(["Receiver ID", typeof logitech.receiverProductId === "number" ? `0x${logitech.receiverProductId.toString(16).toUpperCase().padStart(4, "0")}` : null]);
    facts.push(["Unit ID", logitech.unitId]);
    facts.push(["Transport", logitech.transport?.length ? logitech.transport.join(", ") : null]);
  }
  if (status.via) {
    facts.push(["VIA protocol", String(status.via.protocolVersion)]);
    facts.push(["Layers", status.via.layerCount == null ? null : String(status.via.layerCount)]);
  }
  if (isAulaHero(brand, status)) {
    facts.push(["Model ID", status.aula.modelId]);
  }
  if (status.aulaF99Pro) {
    const { batteryPercent, custom, effect, brightness, speed } = status.aulaF99Pro;
    facts.push(["Connection", status.connectionDetail]);
    facts.push(["Battery", batterySummary({ percent: batteryPercent, status: status.batteryState })]);
    facts.push(["Lighting effect", custom ? "Custom" : AULA_F99_PRO_LIGHTING_EFFECTS[effect]]);
    facts.push(["Brightness", String(brightness)], ["Speed", String(speed)]);
  }
  const controls = facts
    .filter(([, value]) => value)
    .map(([label, value], i) => ({ id: `kb.info.${i}`, label, kind: "info", current: String(value) }));
  const version = status.firmwareVersion;
  return {
    key,
    brand,
    driver: "Keyboard",
    displayBrand: status.brand || brand,
    status: {
      ...status,
      firmware: version ? [version] : status.firmware ?? [],
      ...keyboardBatteryFields(status),
      keyboardFeatures: brand === "Wuque Studio" ? WUQUE_FEATURES : brand === "VIA" ? VIA_FEATURES : brand === "MCHOSE" ? MCHOSE_FEATURES : isAulaPaged(brand, status) ? AULA_FEATURES : isIrokMg68(status) ? IROK_FEATURES : brand === "Keychron" ? KEYCHRON_FEATURES : brand === "SteelSeries" ? steelseriesFeatures(status) : brand === "Wooting" ? wootingFeatures(status) : brand === "Attack Shark" ? attacksharkFeatures(status) : null,
    },
    controls: null,
    tabs: {
      performance: [],
      buttons: [],
      advanced: controls.length ? [{ title: "Keyboard", controls }] : [],
      lighting: null,
      macros: brand === "VIA" && (status.via?.macroCount ?? 0) > 0 ? viaMacroPanel(status.via.macroCount, status.via.protocolVersion) : null,
    },
  };
}

async function logitechSections(client: any, info: KeyboardInterface, status: any) {
  return [
    ...await logitechKeyboardSections(client, info.key, status.logitech, connectionScope(info)),
    ...await genericSections(client, "Logitech", status, connectionScope(info)),
  ];
}

export async function connectKeyboard(info: KeyboardInterface) {
  if (isTartarusV2Info(info)) {
    return connectTartarusV2(info);
  }
  return withKeyboard(info, async (client, brand) => {
    const status = await client.readStatus();
    // C541 has read-only hardware validation; settings writes need a verified
    // target before they can be offered through this receiver.
    if (isC541Receiver(info)) {
      return describeKeyboard(info.key, brand, {
        ...status, supportedPollingRates: [],
        ui: { ...status.ui, settingsReady: false, statusNote: "Keyboard detected. Settings changes through this receiver are not supported yet." },
      });
    }
    const rates = sharedRates(status) ?? await polling(client);
    const brandSections = brand === "Logitech" ? await logitechSections(client, info, status)
      : brand === "MCHOSE" ? await mchoseSections(client)
      : isAulaPaged(brand, status) ? await aulaSections(status, client)
      : isIrokMg68(status) ? await irokSections(client, connectionScope(info)) : [];
    const sections = brandSections.length || brand === "VIA" ? brandSections : await genericSections(client, brand, status, connectionScope(info));
    const tested = brand === "Logitech" ? status.logitech?.onboardMemory : brandSections.length;
    const readout = describeKeyboard(info.key, brand, {
      ...status, pollingRateHz: rates.pollingRateHz, supportedPollingRates: rates.supportedPollingRates,
      ui: tested ? { ...status.ui, settingsReady: true, statusNote: undefined }
        : brand === "VIA" || sections.length || rates.supportedPollingRates.length ? { ...status.ui, settingsReady: true }
        : status.ui,
    });
    readout.tabs.advanced.unshift(...sections);
    if (isAulaPaged(brand, status)) {
      (readout.tabs as any).keyboardLighting = aulaLightingSections(status);
    }
    if (brand === "VIA") {
      const via = await viaSections(client, info).catch(() => null);
      if (via) {
        readout.tabs.advanced.unshift(...via.advanced as any[]);
        (readout.tabs as any).keyboardLighting = via.lighting;
      }
    }
    return readout;
  }).catch((error: unknown) => {
    if (!isHidBusyError(error)) forgetLogitechEffects(connectionScope(info));
    throw error;
  });
}

export async function keyboardMacroOp(info: HidInterfaceInfo, op: string, args: any): Promise<unknown> {
  return withKeyboard(info, async (client, brand) => {
    if (brand !== "VIA") throw new Error("This keyboard has no macros the app can edit.");
    return viaMacroOp(client, op, args);
  });
}

/** Keys, actuation and lighting, where this app can change them. */
export async function keyboardOp(info: HidInterfaceInfo, op: string, args: any): Promise<unknown> {
  return withKeyboard(info, async (client, brand) => {
    if (brand === "VIA") return viaOp(client, info, op, args);
    if (brand === "Wuque Studio") return wuqueOp(client, op, args);
    if (brand === "MCHOSE") return mchoseOp(client, op, args);
    if (brand === "AULA" && (isAulaHfdClient(client) || (await client.readStatus()).aula)) return aulaOp(client, op, args, connectionScope(info));
    if (brand === "Keychron") return keychronOp(client, op, args, connectionScope(info));
    if (brand === "SteelSeries") return steelseriesOp(client, op, args, connectionScope(info));
    if (brand === "Wooting") return wootingOp(client, op, args);
    if (brand === "Attack Shark" && typeof client.writeActuationSlots === "function") {
      const status = await client.readStatus();
      return isIrokMg68(status) ? irokOp(client, connectionScope(info), op, args) : attacksharkOp(client, op, args, status);
    }
    throw new Error("This app can't change that on this keyboard yet.");
  });
}

/** Writes a keyboard setting and resolves to what the board then reports. */
export async function writeKeyboard(info: KeyboardInterface, action: string, value: unknown): Promise<unknown> {
  if (isTartarusV2Info(info) && (action === "lighting" || isTartarusControl(action))) {
    return writeTartarusV2(info, action, value);
  }
  if (isC541Receiver(info)) throw new Error("Keyboard settings through this receiver are read-only.");
  if (isLogitechKeyboardControl(action)) {
    return withKeyboard(info, async (client, brand) => {
      if (brand !== "Logitech") throw new Error("This control requires a Logitech keyboard.");
      await writeLogitechKeyboard(client, info.key, action, value, connectionScope(info));
      const status = await client.readStatus();
      const readout = describeKeyboard(info.key, brand, status);
      const sections = await logitechSections(client, info, status);
      return { tabs: { ...readout.tabs, advanced: [...sections, ...readout.tabs.advanced] } };
    });
  }
  if (action.startsWith("control:via.")) {
    return withKeyboard(info, async (client, brand) => {
      if (brand !== "VIA") throw new Error("This control requires a VIA keyboard.");
      const file = await viaWrite(client, info, action.slice("control:".length), value);
      if (file !== null) return file;
      const readout = describeKeyboard(info.key, brand, await client.readStatus());
      const via = await viaSections(client, info);
      return { tabs: { ...readout.tabs, advanced: [...via.advanced as any[], ...readout.tabs.advanced], keyboardLighting: via.lighting } };
    });
  }
  if (isMchoseKeyboardControl(action)) {
    return withKeyboard(info, async (client, brand) => {
      if (brand !== "MCHOSE") throw new Error("This control requires an MCHOSE keyboard.");
      if (await writeMchoseKeyboard(client, action, value) === "rebooted") return -1;
      const status = await client.readStatus();
      const readout = describeKeyboard(info.key, brand, status);
      return { tabs: { ...readout.tabs, advanced: [...await mchoseSections(client), ...readout.tabs.advanced] } };
    });
  }
  if (isIrokKeyboardControl(action)) {
    return withKeyboard(info, async (client, brand) => {
      const current = await client.readStatus();
      if (!isIrokMg68(current)) throw new Error("This control requires an IROK MG68 keyboard.");
      const scope = connectionScope(info);
      await writeIrokKeyboard(client, scope, action, value);
      const status = await client.readStatus();
      const readout = describeKeyboard(info.key, brand, status);
      return { tabs: { ...readout.tabs, advanced: [...await irokSections(client, scope), ...readout.tabs.advanced] } };
    });
  }
  if (isAulaKeyboardControl(action)) {
    return withKeyboard(info, async (client, brand) => {
      if (brand !== "AULA") throw new Error("This control requires an AULA keyboard.");
      const current = await client.readStatus();
      if (!isAulaPaged(brand, current)) throw new Error("This control requires an AULA HERO 68 XS or MINI60HE MAX.");
      await writeAulaKeyboard(client, action, value, current);
      const status = await client.readStatus();
      if (!isAulaPaged(brand, status)) throw new Error("The connected AULA keyboard changed.");
      const readout = describeKeyboard(info.key, brand, status);
      return {
        tabs: {
          ...readout.tabs,
          advanced: [...await aulaSections(status, client), ...readout.tabs.advanced],
          keyboardLighting: aulaLightingSections(status),
        },
      };
    });
  }
  if (isSharedKeyboardControl(action) || isRazerKeyboardControl(action) || isKeychronKeyboardControl(action) || isSteelseriesKeyboardControl(action) || isWootingKeyboardControl(action)) {
    return withKeyboard(info, async (client, brand) => {
      let applied: number | void;
      if (isRazerKeyboardControl(action)) {
        if (brand !== "Razer") throw new Error("This control requires a Razer keyboard.");
        await writeRazerKeyboard(client, action, value);
      } else if (isKeychronKeyboardControl(action)) {
        if (brand !== "Keychron") throw new Error("This control requires a Keychron keyboard.");
        await writeKeychronKeyboard(client, action, value, connectionScope(info));
      } else if (isSteelseriesKeyboardControl(action)) {
        if (brand !== "SteelSeries") throw new Error("This control requires a SteelSeries keyboard.");
        await writeSteelseriesKeyboard(client, action, value, connectionScope(info));
      } else if (isWootingKeyboardControl(action)) {
        if (brand !== "Wooting") throw new Error("This control requires a Wooting keyboard.");
        await writeWootingKeyboard(client, action, value, connectionScope(info));
      } else {
        applied = await writeSharedKeyboard(client, action, value);
      }
      const status = await client.readStatus();
      const readout = describeKeyboard(info.key, brand, status);
      const sections = brand === "Logitech"
        ? await logitechSections(client, info, status).catch(() => null)
        : await genericSections(client, brand, status, connectionScope(info));
      return {
        ...(typeof applied === "number" ? { value: applied } : {}),
        ...(sections ? { tabs: { ...readout.tabs, advanced: [...sections, ...readout.tabs.advanced] } } : {}),
      };
    });
  }
  if (action !== "pollingRate") throw new Error("This app can't change that on a keyboard yet.");
  return withKeyboard(info, async (client) => {
    const rate = Number(value);
    const shared = sharedRates(await client.readStatus());
    if (shared && typeof client.setPollingRate === "function") {
      if (!shared.supportedPollingRates.includes(rate)) throw new Error(`This keyboard can't be set to ${value} Hz here.`);
      await client.setPollingRate(rate);
      const confirmed = (await client.readStatus()).pollingRateHz;
      if (confirmed !== rate) throw new Error(`The keyboard still reports ${confirmed ?? "no"} Hz.`);
      return rate;
    }
    const name = Object.keys(RATES).find((key) => RATES[key] === Number(value));
    if (!name || typeof client.writeReportRate !== "function") {
      throw new Error(`This keyboard can't be set to ${value} Hz here.`);
    }
    if (!(await client.writeReportRate(name))) throw new Error("The keyboard did not accept the polling rate.");
    const { pollingRateHz } = await polling(client);
    if (pollingRateHz !== Number(value)) throw new Error(`The keyboard still reports ${pollingRateHz ?? "no"} Hz.`);
    return pollingRateHz;
  });
}
