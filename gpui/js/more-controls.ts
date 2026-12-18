// Names, button maps and other settings that need more than one plain value:
// Logitech's name and bunny hop, Finalmouse profile names and receiver light,
// Xiaomi keyboard shortcuts, SteelSeries button maps and proximity.
//
// None of these have been tried on the hardware concerned; each follows the
// protocol driver's own method.

import { capabilitiesForFormat } from "@openmouse/protocol/drivers/logitech/onboard-profiles";
import { XIAOMI_BUTTON_NAMES, XIAOMI_KEY_CODES, XIAOMI_KEY_COMBOS } from "@openmouse/protocol/xiaomi";
import { callClientMethod } from "./generic-write";
import { withLogitechClient } from "./native-hid/logitech-actions";
import { SWATCHES, rgbOf } from "./extra-controls";
import { hidUsage, isShortcut, parseShortcut } from "./keys";
import { nameOf } from "./macros";
import type { Control, Section } from "./controls";
import type { HidInterfaceInfo } from "./native-hid/tauri-hid-device";

type Tabs = { performance: Section[]; buttons: Section[]; advanced: Section[] };
type Option = { value: any; label: string };

// ── SteelSeries button maps ────────────────────────────────────────────────

const BUTTONS = ["button1", "button2", "button3", "button4", "button5", "button6", "button7"];
const WHEEL = ["scrollUp", "scrollDown"];
const NAMES: Record<string, string> = {
  button1: "Left click", button2: "Right click", button3: "Middle click", button4: "Back", button5: "Forward",
  button6: "Button 6", button7: "Button 7", scrollUp: "Scroll up", scrollDown: "Scroll down",
};

interface MapDriver {
  /** Buttons that can be given an action. */
  sources: string[];
  /** Buttons whose own action can be given to another. */
  targets: string[];
  /** The wheel is written on its own, by this method. */
  wheel?: "setWheelMapping";
  scrollActions: boolean;
}

const MAP_DRIVERS: Record<string, MapDriver> = {
  SteelSeriesAerox3WirelessGen2HidClient: {
    sources: [...BUTTONS.slice(0, 6), ...WHEEL], targets: [...BUTTONS.slice(0, 6), ...WHEEL], scrollActions: false,
  },
  SteelSeriesRival3WirelessV2HidClient: { sources: BUTTONS, targets: BUTTONS, wheel: "setWheelMapping", scrollActions: true },
  // Button 7's number means "nothing" on the wire, so it can't be an action.
  SteelSeriesRival600HidClient: { sources: BUTTONS, targets: BUTTONS.slice(0, 6), scrollActions: true },
  SteelSeriesRival650HidClient: { sources: BUTTONS, targets: BUTTONS.slice(0, 6), scrollActions: true },
};

const KEYS = [..."ABCDEFGHIJKLMNOPQRSTUVWXYZ", ..."1234567890", ...Array.from({ length: 12 }, (_, i) => `F${i + 1}`),
  "Space", "Enter", "Escape", "Tab", "Backspace", "Delete"];
const MEDIA: [string, number][] = [
  ["Play or pause", 0xcd], ["Next track", 0xb5], ["Previous track", 0xb6], ["Mute", 0xe2], ["Volume up", 0xe9], ["Volume down", 0xea],
];

/** An action as the value a choice holds. */
const encode = (action: any): string =>
  action.type === "button" ? `button:${action.target}`
    : action.type === "keyboard" || action.type === "multimedia" ? `${action.type}:${action.code}`
      : action.type;

function decode(value: string): any {
  const [type, arg] = value.split(":");
  if (type === "button") return { type, target: arg };
  if (type === "keyboard" || type === "multimedia") return { type, code: Number(arg) };
  return { type };
}

/** What a button does until changed. */
const standard = (button: string, driver: MapDriver): string =>
  WHEEL.includes(button) ? (driver.targets.includes(button) ? `button:${button}` : button)
    : driver.targets.includes(button) ? `button:${button}` : "dpiSwitch";

function actions(driver: MapDriver, wheel: boolean): Option[] {
  return [
    ...(wheel ? [...driver.targets, ...WHEEL] : driver.targets).map((t) => ({ value: `button:${t}`, label: NAMES[t]! })),
    ...(driver.scrollActions ? [{ value: "scrollUp", label: "Scroll up" }, { value: "scrollDown", label: "Scroll down" }] : []),
    { value: "dpiSwitch", label: "Change DPI" },
    { value: "disabled", label: "Do nothing" },
    ...KEYS.map((key) => ({ value: `keyboard:${hidUsage(key)}`, label: `Key ${key}` })),
    ...MEDIA.map(([label, code]) => ({ value: `multimedia:${code}`, label })),
  ];
}

function mapSections(s: any, written: Record<string, unknown>): Section[] {
  const driver = MAP_DRIVERS[s.driverName];
  if (!driver) return [];
  const sources = driver.wheel ? [...driver.sources, ...WHEEL] : driver.sources;
  const controls = sources.map((button): Control => {
    const wheel = Boolean(driver.wheel) && WHEEL.includes(button);
    return {
      id: `x.map.${button}`,
      label: NAMES[button]!,
      kind: "choice",
      options: actions(driver, wheel),
      current: (written[`x.map.${button}`] as string) ?? (wheel ? button : standard(button, driver)),
    };
  });
  controls[0]!.description = "Shows what was set from this app.";
  return [{ title: "SteelSeries - Button map", controls }];
}

async function writeMap(info: HidInterfaceInfo, s: any, id: string, value: string) {
  const driver = MAP_DRIVERS[s.driverName];
  const changed = id.slice("x.map.".length);
  if (!driver) throw new Error(`Unknown control ${id}`);
  const written: Record<string, unknown> = s.written ?? {};
  const chosen = (button: string, fallback: string) =>
    decode(button === changed ? value : (written[`x.map.${button}`] as string) ?? fallback);
  if (driver.wheel && WHEEL.includes(changed)) {
    const wheel = Object.fromEntries(WHEEL.map((b) => [b, chosen(b, b)]));
    await callClientMethod(info, driver.wheel, wheel);
    return;
  }
  // This one can be read back: only the changed button differs from the mouse.
  if (s.driverName === "SteelSeriesRival650HidClient") {
    await callClientMethod(info, "updateVerifiedButtonsMapping", (current: any) => ({ ...current, [changed]: decode(value) }));
    return;
  }
  // The others take the whole map and cannot report it.
  const map = Object.fromEntries(driver.sources.map((b) => [b, chosen(b, standard(b, driver))]));
  await callClientMethod(info, "setButtonsMapping", map);
}

// ── the rest ───────────────────────────────────────────────────────────────

const BHOP: Option[] = [0, 100, 200, 300, 400, 500, 600, 700, 800, 900, 1000]
  .map((ms) => ({ value: ms, label: ms === 0 ? "Off" : `${ms} ms` }));
const PROXIMITY_STEPS: Option[] = [0, 5, 10, 20, 30, 50, 80, 120, 180, 255].map((v) => ({ value: v, label: String(v) }));
const SHORTCUT_BUTTONS = (XIAOMI_BUTTON_NAMES as readonly string[]).filter((name) => name !== "Left");

// ── Logitech 0x1C00 persistent button remapping ────────────────────────────

const LOGI_PERSIST_OPTIONS: Option[] = [
  { value: "reset", label: "Default (reset)" },
  { value: "mouse:1", label: "Left click" },
  { value: "mouse:2", label: "Right click" },
  { value: "mouse:4", label: "Middle click" },
  { value: "mouse:8", label: "Back" },
  { value: "mouse:16", label: "Forward" },
  { value: "hScroll:left", label: "Scroll left" },
  { value: "hScroll:right", label: "Scroll right" },
  { value: "key:1:6", label: "Copy (Ctrl+C)" },
  { value: "key:1:25", label: "Paste (Ctrl+V)" },
  { value: "key:1:27", label: "Cut (Ctrl+X)" },
  { value: "key:1:29", label: "Undo (Ctrl+Z)" },
  { value: "key:1:28", label: "Redo (Ctrl+Y)" },
  { value: "key:0:40", label: "Key Enter" },
  { value: "key:0:41", label: "Key Escape" },
  { value: "key:0:44", label: "Key Space" },
  { value: "key:0:43", label: "Key Tab" },
  ...[13, 14, 15, 16].map((n) => ({ value: `key:0:${0x68 + n - 13}`, label: `Key F${n}` })),
  ...MEDIA.map(([label, code]) => ({ value: `consumer:${code}`, label })),
  { value: "empty", label: "Disabled" },
];

function encodeLogiPersist(entry: any): string {
  if (!entry?.remapped) return "reset";
  const a = entry.action;
  if (!a) return "custom";
  if (a.kind === "empty") return "empty";
  if (a.kind === "mouse") return `mouse:${a.buttonMask}`;
  if (a.kind === "hScroll" && (a.direction === "left" || a.direction === "right")) return `hScroll:${a.direction}`;
  if (a.kind === "key") return `key:${a.modifiers ?? 0}:${a.usage}`;
  if (a.kind === "consumer") return `consumer:${a.usage}`;
  return `custom:${entry.label ?? "Custom"}`;
}

function decodeLogiPersist(value: string): any {
  if (value === "empty") return { kind: "empty" };
  const [kind, a, b] = value.split(":");
  if (kind === "mouse") return { kind: "mouse", buttonMask: Number(a) };
  if (kind === "hScroll") return { kind: "hScroll", direction: a === "left" ? "left" : "right" };
  if (kind === "key") return { kind: "key", modifiers: Number(a), usage: Number(b) };
  if (kind === "consumer") return { kind: "consumer", usage: Number(a) };
  throw new Error(`Unsupported Logitech persistent action ${value}`);
}

// ── Razer structured class 0x02 button remapping ───────────────────────────

const RAZER_BUTTON_ACTION_OPTIONS: Option[] = [
  { value: "mouse:1", label: "Left click" },
  { value: "mouse:2", label: "Right click" },
  { value: "mouse:3", label: "Middle click" },
  { value: "mouse:4", label: "Back" },
  { value: "mouse:5", label: "Forward" },
  { value: "mouse:9", label: "Scroll up" },
  { value: "mouse:10", label: "Scroll down" },
  { value: "mouse:104", label: "Tilt left" },
  { value: "mouse:105", label: "Tilt right" },
  { value: "mouseDoubleClick:1", label: "Double-click" },
  { value: "dpiStep:up", label: "DPI up" },
  { value: "dpiStep:down", label: "DPI down" },
  { value: "dpiStep:cycleUp", label: "Cycle DPI up" },
  { value: "dpiStep:cycleDown", label: "Cycle DPI down" },
  { value: "dpiClutch:400", label: "DPI clutch (400 DPI)" },
  { value: "profileStep:cycleNext", label: "Cycle profile" },
  { value: "hypershift", label: "Hypershift" },
  { value: "scrollModeSwitch", label: "Scroll mode switch" },
  // The keys an MMO mouse's side grid sends, so a remapped button can be given
  // its own key back: the number row, or the number pad.
  ...[..."1234567890"].map((ch) => ({ value: `keyboard:0:${hidUsage(ch)}`, label: `Key ${ch}` })),
  { value: `keyboard:0:${hidUsage("Minus")}`, label: "Key -" },
  { value: `keyboard:0:${hidUsage("Equal")}`, label: "Key =" },
  // Keypad usages run 1 to 9 and then 0, from 0x59.
  ...[..."1234567890"].map((ch, i) => ({ value: `keyboard:0:${0x59 + i}`, label: `Numpad ${ch}` })),
  ...["/", "*", "-", "+", "Enter"].map((key, i) => ({ value: `keyboard:0:${0x54 + i}`, label: `Numpad ${key}` })),
  { value: `keyboard:0:${0x63}`, label: "Numpad ." },
  { value: "keyboard:1:6", label: "Copy (Ctrl+C)" },
  { value: "keyboard:1:25", label: "Paste (Ctrl+V)" },
  { value: "keyboard:1:27", label: "Cut (Ctrl+X)" },
  { value: "keyboard:1:29", label: "Undo (Ctrl+Z)" },
  { value: "keyboard:0:40", label: "Key Enter" },
  { value: "keyboard:0:41", label: "Key Escape" },
  { value: "keyboard:0:44", label: "Key Space" },
  { value: "keyboard:0:43", label: "Key Tab" },
  ...Array.from({ length: 12 }, (_, i) => ({ value: `keyboard:0:${0x68 + i}`, label: `Key F${13 + i}` })),
  ...MEDIA.map(([label, code]) => ({ value: `consumer:${code}`, label })),
  { value: "disabled", label: "Disabled" },
];

function encodeRazerAction(action: any, label: string): string {
  if (!action) return `custom:${label || "Custom"}`;
  switch (action.kind) {
    case "disabled": return "disabled";
    case "mouse": return `mouse:${action.button}`;
    case "mouseDoubleClick": return `mouseDoubleClick:${action.button}`;
    case "keyboard": return `keyboard:${action.mods ?? 0}:${action.usage}`;
    case "consumer": return `consumer:${action.usage}`;
    case "dpiStep": return `dpiStep:${action.op}`;
    case "dpiClutch": return `dpiClutch:${action.x}`;
    case "profileStep": return `profileStep:${action.op}`;
    case "hypershift": return "hypershift";
    case "scrollModeSwitch": return "scrollModeSwitch";
    default: return `custom:${label || action.kind}`;
  }
}

function decodeRazerAction(value: string): any {
  if (value === "disabled") return { kind: "disabled" };
  if (value === "hypershift") return { kind: "hypershift" };
  if (value === "scrollModeSwitch") return { kind: "scrollModeSwitch" };
  const [kind, a, b] = value.split(":");
  if (kind === "mouse") return { kind: "mouse", button: Number(a) };
  if (kind === "mouseDoubleClick") return { kind: "mouseDoubleClick", button: Number(a) };
  if (kind === "keyboard") return { kind: "keyboard", mods: Number(a), usage: Number(b) };
  if (kind === "consumer") return { kind: "consumer", usage: Number(a) };
  if (kind === "dpiStep") return { kind: "dpiStep", op: a };
  if (kind === "dpiClutch") {
    const dpi = Number(a) || 400;
    return { kind: "dpiClutch", x: dpi, y: dpi };
  }
  if (kind === "profileStep") return { kind: "profileStep", op: a };
  throw new Error(`Unsupported Razer button action ${value}`);
}

function withCustomOption(options: Option[], current: string, label: string): Option[] {
  return options.some((o) => o.value === current) ? options : [{ value: current, label: label || "Custom" }, ...options];
}

export function moreControls(s: any, written: Record<string, unknown>): Tabs {
  const has = (method: string) => (s.methods ?? []).includes(method);
  const out: Tabs = { performance: [], buttons: [], advanced: [] };
  const last = (id: string) => (written[id] as any) ?? null;

  // Logitech: the mouse's own name, where it reports one.
  if (has("setFriendlyName") && typeof s.friendlyName === "string") {
    out.advanced.push({
      title: "Name",
      controls: [{
        id: "x.lg.name", label: "Mouse name", description: "Stored on the mouse.", kind: "text",
        max: s.friendlyNameMaxLength ?? 14, current: s.friendlyName,
      }],
    });
  }
  const logitech = s.driverName === "LogitechHidppClient";
  if (logitech && s.hostCount > 1 && s.currentHost != null) {
    const options = Array.from({ length: s.hostCount }, (_, slot) => slot)
      .filter((slot) => slot === s.currentHost || s.hostSlotsPaired?.[slot] === true)
      .map((slot) => ({ value: slot, label: slot === s.currentHost ? `Computer ${slot + 1} (this one)` : `Computer ${slot + 1}` }));
    if (options.length > 1) {
      out.advanced.push({
        title: "Easy-Switch",
        controls: [{ id: "x.lg.host", label: "Connected to", description: "Sends the mouse to another paired computer. Press the button underneath the mouse to bring it back.", kind: "choice", options, current: s.currentHost }],
      });
    }
  }
  const diverted = Array.isArray(s.logitechButtons) ? s.logitechButtons.filter((b: any) => b.diverted) : [];
  if (logitech && diverted.length) {
    out.buttons.push({
      title: "Buttons held by another app",
      controls: [{
        id: "x.lg.restoreButtons", label: diverted.map((b: any) => b.name).join(", "),
        description: "Another program took these buttons over, so they do nothing on their own. Give them back to the mouse.",
        kind: "choice", options: [{ value: "restore", label: "Give back" }], current: null,
      }],
    });
  }
  if (logitech && s.hapticEnabled === true) {
    out.advanced.push({
      title: "Haptics test",
      controls: [{ id: "x.lg.hapticTest", label: "Test the haptics", description: "Plays a short buzz at the current strength.", kind: "choice", options: [{ value: "play", label: "Play" }], current: null }],
    });
  }
  // Logitech 0x19C0 Force Sensing Button (e.g. MX Master 4 thumb panel).
  if (logitech && has("setForceButton") && Array.isArray(s.logitechForceButtons) && s.logitechForceButtons.length > 0) {
    const controls = s.logitechForceButtons
      .filter((b: any) => b.changeable !== false)
      .map((b: any): Control => ({
        id: `x.lg.force.${b.index}`,
        label: s.logitechForceButtons.length > 1 ? `Force threshold ${b.index + 1}` : "Force threshold",
        description: "How hard you have to press the force-sensing button to trigger it.",
        kind: "number",
        min: b.minForce,
        max: b.maxForce,
        step: 1,
        current: b.currentForce,
      }));
    if (controls.length) out.buttons.push({ title: "Force sensing", controls });
  }
  // Logitech 0x1C00 Persistent Remappable Action (onboard Options+ button remapping).
  if (logitech && has("setPersistentButtonAction") && Array.isArray(s.logitechPersistentButtons) && s.logitechPersistentButtons.length > 0) {
    const controls: Control[] = s.logitechPersistentButtons.map((entry: any) => {
      const current = encodeLogiPersist(entry);
      return {
        id: `x.lg.persist.${entry.controlId}`,
        label: entry.name || `Control 0x${Number(entry.controlId).toString(16).toUpperCase()}`,
        description: "Saved directly in the mouse's memory.",
        kind: "choice",
        options: withCustomOption(LOGI_PERSIST_OPTIONS, current, entry.label),
        current,
      };
    });
    out.buttons.push({ title: "Buttons (onboard)", controls });
  }
  // Razer structured class 0x02 button remapping (Basilisk, Naga, DeathAdder, Viper, Cobra, Orochi).
  if (s.driverName === "RazerHidClient" && has("setButtonAction") && Array.isArray(s.razerLayoutButtons) && s.razerLayoutButtons.length > 0) {
    const controls: Control[] = s.razerLayoutButtons.map((entry: any) => {
      if (entry.control?.id === 0x01) {
        return {
          id: `x.rzbtn.fixed.${entry.control.id}`,
          label: entry.control.label || "Left Click",
          description: "Primary click stays locked so you don't lose pointer control.",
          kind: "info",
          current: entry.label || "Left Click",
        };
      }
      const current = encodeRazerAction(entry.action, entry.label);
      return {
        id: `x.rzbtn.${entry.control.id}`,
        label: entry.control.label || `Button 0x${Number(entry.control.id).toString(16).toUpperCase()}`,
        description: "Choose what this button sends.",
        kind: "choice",
        options: withCustomOption(RAZER_BUTTON_ACTION_OPTIONS, current, entry.label),
        current,
      };
    });
    out.buttons.push({ title: "Razer - Buttons", controls });
  }
  // Bunny hop lives in the stored profile, or in the mouse's memory while the
  // computer is in charge of it.
  if (capabilitiesForFormat(s.onboardProfileFormat?.id).bunnyHop) {
    const host = s.deviceMode === "Host";
    if (host ? has("setHostBunnyHopMs") : has("setBunnyHoppingMs")) {
      out.performance.push({
        title: "Bunny hop",
        controls: [{
          id: host ? "x.lg.hostHop" : "x.lg.hop", label: "Bunny hop time",
          description: "Ignores repeat wheel scrolls for this long. Shows the last value set here.",
          kind: "choice", options: BHOP, current: last(host ? "x.lg.hostHop" : "x.lg.hop"),
        }],
      });
    }
  }
  // Finalmouse Starlight X: profile names and the receiver's light.
  if (has("setProfileName") && s.finalmouseIsSlx && s.finalmouseProfileNames) {
    const count = s.finalmouseProfileCount ?? Object.keys(s.finalmouseProfileNames).length;
    const controls = Array.from({ length: count }, (_, i): Control => ({
      id: `x.fmp.name.${i}`, label: `Profile ${i + 1} name`, kind: "text", max: 30,
      current: s.finalmouseProfileNames[i] ?? "",
    }));
    if (has("setDongleLedData")) {
      controls.push({
        id: "x.fmp.led", label: "Receiver light for the active profile", description: "Shows the last colour set here.",
        kind: "choice", options: SWATCHES.map(([value, label]) => ({ value, label })), current: last("x.fmp.led"),
      });
    }
    if (controls.length) out.advanced.push({ title: "Profile names", controls });
  }
  if (has("setProximity")) {
    out.performance.push({
      title: "SteelSeries - Proximity",
      controls: [
        { id: "x.prox.on", label: "Proximity sensor", description: "The three are sent together. Shows what was set here.", kind: "toggle", current: last("x.prox.on") ?? false },
        { id: "x.prox.low", label: "Lower threshold", kind: "choice", options: PROXIMITY_STEPS, current: last("x.prox.low") ?? 10 },
        { id: "x.prox.high", label: "Upper threshold", kind: "choice", options: PROXIMITY_STEPS, current: last("x.prox.high") ?? 20 },
      ],
    });
  }
  // Xiaomi: any key with modifiers, beside the preset actions.
  if (has("setBinding") && s.driverName === "XiaomiHidClient") {
    out.buttons.push({
      title: "Keyboard shortcuts",
      controls: SHORTCUT_BUTTONS.map((button): Control => ({
        id: `x.xm.key/${button}`, label: `${button} button`, kind: "shortcut",
        current: xiaomiShortcut(s.buttonMappings?.[button] ?? null),
      })),
    });
  }
  out.buttons.push(...mapSections(s, written));
  return out;
}

export function xiaomiShortcut(label: string | null): string | null {
  const parts = /^Custom \((.+)\)$/.exec(label ?? "")?.[1]?.split("+") ?? [];
  const usage = (XIAOMI_KEY_CODES as Record<string, number>)[(parts.pop() ?? "").replace(/ /g, "_")];
  try {
    const text = `Keyboard: ${[...parts, nameOf(usage!)].join("+")}`;
    return isShortcut(text) ? text : label;
  } catch {
    return label;
  }
}

export const isMoreControl = (id: string) => /^x\.(lg|fmp|prox|xm|map|rzbtn)\./.test(id);

export async function writeMore(info: HidInterfaceInfo, s: any, id: string, value: any): Promise<void> {
  if (id.startsWith("x.map.")) return writeMap(info, s, id, String(value));
  if (id === "x.lg.name") {
    const name = String(value).trim();
    await withLogitechClient(info, "rename the mouse", (client: any) => client.setFriendlyName(name));
    s.friendlyName = name;
  } else if (id === "x.lg.host") {
    await withLogitechClient(info, "switch computers", (client: any) => client.requestHostSwitch(Number(value)));
  } else if (id === "x.lg.restoreButtons") {
    s.logitechButtons = await withLogitechClient(info, "give buttons back", (client: any) => client.clearButtonDiversion());
  } else if (id === "x.lg.hapticTest") {
    await withLogitechClient(info, "play haptics", (client: any) => client.playHapticEffect());
  } else if (id.startsWith("x.lg.force.")) {
    const index = Number(id.slice("x.lg.force.".length));
    const force = Math.round(Number(value));
    const updated = await withLogitechClient(info, "set force button", (client: any) => client.setForceButton(index, force));
    if (Array.isArray(s.logitechForceButtons)) {
      const target = s.logitechForceButtons.find((b: any) => b.index === index);
      if (target) target.currentForce = typeof updated === "number" ? updated : force;
    }
  } else if (id.startsWith("x.lg.persist.")) {
    const cid = Number(id.slice("x.lg.persist.".length));
    const encoded = String(value);
    if (encoded === "custom" || encoded.startsWith("custom:")) {
      throw new Error("This custom binding cannot be re-applied from here.");
    }
    const nextAction = encoded === "reset" ? undefined : decodeLogiPersist(encoded);
    const entry = await withLogitechClient(info, "remap persistent button", (client: any) =>
      encoded === "reset"
        ? client.resetPersistentButtonAction(cid)
        : client.setPersistentButtonAction(cid, nextAction),
    );
    if (Array.isArray(s.logitechPersistentButtons)) {
      s.logitechPersistentButtons = s.logitechPersistentButtons.map((b: any) =>
        b.controlId === cid
          ? (entry ?? { ...b, remapped: encoded !== "reset", action: nextAction })
          : b,
      );
    }
  } else if (id.startsWith("x.rzbtn.fixed.")) {
    return;
  } else if (id.startsWith("x.rzbtn.")) {
    const buttonId = Number(id.slice("x.rzbtn.".length));
    const encoded = String(value);
    if (encoded === "custom" || encoded.startsWith("custom:")) {
      throw new Error("This custom binding cannot be re-applied from here.");
    }
    const action = decodeRazerAction(encoded);
    const updated = await callClientMethod(info, "setButtonAction", buttonId, action, { profile: 1 }) as any;
    if (Array.isArray(s.razerLayoutButtons)) {
      s.razerLayoutButtons = s.razerLayoutButtons.map((entry: any) =>
        entry.control?.id === buttonId
          ? { ...entry, action: updated?.action ?? action, label: updated?.label ?? entry.label }
          : entry,
      );
    }
  } else if (id === "x.lg.hop" || id === "x.lg.hostHop") {
    const method = id === "x.lg.hop" ? "setBunnyHoppingMs" : "setHostBunnyHopMs";
    await withLogitechClient(info, "set bunny hop", (client: any) => client[method](Number(value)));
  } else if (id.startsWith("x.fmp.name.")) {
    const index = Number(id.slice("x.fmp.name.".length));
    const name = String(value).trim();
    if (!name) throw new Error("A name cannot be empty.");
    await callClientMethod(info, "setProfileName", index, name);
    s.finalmouseProfileNames[index] = name;
  } else if (id === "x.fmp.led") {
    const colour = rgbOf(String(value));
    await callClientMethod(info, "setDongleLedData", {
      id: s.finalmouseProfileActive ?? 0, mode: s.finalmouseDongleLedMode ?? 1, brightness: 255, ...colour,
    });
  } else if (id.startsWith("x.prox.")) {
    const part = (name: string, fallback: unknown) => (id === `x.prox.${name}` ? value : s.written?.[`x.prox.${name}`] ?? fallback);
    await callClientMethod(info, "setProximity", Boolean(part("on", false)), Number(part("low", 10)), Number(part("high", 20)));
  } else if (id.startsWith("x.xm.key/")) {
    const button = id.slice("x.xm.key/".length);
    const index = (XIAOMI_BUTTON_NAMES as readonly string[]).indexOf(button);
    if (index < 0) throw new Error(`Unknown button ${button}`);
    const { modifiers, usage } = parseShortcut(String(value));
    await callClientMethod(info, "setBinding", index, XIAOMI_KEY_COMBOS.CUSTOM_KEY_COMBO, modifiers, usage);
    if (s.buttonMappings) s.buttonMappings[button] = String(value);
  } else {
    throw new Error(`Unknown control ${id}`);
  }
}
