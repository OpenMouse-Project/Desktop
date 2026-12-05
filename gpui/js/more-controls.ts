// Names, button maps and other settings that need more than one plain value:
// Logitech's name and bunny hop, Finalmouse profile names and receiver light,
// Xiaomi keyboard shortcuts, SteelSeries button maps and proximity.
//
// None of these have been tried on the hardware concerned; each follows the
// protocol driver's own method.

import { capabilitiesForFormat } from "@openmouse/protocol/drivers/logitech/onboard-profiles";
import { XIAOMI_BUTTON_NAMES, XIAOMI_KEY_COMBOS } from "@openmouse/protocol/xiaomi";
import { callClientMethod } from "./generic-write";
import { withLogitechClient } from "./native-hid/logitech-actions";
import { SWATCHES, rgbOf } from "./extra-controls";
import { hidUsage, parseShortcut } from "./keys";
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
        current: s.buttonMappings?.[button] ?? null,
      })),
    });
  }
  out.buttons.push(...mapSections(s, written));
  return out;
}

export const isMoreControl = (id: string) => /^x\.(lg|fmp|prox|xm|map)\./.test(id);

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
