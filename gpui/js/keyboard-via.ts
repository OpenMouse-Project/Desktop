import { invoke } from "@tauri-apps/api/core";
import {
  decodeViaMacro, describeViaKeycode, encodeViaMacro, evaluateViaCondition, joinViaMacros, normalizeRawViaDefinition, parseViaDefinition, parseViaMacroExpression,
  parseViaMenus, viaActiveKeys, viaComposeKeycode, viaKeycodeFromLayoutName, viaKeycodePicker, viaKeycodeToLayoutName, viaLayoutChoices, viaMacroToExpression,
  viaNumberToBytes, viaPackLayoutChoices, viaValueToNumber, VIA_MACRO_DELAY_PROTOCOL, VIA_MACRO_MAX_DELAY_MS, type ViaDefinition, type ViaKeycodeGroupId,
  type ViaMacroAction, type ViaMenuItem,
} from "@openmouse/keyboard-protocol/via";
import { hidUsage } from "./keys";
import { MODIFIERS, nameOf, numbered, PAUSE, type MacroStep } from "./macros";
import type { HidInterfaceInfo } from "./native-hid/tauri-hid-device";

export const VIA_FEATURES = { remap: true, noSave: true };

const ENCODER_ROW = 200;

const GROUP_NAMES: Record<ViaKeycodeGroupId, string> = {
  letters: "Letters", numbers: "Numbers", symbols: "Symbols", function: "Function keys",
  navigation: "Navigation", keypad: "Keypad", modifiers: "Modifiers", media: "Media",
  special: "Special", layers: "Layers", macros: "Macros", lighting: "Lighting", custom: "Custom",
};

const definitions = new Map<string, ViaDefinition | null>();
const missing = new Map<string, number>();

export async function viaDefinition(info: HidInterfaceInfo): Promise<ViaDefinition | null> {
  const id = `${info.vendorId}:${info.productId}`;
  if (definitions.has(id)) return definitions.get(id)!;
  if (Date.now() - (missing.get(id) ?? -Infinity) < 60000) return null;
  const text = await invoke<string | null>("via_definition", { vendorId: info.vendorId, productId: info.productId });
  let definition: ViaDefinition | null = null;
  try {
    definition = text ? parseViaDefinition(JSON.parse(text)) : null;
  } catch {
    definition = null;
  }
  if (definition) definitions.set(id, definition);
  else missing.set(id, Date.now());
  return definition;
}

async function useDefinition(info: HidInterfaceInfo, text: string | null) {
  let saved: string | null = null;
  if (text !== null) {
    try {
      const definition = normalizeRawViaDefinition(JSON.parse(text));
      parseViaDefinition(definition);
      saved = JSON.stringify(definition);
    } catch {
      throw new Error("That file is not a VIA layout definition.");
    }
  }
  await invoke("via_definition_save", { vendorId: info.vendorId, productId: info.productId, text: saved });
  const id = `${info.vendorId}:${info.productId}`;
  definitions.delete(id);
  missing.delete(id);
  return true;
}

async function context(client: any, info: HidInterfaceInfo) {
  const via = (await client.readStatus()).via;
  if (!via?.layerCount) throw new Error("The keyboard did not report its VIA layers.");
  const definition = await viaDefinition(info);
  if (!definition) throw new Error("VIA has no layout for this keyboard, so its keys can't be shown.");
  const label = (code: number) => describeViaKeycode(code, via.protocolVersion, definition.customKeycodes).label;
  const choices = via.layoutOptions == null ? [] : viaLayoutChoices(definition.labels, via.layoutOptions);
  return { via, definition, label, choices };
}

/**
 * The panel draws keys as upright boxes, so a key rotated in the definition
 * (`r` degrees around `rx`,`ry`, as on Alice and other ergo layouts) is placed
 * with its centre where the rotated key's centre lands. Without this the
 * rotated clusters are drawn at their unrotated positions and overlap.
 */
export function placeRotated(key: { x: number; y: number; w: number; h: number; r: number; rx: number; ry: number }): { x: number; y: number } {
  if (!key.r) return { x: key.x, y: key.y };
  const rad = (key.r * Math.PI) / 180;
  const dx = key.x + key.w / 2 - key.rx;
  const dy = key.y + key.h / 2 - key.ry;
  const cx = key.rx + dx * Math.cos(rad) - dy * Math.sin(rad);
  const cy = key.ry + dx * Math.sin(rad) + dy * Math.cos(rad);
  return { x: cx - key.w / 2, y: cy - key.h / 2 };
}

async function readKeys(client: any, info: HidInterfaceInfo, wanted: number) {
  const { via, definition, label, choices } = await context(client, info);
  const layer = Math.min(via.layerCount - 1, Math.max(0, wanted));
  const keymap: number[][] = await client.readKeymap(definition.matrix, layer + 1);
  const codes = keymap[layer] ?? [];
  const active = viaActiveKeys(definition, choices);
  const keys = active
    .filter((key) => key.row >= 0)
    .map((key) => {
      const code = codes[key.row * definition.matrix.cols + key.col] ?? 0;
      const { x, y } = placeRotated(key);
      return { row: key.row, col: key.col, x, y, w: key.w, h: key.h, code, label: label(code), standard: code, standardLabel: "" };
    });
  const encoders = [...new Set(active.filter((key) => key.encoder !== undefined).map((key) => key.encoder!))].sort((a, b) => a - b);
  const bottom = Math.max(0, ...keys.map((key) => key.y + key.h));
  for (const [index, id] of encoders.entries()) {
    for (const clockwise of [false, true]) {
      const code = await client.readEncoder(layer, id, clockwise);
      keys.push({
        row: ENCODER_ROW + id, col: clockwise ? 1 : 0, x: index * 2.25 + (clockwise ? 1 : 0), y: bottom + 0.25, w: 1, h: 1,
        code, label: `${clockwise ? "↻" : "↺"} ${label(code)}`, standard: code, standardLabel: "",
      });
    }
  }
  const groups = viaKeycodePicker(via.protocolVersion, via.layerCount, via.macroCount ?? 0, {
    modules: definition.keycodeModules, custom: definition.customKeycodes,
  });
  return {
    layer,
    layers: via.layerCount,
    compose: true,
    width: Math.max(definition.width, encoders.length * 2.25),
    keys,
    categories: groups
      .filter((group) => group.keycodes.length > 0)
      .map((group) => ({ name: GROUP_NAMES[group.id], keys: group.keycodes.map((code) => ({ code, label: label(code) })) })),
  };
}

const LEFT_MOD = /MOD_L(?:CTL|SFT|ALT|GUI)|\b(?:L(?:CTL|SFT|ALT|GUI)|[CSAG]|MEH|HYPR)\(/i;
const RIGHT_MOD = /MOD_R(?:CTL|SFT|ALT|GUI)|\bR(?:CTL|SFT|ALT|GUI)\(/i;

function targetLayer(code: number, protocolVersion: number): number {
  if (code >= 0x4000 && code <= 0x4fff) return (code >> 8) & 0x0f;
  return Number(/^(?:TO|MO|DF|TG|OSL|TT)\((\d+)\)$/.exec(viaKeycodeToLayoutName(code, protocolVersion))?.[1] ?? -1);
}

export function viaWantedCode(args: any, via: { protocolVersion: number; layerCount: number }): number {
  let code = args.code;
  if (typeof args.text === "string") {
    code = viaKeycodeFromLayoutName(args.text, via.protocolVersion);
    if (code === null || (LEFT_MOD.test(args.text) && RIGHT_MOD.test(args.text))) throw new RangeError("That is not a keycode VIA knows.");
  } else if (args.hold) {
    if (!Number.isInteger(code) || code < 4 || code > 0xff) throw new RangeError("Only ordinary keys can do something else when held.");
    const { layer, mods } = args.hold;
    code = viaComposeKeycode(layer === undefined ? { kind: "modTap", mods, key: code } : { kind: "layerTap", layer, key: code }, via.protocolVersion);
  }
  if (Number.isInteger(code) && targetLayer(code, via.protocolVersion) >= via.layerCount) throw new RangeError("The keyboard doesn't have that layer.");
  return code;
}

async function setKey(client: any, info: HidInterfaceInfo, args: any) {
  const { layer, row, col } = args;
  const { via, definition, label } = await context(client, info);
  const code = viaWantedCode(args, via);
  if (![layer, row, col, code].every(Number.isInteger) || layer < 0 || layer >= via.layerCount || code < 0 || code > 0xffff) {
    throw new RangeError("That key can't be assigned.");
  }
  if (row >= ENCODER_ROW) {
    const confirmed = await client.setEncoder(layer, row - ENCODER_ROW, col === 1, code);
    return { row, col, code: confirmed, label: `${col === 1 ? "↻" : "↺"} ${label(confirmed)}` };
  }
  if (row >= definition.matrix.rows || col >= definition.matrix.cols) throw new RangeError("That key is outside the keyboard's matrix.");
  const confirmed = await client.setKeycode(layer, row, col, code);
  return { row, col, code: confirmed, label: label(confirmed) };
}

export async function viaOp(client: any, info: HidInterfaceInfo, op: string, args: any): Promise<unknown> {
  switch (op) {
    case "keys":
      return readKeys(client, info, Number(args.layer) || 0);
    case "setKey":
      return setKey(client, info, args);
    case "save":
      return true;
    case "useDefinition":
      return useDefinition(info, typeof args.text === "string" ? args.text : null);
    default:
      throw new Error(`Unknown keyboard operation ${op}`);
  }
}

const valueKey = (ids: readonly number[]) => ids.join(":");
const itemLength = (item: ViaMenuItem) => (item.control.type === "color" ? 2 : item.bytes);
const wire = (item: ViaMenuItem, protocol: number) =>
  protocol < 11 && item.legacyId !== undefined ? [item.legacyId, ...item.ids.slice(2)] : item.ids;

function hsvToHex(hue: number, saturation: number): string {
  const h = (hue / 255) * 6;
  const s = saturation / 255;
  const f = (n: number) => {
    const k = (n + h) % 6;
    return Math.round(255 * (1 - s * Math.max(0, Math.min(k, 4 - k, 1))));
  };
  return `#${[f(5), f(3), f(1)].map((v) => v.toString(16).padStart(2, "0")).join("")}`;
}

function hexToHsv(hex: string): [number, number] {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) throw new RangeError("That is not a colour.");
  const [r, g, b] = [0, 2, 4].map((i) => parseInt(m[1]!.slice(i, i + 2), 16) / 255) as [number, number, number];
  const max = Math.max(r, g, b);
  const delta = max - Math.min(r, g, b);
  let hue = 0;
  if (delta > 0) hue = max === r ? ((g - b) / delta + 6) % 6 : max === g ? (b - r) / delta + 2 : (r - g) / delta + 4;
  return [Math.round((hue / 6) * 255) % 256, Math.round((max === 0 ? 0 : delta / max) * 255)];
}

async function menuState(client: any, info: HidInterfaceInfo) {
  const { via, definition, label, choices } = await context(client, info);
  const items = parseViaMenus(definition.menus).flatMap((menu) => menu.sections.flatMap((section) => section.items));
  const values = new Map<string, number[] | null>();
  for (const item of items) {
    const key = valueKey(item.ids);
    if (values.has(key) || item.control.type === "button") continue;
    values.set(key, await client.readCustomValue(wire(item, via.protocolVersion), itemLength(item)).catch(() => null));
  }
  return { via, definition, label, choices, items, values };
}

function itemControl(item: ViaMenuItem, value: number[] | null) {
  const id = `via.v.${valueKey(item.ids)}`;
  const control = item.control;
  const number = value ? viaValueToNumber(value) : null;
  if (control.type === "range") return { id, label: item.label, kind: "number", min: control.min, max: control.max, step: 1, unit: control.unit, current: number ?? control.min };
  if (control.type === "toggle") return { id, label: item.label, kind: "toggle", current: number === null ? false : control.anyOn ? number !== control.off : number === control.on };
  if (control.type === "dropdown") return { id, label: item.label, kind: "choice", options: control.options, current: number };
  if (control.type === "color") return { id, label: item.label, kind: "color", current: value && value.length >= 2 ? hsvToHex(value[0]!, value[1]!) : "#ffffff" };
  return { id, label: item.label, kind: "button", options: [{ label: item.label, value: control.value }], current: control.value };
}

const labelTitle = (label: unknown) => (Array.isArray(label) ? String(label[0]) : String(label));

export async function viaSections(client: any, info: HidInterfaceInfo) {
  const { via, definition, choices, values } = await menuState(client, info);
  const known = new Map<string, number>();
  for (const item of parseViaMenus(definition.menus).flatMap((menu) => menu.sections.flatMap((section) => section.items))) {
    const value = values.get(valueKey(item.ids));
    if (value) known.set(item.token, viaValueToNumber(value));
  }
  const shown = (expression?: string) => !expression || evaluateViaCondition(expression, (token) => known.get(token));
  const lighting: { title: string; controls: unknown[] }[] = [];
  const sections: { title: string; controls: unknown[] }[] = [];
  for (const menu of parseViaMenus(definition.menus).filter((m) => shown(m.showIf))) {
    for (const section of menu.sections) {
      const controls = section.items.filter((item) => shown(item.showIf)).map((item) => itemControl(item, values.get(valueKey(item.ids)) ?? null));
      if (controls.length) lighting.push({ title: section.label && section.label !== menu.label ? `${menu.label}: ${section.label}` : menu.label, controls });
    }
  }
  if (definition.labels.length && via.layoutOptions != null) {
    sections.push({
      title: "Layout",
      controls: definition.labels.map((label, index) => Array.isArray(label)
        ? { id: `via.layout.${index}`, label: labelTitle(label), kind: "choice", options: label.slice(1).map((name, value) => ({ label: String(name), value })), current: choices[index] ?? 0 }
        : { id: `via.layout.${index}`, label: labelTitle(label), kind: "toggle", current: (choices[index] ?? 0) === 1 }),
    });
  }
  sections.push({
    title: "Backup",
    controls: [
      { id: "via.file.save", label: "Save layout file", description: "The keymap, macros and knobs as a VIA .layout.json file.", kind: "saveFile", options: [{ label: "Save…", value: `${definition.name.replace(/[^a-zA-Z0-9]/g, "_").toLowerCase() || "keyboard"}.layout.json` }], current: null },
      { id: "via.file.load", label: "Load layout file", description: "Replaces the keymap, macros and knobs with a VIA .layout.json file.", kind: "openFile", options: [{ label: "Load…", value: "json" }], current: null },
    ],
  });
  return { lighting, advanced: sections };
}

function encoderIds(definition: ViaDefinition): number[] {
  const keys = [...definition.keys, ...Object.values(definition.optionKeys).flatMap((options) => Object.values(options).flat())];
  return [...new Set(keys.filter((key) => key.encoder !== undefined).map((key) => key.encoder as number))].sort((a, b) => a - b);
}

async function layoutFile(client: any, info: HidInterfaceInfo) {
  const { via, definition } = await context(client, info);
  const name = (code: number) => viaKeycodeToLayoutName(code, via.protocolVersion);
  const keymap: number[][] = await client.readKeymap(definition.matrix, via.layerCount);
  const macros = (via.macroCount ?? 0) > 0 ? await client.readMacros() : null;
  const ids = encoderIds(definition);
  const encoders: [string, string][][] = Array.from({ length: ids.length ? ids[ids.length - 1] + 1 : 0 }, () => []);
  for (const id of ids) {
    for (let layer = 0; layer < via.layerCount; layer++) {
      encoders[id].push([name(await client.readEncoder(layer, id, false)), name(await client.readEncoder(layer, id, true))]);
    }
  }
  return JSON.stringify({
    name: definition.name,
    vendorProductId: info.vendorId * 65536 + info.productId,
    macros: macros ? macros.macros.map((bytes: number[]) => viaMacroToExpression(decodeViaMacro(bytes, via.protocolVersion), via.protocolVersion)) : [],
    layers: keymap.map((layer) => layer.map(name)),
    encoders,
  }, null, 2);
}

async function loadLayoutFile(client: any, info: HidInterfaceInfo, text: string) {
  const { via, definition } = await context(client, info);
  let file: any;
  try {
    file = JSON.parse(text);
  } catch {
    throw new Error("That file is not a VIA layout file.");
  }
  if (!file || !Array.isArray(file.layers) || file.layers.length === 0) throw new Error("That file is not a VIA layout file.");
  if (file.vendorProductId !== info.vendorId * 65536 + info.productId) throw new Error("That layout file is for a different keyboard.");
  const { rows, cols } = definition.matrix;
  const code = (entry: unknown) => {
    const found = typeof entry === "string" ? viaKeycodeFromLayoutName(entry, via.protocolVersion) : null;
    if (found === null) throw new Error(`The layout file has a key this app doesn't know: ${String(entry)}.`);
    return found;
  };
  const layers = file.layers.slice(0, via.layerCount).map((layer: unknown) => {
    if (!Array.isArray(layer) || layer.length !== rows * cols) throw new Error("The layout file's layers don't match this keyboard.");
    return layer.map(code);
  });
  const macros = (via.macroCount ?? 0) > 0 && Array.isArray(file.macros) && file.macros.length > 0 ? await client.readMacros() : null;
  let encoded: number[][] | null = null;
  if (macros) {
    if (file.macros.length !== macros.count) throw new Error("The layout file has a different number of macros.");
    encoded = file.macros.map((expression: unknown) => encodeViaMacro(parseViaMacroExpression(String(expression), via.protocolVersion), via.protocolVersion));
    joinViaMacros(encoded!, macros.bufferSize);
  }
  const ids = new Set(encoderIds(definition));
  const turns: { layer: number; id: number; clockwise: boolean; code: number }[] = [];
  for (const [id, perLayer] of (Array.isArray(file.encoders) ? file.encoders : []).entries()) {
    if (!ids.has(id) || !Array.isArray(perLayer)) continue;
    for (const [layer, pair] of perLayer.entries()) {
      if (layer >= via.layerCount || !Array.isArray(pair)) continue;
      turns.push({ layer, id, clockwise: false, code: code(pair[0]) }, { layer, id, clockwise: true, code: code(pair[1]) });
    }
  }
  await client.writeKeymap(layers, definition.matrix);
  if (encoded) await client.writeMacros(encoded);
  for (const turn of turns) await client.setEncoder(turn.layer, turn.id, turn.clockwise, turn.code);
}

export async function viaWrite(client: any, info: HidInterfaceInfo, id: string, value: unknown): Promise<string | null> {
  if (id === "via.file.save") return layoutFile(client, info);
  if (id === "via.file.load") {
    await loadLayoutFile(client, info, String(value));
    return null;
  }
  const layout = /^via\.layout\.(\d+)$/.exec(id);
  if (layout) {
    const { via, definition, choices } = await context(client, info);
    const index = Number(layout[1]);
    const label = definition.labels[index];
    if (label === undefined || via.layoutOptions == null) throw new RangeError("That layout option doesn't exist.");
    const next = [...choices];
    next[index] = typeof value === "boolean" ? Number(value) : Number(value);
    await client.setLayoutOptions(viaPackLayoutChoices(definition.labels, next));
    return null;
  }
  const { via, definition, choices, items } = await menuState(client, info);
  const item = items.find((entry) => `via.v.${valueKey(entry.ids)}` === id);
  if (!item) throw new Error("That setting isn't on this keyboard.");
  const control = item.control;
  const address = wire(item, via.protocolVersion);
  const legacy = address !== item.ids;
  let bytes: number[];
  let verify = true;
  if (control.type === "color") bytes = hexToHsv(String(value));
  else if (control.type === "toggle") bytes = viaNumberToBytes(value ? control.on : control.off, item.bytes);
  else if (control.type === "button") {
    bytes = viaNumberToBytes(control.value, item.bytes);
    verify = false;
  } else {
    const number = Number(value);
    if (!Number.isInteger(number)) throw new RangeError("That value is out of range.");
    if (control.type === "range" && (number < control.min || number > control.max)) throw new RangeError("That value is out of range.");
    bytes = viaNumberToBytes(number, item.bytes);
  }
  let confirmed: number[] = await client.setCustomValue(address, bytes, verify);
  if (verify && control.type === "range" && bytes.length === 1 && confirmed[0] !== bytes[0]) {
    const target = bytes[0]!;
    const retry = target + (target - confirmed[0]!);
    if (retry >= 0 && retry <= 0xff) {
      const second = await client.setCustomValue(address, [retry], true);
      confirmed = Math.abs(second[0]! - target) <= Math.abs(confirmed[0]! - target) ? second : await client.setCustomValue(address, bytes, true);
    }
  }
  await client.saveCustomChannel(item.ids[0]!, legacy);
  return null;
}

export const viaMacroPanel = (count: number, protocol: number) => ({
  slots: numbered(count, "Macro"),
  buttons: [],
  maxSteps: 128,
  modifiers: true,
  mouse: false,
  readable: true,
  warning: null,
  note: protocol >= VIA_MACRO_DELAY_PROTOCOL
    ? "Put a macro on a key from the Macros group on the Keys tab. Saving keeps it on the keyboard."
    : "Put a macro on a key from the Macros group on the Keys tab. This keyboard's firmware can't store pauses, so every delay must be 0.",
});

const usageOf = (key: string) => MODIFIERS[key] ?? hidUsage(key);

function toSteps(actions: ViaMacroAction[]): MacroStep[] {
  const steps: MacroStep[] = [];
  const press = (usage: number, down: boolean) => {
    if (usage >= 0xe4 && usage <= 0xe7) throw new Error("This macro uses a right-hand Ctrl, Shift, Alt or Win key, which this editor can't keep. Edit it in VIA.");
    steps.push({ key: nameOf(usage), down, delay: 0 });
  };
  for (const action of actions) {
    if (action.type === "delay") {
      if (!steps.length) steps.push({ key: PAUSE, down: false, delay: 0 });
      steps[steps.length - 1]!.delay += action.ms;
    } else if (action.type === "tap") {
      press(action.keycode, true);
      press(action.keycode, false);
    } else if (action.type === "down" || action.type === "up") {
      press(action.keycode, action.type === "down");
    } else if (action.type === "text") {
      for (const char of action.text) {
        const upper = char.toUpperCase();
        const shifted = /[A-Z]/.test(char);
        if (char === " ") {
          press(0x2c, true);
          press(0x2c, false);
          continue;
        }
        if (!/^[A-Z0-9]$/.test(upper)) throw new Error("This macro types text the app can't show, so it is left as it is.");
        if (shifted) press(MODIFIERS.Shift!, true);
        press(hidUsage(upper), true);
        press(hidUsage(upper), false);
        if (shifted) press(MODIFIERS.Shift!, false);
      }
    } else {
      throw new Error("This macro has a step this editor can't show, so it is left as it is. Edit it in VIA.");
    }
  }
  return steps;
}

export async function viaMacroOp(client: any, op: string, args: any): Promise<unknown> {
  const via = (await client.readStatus()).via;
  const macros = await client.readMacros();
  const slot = Number(args.slot) || 0;
  if (slot < 0 || slot >= macros.count) throw new RangeError("That macro doesn't exist.");
  if (op === "read") return toSteps(decodeViaMacro(macros.macros[slot] ?? [], via.protocolVersion));
  if (op !== "save") throw new Error(`Unknown macro operation ${op}`);
  const delays = via.protocolVersion >= VIA_MACRO_DELAY_PROTOCOL;
  const steps = args.steps as MacroStep[];
  if (!delays && steps.some((step) => step.delay > 0)) throw new RangeError("This keyboard's firmware can't store pauses. Set every delay to 0.");
  const actions: ViaMacroAction[] = [];
  for (const step of steps) {
    if (step.key !== PAUSE) actions.push({ type: step.down ? "down" : "up", keycode: usageOf(step.key) });
    for (let left = step.delay; left > 0; left -= VIA_MACRO_MAX_DELAY_MS) actions.push({ type: "delay", ms: Math.min(VIA_MACRO_MAX_DELAY_MS, left) });
  }
  const next = macros.macros.map((bytes: number[]) => [...bytes]);
  next[slot] = encodeViaMacro(actions, via.protocolVersion);
  joinViaMacros(next, macros.bufferSize);
  await client.writeMacros(next);
  return true;
}
