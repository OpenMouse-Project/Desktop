// MCHOSE keyboards: the backlight (effect, brightness, speed, direction, colour
// and a colour for every key), each key's actuation and rapid trigger, and the
// keyboard's settings, all for the active profile. Every change is read back by the driver before
// it is reported as made, and settings live on the keyboard at once.
//
// Only the main backlight is edited. A light box (side zone) is carried through
// untouched. Settings are edited in place and live on the keyboard at once.

import {
  MCHOSE_ADVANCED_SLOTS, MCHOSE_LAYER_COUNT, MCHOSE_LIGHT_OFF, MCHOSE_MAX_PROFILES, MCHOSE_SPEED_MAX,
  MCHOSE_MACRO_COUNT, MCHOSE_MACRO_MAX_DELAY_MS, MCHOSE_MACRO_MIN_DELAY_MS, MCHOSE_MACRO_MODE,
  MCHOSE_ACTION_TYPE, MCHOSE_MEDIA_NAMES, MCHOSE_MODIFIER, MCHOSE_MOUSE_NAMES, MCHOSE_SPECIAL_NAMES, MCHOSE_SYSTEM_NAMES, MCHOSE_USAGE_NAMES,
  mchoseActionFromValue, mchoseActionLabel, mchoseActionValue, mchoseDisplayProfileName, mchoseKeyAction, mchoseLayoutFromDefaults, mchoseMmToSteps, mchoseModel, mchoseRapidTriggerStep, mchoseStepsToMm,
  type MchoseAction, type MchoseKeyTravel, type MchoseMacro, type MchoseMacroStep, type MchoseKeyTravelUpdate, type MchoseLighting, type MchoseSettings,
} from "@openmouse/keyboard-protocol/mchose";

export const MCHOSE_FEATURES = { actuation: true, remap: true, lighting: true };

/**
 * What an effect's direction switch does, from sampling the live colours of an
 * Ace 68 V2 III: the first name is the keyboard's value 0, the second its
 * value 1. The spin has no direction that reads clearly from the colours
 * alone, so it is only called forward and reverse.
 */
const DIRECTIONS: Record<number, [string, string]> = {
  6: ["Left to right", "Right to left"],
  7: ["Top to bottom", "Bottom to top"],
  8: ["Outward", "Inward"],
  10: ["Forward", "Reverse"],
};

/** "Constant on", the effect a board returns to when it is switched on without a remembered one. */
const DEFAULT_EFFECT = 3;
/** The effect before the backlight was switched off, so switching it on again restores it. */
const beforeOff = new Map<string, number>();

const byte = (value: unknown): value is number => Number.isInteger(value) && (value as number) >= 0 && (value as number) <= 255;

async function load(client: any) {
  const model = mchoseModel(client.device.productId);
  if (!model) throw new Error("This MCHOSE keyboard has no lighting description.");
  const { activeProfile } = await client.readBase();
  const lighting: MchoseLighting = await client.readLighting(activeProfile);
  return { profile: activeProfile as number, lighting, model, memory: `${client.device.productId}:${activeProfile}` };
}

function describe(lighting: MchoseLighting, effects: readonly { value: number; name: string; speed: boolean; direction: boolean; color: boolean }[], memory: string) {
  const { main } = lighting;
  const on = main.effect !== MCHOSE_LIGHT_OFF;
  if (on) beforeOff.set(memory, main.effect);
  return {
    on,
    effect: on ? main.effect : beforeOff.get(memory) ?? DEFAULT_EFFECT,
    brightness: main.brightness,
    speed: main.speed,
    speedMax: MCHOSE_SPEED_MAX,
    direction: main.direction,
    rainbow: main.rainbow,
    rgb: [main.color.r, main.color.g, main.color.b],
    effects: effects.map((e) => ({
      value: e.value,
      name: e.name,
      speed: e.speed,
      direction: e.direction,
      colour: e.color,
      directions: e.direction ? DIRECTIONS[e.value] ?? ["Forward", "Reverse"] : null,
    })),
  };
}

async function readLights(client: any) {
  const { lighting, model, memory } = await load(client);
  return describe(lighting, model.effects.main, memory);
}

async function setLights(client: any, wanted: any) {
  const { profile, lighting, model, memory } = await load(client);
  const known = model.effects.main.some((effect) => effect.value === wanted.effect);
  const rgb: unknown[] = Array.isArray(wanted.rgb) ? wanted.rgb : [];
  if (!known || typeof wanted.on !== "boolean" || typeof wanted.rainbow !== "boolean"
    || !Number.isInteger(wanted.brightness) || wanted.brightness < 0 || wanted.brightness > 100
    || !Number.isInteger(wanted.speed) || wanted.speed < 0 || wanted.speed > MCHOSE_SPEED_MAX
    || ![0, 1].includes(wanted.direction) || rgb.length !== 3 || !rgb.every(byte)) {
    throw new RangeError("That lighting value is out of range.");
  }
  const [r, g, b] = rgb as number[];
  const main = {
    ...lighting.main,
    effect: wanted.on ? wanted.effect : MCHOSE_LIGHT_OFF,
    brightness: wanted.brightness,
    speed: wanted.speed,
    direction: wanted.direction,
    rainbow: wanted.rainbow,
    color: { r, g, b },
  };
  // The driver writes only what changed and compares the whole config on read-back.
  const confirmed: MchoseLighting = await client.setLighting(profile, { ...lighting, main });
  return describe(confirmed, model.effects.main, memory);
}

/** The effect that shows the per-key colours. */
const CUSTOM_EFFECT = 0;


/**
 * Every key with where it sits and its own colour, in the shape the keyboard
 * pages draw. `col` is the key's slot in the colour table, which is what a
 * colour is written to.
 */
async function readKeyColours(client: any) {
  const { profile, model } = await load(client);
  // The keyboard's own default keymap places each key, as the vendor app does.
  const layout = mchoseLayoutFromDefaults(await client.readDefaultKeymap(0), model.layout);
  const colours: { r: number; g: number; b: number }[] = await client.readKeyColors(profile);
  return {
    layer: 0,
    layers: 1,
    width: Math.max(...layout.map((key) => key.x + key.width)),
    keys: layout.map((key) => {
      const c = colours[key.index] ?? { r: 0, g: 0, b: 0 };
      return { row: key.row, col: key.index, x: key.x, y: key.row, w: key.width, label: key.label, colour: [c.r, c.g, c.b] };
    }),
    categories: [],
  };
}

/** Paints keys one colour. The Custom effect is the one that shows them, so it is switched to. */
async function setKeyColours(client: any, args: any) {
  const rgb: unknown[] = Array.isArray(args.rgb) ? args.rgb : [];
  const slots: unknown[] = Array.isArray(args.keys) ? args.keys : [];
  if (rgb.length !== 3 || !rgb.every(byte) || slots.length === 0 || !slots.every((slot) => Number.isInteger(slot) && (slot as number) >= 0 && (slot as number) < 128)) {
    throw new RangeError("Those keys or that colour can't be set.");
  }
  const { profile, lighting, model, memory } = await load(client);
  const [r, g, b] = rgb as number[];
  const written: { r: number; g: number; b: number }[] = await client.setKeyColors(
    profile,
    (slots as number[]).map((index) => ({ index, color: { r, g, b } })),
  );
  let shown = lighting;
  if (lighting.main.effect !== CUSTOM_EFFECT) {
    shown = await client.setLighting(profile, { ...lighting, main: { ...lighting.main, effect: CUSTOM_EFFECT } });
  }
  return {
    keys: (slots as number[]).map((col) => ({ col, colour: [written[col].r, written[col].g, written[col].b] })),
    lights: describe(shown, model.effects.main, memory),
  };
}

// --- Actuation and rapid trigger -------------------------------------------

/** The numbers the actuation page edits, in millimetres, with the keyboard's limits. */
const FIELDS = [
  { id: "travel", name: "Actuation point", hint: "How far a key goes down before it registers.", min: 0.1, max: 3.4 },
  { id: "rtPress", name: "Rapid trigger: press", hint: "How far back down it registers again.", min: 0.02, max: 3.4 },
  { id: "rtRelease", name: "Rapid trigger: release", hint: "How far up it lets go.", min: 0.02, max: 3.4 },
  { id: "deadPress", name: "Top dead zone", hint: "Travel at the top that does not count, so a light touch can't register.", min: 0, max: 0.5 },
  { id: "deadRelease", name: "Bottom dead zone", hint: "Travel at the bottom that does not count, so a key held down can't be missed.", min: 0, max: 0.5 },
] as const;

/** The key modes, as the vendor's trigger page names them (see MCHOSE_KEY_MODE in the driver). */
const MODES = [
  { value: 0, label: "Off" },
  { value: 1, label: "Quick trigger" },
  { value: 2, label: "Quick + rapid trigger" },
] as const;

/** A key's settings in millimetres, by the names the page uses. */
function travelMm(record: MchoseKeyTravel) {
  const press = mchoseRapidTriggerStep(record.pressPrecision).stepMm;
  const release = mchoseRapidTriggerStep(record.releasePrecision).stepMm;
  return {
    travel: mchoseStepsToMm(record.actuation),
    rtPress: mchoseStepsToMm(record.rapidTriggerPress, press),
    rtRelease: mchoseStepsToMm(record.rapidTriggerRelease, release),
    deadPress: mchoseStepsToMm(record.pressDeadzone),
    deadRelease: mchoseStepsToMm(record.releaseDeadzone),
    mode: record.keyMode,
  };
}

/** The layers of a profile, in the order the keyboard stores them. */
const LAYERS = ["Windows", "Windows Fn", "Mac", "Mac Fn"];

/** Functions that are safe to put on a key; the factory reset function is left out on purpose. */
const SPECIAL_HIDDEN = new Set([0x0800]);

/** What a key can be set to, grouped as the vendor's key mapping page groups them. */
function categories() {
  const entry = (action: MchoseAction, label: string) => ({ code: mchoseActionValue(action), label });
  const key = (usage: number) => entry(mchoseKeyAction(usage), MCHOSE_USAGE_NAMES[usage]);
  const named = (names: Readonly<Record<number, string>>, make: (code: number) => MchoseAction) =>
    Object.entries(names).map(([code, label]) => entry(make(Number(code)), label));
  const modifiers: [number, string][] = [
    [MCHOSE_MODIFIER.leftCtrl, "Ctrl"], [MCHOSE_MODIFIER.leftShift, "Shift"], [MCHOSE_MODIFIER.leftAlt, "Alt"], [MCHOSE_MODIFIER.leftWin, "Win"],
    [MCHOSE_MODIFIER.rightCtrl, "Right Ctrl"], [MCHOSE_MODIFIER.rightShift, "Right Shift"], [MCHOSE_MODIFIER.rightAlt, "Right Alt"], [MCHOSE_MODIFIER.rightWin, "Right Win"],
  ];
  return [
    { name: "Keys", keys: [entry({ type: MCHOSE_ACTION_TYPE.key, code1: 0, code2: 0 }, "Disabled"), ...Object.keys(MCHOSE_USAGE_NAMES).map((usage) => key(Number(usage)))] },
    { name: "Modifiers", keys: modifiers.map(([mask, label]) => entry({ type: MCHOSE_ACTION_TYPE.key, code1: mask, code2: 0 }, label)) },
    { name: "Mouse", keys: [
      ...named(MCHOSE_MOUSE_NAMES, (mask) => ({ type: MCHOSE_ACTION_TYPE.mouse, code1: mask, code2: 0 })),
      entry({ type: MCHOSE_ACTION_TYPE.wheel, code1: 0, code2: 1 }, "Wheel up"),
      entry({ type: MCHOSE_ACTION_TYPE.wheel, code1: 0, code2: 0xff }, "Wheel down"),
    ] },
    { name: "Media", keys: named(MCHOSE_MEDIA_NAMES, (usage) => ({ type: MCHOSE_ACTION_TYPE.media, code1: usage & 0xff, code2: usage >> 8 })) },
    { name: "System", keys: named(MCHOSE_SYSTEM_NAMES, (code) => ({ type: MCHOSE_ACTION_TYPE.system, code1: code, code2: 0 })) },
    { name: "Keyboard", keys: Object.entries(MCHOSE_SPECIAL_NAMES)
      .filter(([code]) => !SPECIAL_HIDDEN.has(Number(code)))
      .map(([code, label]) => entry({ type: MCHOSE_ACTION_TYPE.special, code1: Number(code) >> 8, code2: Number(code) & 0xff }, label)) },
    ...advancedCategories(),
  ];
}

/** Every key with where it sits, what it does on `layer`, and its actuation settings. */
async function readKeys(client: any, layerArg?: unknown) {
  const layer = Number.isInteger(layerArg) && (layerArg as number) >= 0 && (layerArg as number) < LAYERS.length ? (layerArg as number) : 0;
  const { profile, model } = await load(client);
  const layout = mchoseLayoutFromDefaults(await client.readDefaultKeymap(0), model.layout);
  const travel: MchoseKeyTravel[] = await client.readKeyTravel(profile);
  const now: MchoseAction[] = await client.readKeymap(profile, layer);
  const factory: MchoseAction[] = await client.readDefaultKeymap(layer);
  const tables = await client.readAdvancedKeys(profile);
  const name = (action: MchoseAction) => describeSlot(action, tables) ?? mchoseActionLabel(action) ?? "?";
  return {
    layer,
    layers: LAYERS.length,
    layerNames: LAYERS,
    width: Math.max(...layout.map((key) => key.x + key.width)),
    // Changes are in the keyboard's profile as soon as they are made.
    stored: true,
    fields: FIELDS,
    modes: MODES,
    categories: categories(),
    keys: layout.map((key) => ({
      row: key.row,
      col: key.index,
      x: key.x,
      y: key.row,
      w: key.width,
      code: mchoseActionValue(now[key.index]),
      label: name(now[key.index]),
      standard: mchoseActionValue(factory[key.index]),
      standardLabel: name(factory[key.index]),
      actuation: travelMm(travel[key.index]),
    })),
  };
}

/** Puts an action on a key of one layer; the driver reads the layer back. */
async function setKey(client: any, args: any) {
  const { layer, col, code } = args;
  if (![layer, col, code].every(Number.isInteger) || layer < 0 || layer >= LAYERS.length || col < 0 || col >= 128 || code < 0 || code > 0xffffff) {
    throw new RangeError("That key can't be assigned.");
  }
  const action = mchoseActionFromValue(code);
  if (action.type === VIRTUAL_TOGGLE || action.type === VIRTUAL_MOD_TAP) {
    const { profile } = await load(client);
    // A mod-tap key keeps doing what it did when it is tapped; a key already using a slot falls back to its factory action.
    const now: MchoseAction[] = await client.readKeymap(profile, layer);
    const plain = (a: MchoseAction) => a.type !== MCHOSE_ACTION_TYPE.toggle && a.type !== MCHOSE_ACTION_TYPE.modTap && a.type !== MCHOSE_ACTION_TYPE.dks && ![0x92, 0x93, 0x94, 0x95].includes(a.type);
    const tap = plain(now[col]) ? now[col] : (await client.readDefaultKeymap(layer))[col];
    await detachPair(client, profile, layer, col, now[col]);
    const written = await setSlotKey(client, profile, layer, col, action, tap);
    const tables = await client.readAdvancedKeys(profile);
    return { row: args.row ?? 0, col, code: mchoseActionValue(written), label: describeSlot(written, tables) ?? mchoseActionLabel(written) ?? "?" };
  }
  const known = action.type === MCHOSE_ACTION_TYPE.key || mchoseActionLabel(action) !== null;
  if (!known) throw new RangeError("That action is not one this keyboard offers.");
  const { profile } = await load(client);
  await detachPair(client, profile, layer, col, (await client.readKeymap(profile, layer))[col]);
  const written: MchoseAction[] = await client.setKeymap(profile, layer, [{ index: col, action }]);
  // A key that used a toggle or mod-tap slot has just left it.
  await freeUnusedSlots(client, profile);
  return { row: args.row ?? 0, col, code: mchoseActionValue(written[col]), label: mchoseActionLabel(written[col]) ?? "?" };
}

/** Changes the given fields on each key, keeping the rest as the keyboard has them. */
async function setActuation(client: any, args: any) {
  const keys: unknown[] = Array.isArray(args.keys) ? args.keys : [];
  const patch: Record<string, number> = args.patch ?? {};
  const known = new Set<string>([...FIELDS.map((f) => f.id), "mode"]);
  if (keys.length === 0 || Object.keys(patch).length === 0 || Object.keys(patch).some((name) => !known.has(name) || !Number.isFinite(patch[name]))
    || !keys.every((key) => Array.isArray(key) && Number.isInteger(key[1]) && key[1] >= 0 && key[1] < 128)) {
    throw new RangeError("Those keys or values can't be set.");
  }
  for (const field of FIELDS) {
    const value = patch[field.id];
    if (value !== undefined && (value < field.min - 1e-9 || value > field.max + 1e-9)) throw new RangeError(`${field.name} must be ${field.min} to ${field.max} mm.`);
  }
  if (patch.mode !== undefined && !MODES.some((mode) => mode.value === patch.mode)) throw new RangeError("That trigger mode does not exist.");
  const { profile } = await load(client);
  const before: MchoseKeyTravel[] = await client.readKeyTravel(profile);
  for (const [field, precision] of [["rtPress", "pressPrecision"], ["rtRelease", "releasePrecision"]] as const) {
    if (patch[field] === undefined) continue;
    const most = Math.min(...(keys as [number, number][]).map(([, index]) => {
      const step = mchoseRapidTriggerStep(before[index][precision]);
      return step.max * step.stepMm;
    }));
    if (patch[field] > most + 1e-9) throw new RangeError(`Rapid trigger on these keys goes up to ${most} mm.`);
  }
  const updates: MchoseKeyTravelUpdate[] = (keys as [number, number][]).map(([, index]) => {
    const record = before[index];
    const update: MchoseKeyTravelUpdate = { index };
    // Distances are written in the key's own steps; its precision is kept.
    if (patch.travel !== undefined) update.actuation = mchoseMmToSteps(patch.travel);
    if (patch.rtPress !== undefined) update.rapidTriggerPress = mchoseMmToSteps(patch.rtPress, mchoseRapidTriggerStep(record.pressPrecision).stepMm);
    if (patch.rtRelease !== undefined) update.rapidTriggerRelease = mchoseMmToSteps(patch.rtRelease, mchoseRapidTriggerStep(record.releasePrecision).stepMm);
    if (patch.deadPress !== undefined) update.pressDeadzone = mchoseMmToSteps(patch.deadPress);
    if (patch.deadRelease !== undefined) update.releaseDeadzone = mchoseMmToSteps(patch.deadRelease);
    if (patch.mode !== undefined) update.keyMode = patch.mode;
    return update;
  });
  // The driver checks every value against the vendor's limits and reads the whole table back.
  const now: MchoseKeyTravel[] = await client.setKeyTravel(profile, updates);
  // An older driver ignores a key mode it does not know and would report success.
  if (patch.mode !== undefined && updates.some(({ index }) => now[index].keyMode !== patch.mode)) {
    throw new Error("This version of the keyboard library can't set that trigger mode.");
  }
  return updates.map(({ index }, i) => ({ row: (keys as [number, number][])[i][0], col: index, actuation: travelMm(now[index]) }));
}

// Toggle keys, mod-tap keys and macros for the MCHOSE keyboards. The key picker offers them as ordinary
// entries; the keyboard keeps their details in slot tables, so setting one picks a slot, writes it, and
// frees slots no key uses any more.

/** Entries that stand for a toggle or mod-tap key before a slot is chosen; never stored on the keyboard. */
const VIRTUAL_TOGGLE = 0xe1;
const VIRTUAL_MOD_TAP = 0xe2;

/** Hold time of a mod-tap key, in the keyboard's 10 ms steps. */
const MOD_TAP_HOLD_STEPS = 20;

const HOLDS: [number, string][] = [
  [MCHOSE_MODIFIER.leftCtrl, "Ctrl"], [MCHOSE_MODIFIER.leftShift, "Shift"], [MCHOSE_MODIFIER.leftAlt, "Alt"], [MCHOSE_MODIFIER.leftWin, "Win"],
];

const TOGGLE_KEYS = [...Array.from({ length: 26 }, (_, i) => 0x04 + i), 0x2c, 0x28, 0x2b, 0x29];

const entry = (type: number, code1: number, code2: number, label: string) => ({ code: mchoseActionValue({ type, code1, code2 }), label });

/** The extra picker categories. */
function advancedCategories() {
  return [
    { name: "Macros", keys: Array.from({ length: MCHOSE_MACRO_COUNT }, (_, n) => entry(MCHOSE_ACTION_TYPE.macro, n, 0, `Macro ${n + 1}`)) },
    { name: "Toggle", keys: [
      ...HOLDS.map(([mask, label]) => entry(VIRTUAL_TOGGLE, mask, 0, `Toggle ${label}`)),
      ...TOGGLE_KEYS.map((usage) => entry(VIRTUAL_TOGGLE, 0, usage, `Toggle ${MCHOSE_USAGE_NAMES[usage]}`)),
    ] },
    { name: "Hold for modifier", keys: HOLDS.map(([mask, label]) => entry(VIRTUAL_MOD_TAP, mask, 0, `Tap: key, hold: ${label}`)) },
  ];
}

/** The text to show for a key that uses a slot. */
function describeSlot(action: MchoseAction, tables: { modTap: { tap: MchoseAction; hold: MchoseAction }[]; toggle: MchoseAction[] }): string | null {
  const name = (a: MchoseAction) => mchoseActionLabel(a) ?? "?";
  if (action.type === MCHOSE_ACTION_TYPE.toggle) return `Toggle ${name(tables.toggle[action.code1] ?? { type: 0, code1: 0, code2: 0 })}`;
  if (action.type === MCHOSE_ACTION_TYPE.modTap) {
    const slot = tables.modTap[action.code1];
    return slot ? `${name(slot.tap)} · hold ${name(slot.hold)}` : "Mod-tap";
  }
  return null;
}

const same = (a: MchoseAction, b: MchoseAction) => a.type === b.type && a.code1 === b.code1 && a.code2 === b.code2;
const empty = (a: MchoseAction) => a.type === 0 && a.code1 === 0 && a.code2 === 0;

/**
 * Sets a toggle or mod-tap key: writes its slot, then the key. Returns the action stored on the key.
 * `tap` is what a mod-tap key does when tapped (what the key did before).
 */
async function setSlotKey(client: any, profile: number, layer: number, col: number, virtual: MchoseAction, tap: MchoseAction): Promise<MchoseAction> {
  const tables = await client.readAdvancedKeys(profile);
  if (virtual.type === VIRTUAL_TOGGLE) {
    const target = mchoseKeyAction(virtual.code2, virtual.code1);
    let slot = tables.toggle.findIndex((a: MchoseAction) => same(a, target));
    if (slot < 0) {
      slot = tables.toggle.findIndex(empty);
      if (slot < 0) throw new RangeError(`All ${MCHOSE_ADVANCED_SLOTS} toggle slots are in use.`);
      await client.setToggle(profile, slot, target);
    }
    const layerNow: MchoseAction[] = await client.setKeymap(profile, layer, [{ index: col, action: { type: MCHOSE_ACTION_TYPE.toggle, code1: slot, code2: 0 } }]);
    await freeUnusedSlots(client, profile);
    return layerNow[col];
  }
  // Mod-tap: the tap action keeps working; the hold is the modifier.
  const hold = mchoseKeyAction(0, virtual.code1);
  const entryWanted = { tap, hold };
  let slot = tables.modTap.findIndex((m: any) => same(m.tap, tap) && same(m.hold, hold));
  if (slot < 0) {
    slot = tables.modTap.findIndex((m: any) => empty(m.tap) && empty(m.hold));
    if (slot < 0) throw new RangeError(`All ${MCHOSE_ADVANCED_SLOTS} mod-tap slots are in use.`);
    await client.setModTap(profile, slot, entryWanted);
  }
  const layerNow: MchoseAction[] = await client.setKeymap(profile, layer, [{ index: col, action: { type: MCHOSE_ACTION_TYPE.modTap, code1: slot, code2: MOD_TAP_HOLD_STEPS } }]);
  await freeUnusedSlots(client, profile);
  return layerNow[col];
}

/** Clears toggle and mod-tap slots that no key on any layer of the profile points at. */
async function freeUnusedSlots(client: any, profile: number): Promise<void> {
  const used = { toggle: new Set<number>(), modTap: new Set<number>() };
  for (let layer = 0; layer < MCHOSE_LAYER_COUNT; layer += 1) {
    const keys: MchoseAction[] = await client.readKeymap(profile, layer);
    for (const a of keys) {
      if (a.type === MCHOSE_ACTION_TYPE.toggle) used.toggle.add(a.code1);
      // Snap, SOCD and layer-tap keys share the mod-tap table.
      if ([0x92, 0x93, 0x94, 0x95].includes(a.type)) used.modTap.add(a.code1);
    }
  }
  const tables = await client.readAdvancedKeys(profile);
  for (let slot = 0; slot < MCHOSE_ADVANCED_SLOTS; slot += 1) {
    if (!used.toggle.has(slot) && !empty(tables.toggle[slot])) await client.clearSlot(profile, "toggle", slot);
    if (!used.modTap.has(slot) && !(empty(tables.modTap[slot].tap) && empty(tables.modTap[slot].hold))) await client.clearSlot(profile, "modTap", slot);
  }
}

// --- Macros ----------------------------------------------------------------

const tokenName = (name: string) => name.replace(/\s+/g, "");
const NAME_TO_USAGE = new Map<string, number>(Object.entries(MCHOSE_USAGE_NAMES).map(([usage, name]) => [tokenName(name).toLowerCase(), Number(usage)]));
const MODIFIER_USAGES: Record<string, number> = { ctrl: 0xe0, shift: 0xe1, alt: 0xe2, win: 0xe3 };
const MOUSE: Record<string, number> = { lmb: 1, rmb: 2, mmb: 4 };

function codeOf(token: string): { kind: "key" | "mouse"; code: number } {
  const name = token.toLowerCase();
  if (name in MOUSE) return { kind: "mouse", code: MOUSE[name] };
  const code = MODIFIER_USAGES[name] ?? NAME_TO_USAGE.get(name);
  if (code === undefined) throw new RangeError(`Unknown key "${token}" in the macro.`);
  return { kind: "key", code };
}

/**
 * Macro text: `+A` presses a key, `-A` releases it, `A` taps it, a bare number waits that many milliseconds.
 * Keys are named as on the key picker (A, Enter, Space, Ctrl, Shift…); `LMB`, `RMB`, `MMB` are mouse buttons.
 */
function parseMacro(text: string): MchoseMacroStep[] {
  const steps: MchoseMacroStep[] = [];
  for (const token of text.split(/\s+/).filter(Boolean)) {
    if (/^\d+$/.test(token)) {
      const ms = Number(token);
      if (ms < MCHOSE_MACRO_MIN_DELAY_MS || ms > MCHOSE_MACRO_MAX_DELAY_MS) throw new RangeError(`A wait must be ${MCHOSE_MACRO_MIN_DELAY_MS} to ${MCHOSE_MACRO_MAX_DELAY_MS} ms.`);
      if (steps.length === 0) throw new RangeError("Start the macro with a key, not a wait.");
      const last = steps[steps.length - 1];
      if (last.delayMs + ms > MCHOSE_MACRO_MAX_DELAY_MS) throw new RangeError(`A wait must be ${MCHOSE_MACRO_MIN_DELAY_MS} to ${MCHOSE_MACRO_MAX_DELAY_MS} ms.`);
      last.delayMs += ms;
      continue;
    }
    const sign = token[0] === "+" || token[0] === "-" ? token[0] : "";
    const target = codeOf(sign ? token.slice(1) : token);
    if (sign === "") {
      steps.push({ ...target, down: true, delayMs: 0 }, { ...target, down: false, delayMs: 0 });
    } else {
      steps.push({ ...target, down: sign === "+", delayMs: 0 });
    }
  }
  if (steps.length > 200) throw new RangeError("A macro can have at most 200 steps.");
  return steps;
}

const nameOf = (step: MchoseMacroStep): string => {
  if (step.kind === "mouse") return Object.entries(MOUSE).find(([, bit]) => bit === step.code)?.[0].toUpperCase() ?? `Button${step.code}`;
  const modifier = Object.entries(MODIFIER_USAGES).find(([, code]) => code === step.code)?.[0];
  if (modifier) return modifier[0].toUpperCase() + modifier.slice(1);
  return tokenName(MCHOSE_USAGE_NAMES[step.code] ?? `Key${step.code}`);
};

const tapSafe = (name: string) => !/^\d+$/.test(name) && name[0] !== "+" && name[0] !== "-";

/** The macro as text, folding press-and-release pairs into one tap. */
function formatMacro(steps: readonly MchoseMacroStep[]): string {
  const out: string[] = [];
  for (let i = 0; i < steps.length; i += 1) {
    const step = steps[i];
    const next = steps[i + 1];
    const tapped = step.down && step.delayMs === 0 && next && !next.down && next.kind === step.kind && next.code === step.code && tapSafe(nameOf(step));
    out.push(tapped ? nameOf(step) : `${step.down ? "+" : "-"}${nameOf(step)}`);
    const wait = tapped ? next.delayMs : step.delayMs;
    if (tapped) i += 1;
    if (wait > 0) out.push(String(wait));
  }
  return out.join(" ");
}

const MACRO_MODES = [
  { value: MCHOSE_MACRO_MODE.once, label: "Play once" },
  { value: MCHOSE_MACRO_MODE.whileHeld, label: "Repeat while held" },
  { value: MCHOSE_MACRO_MODE.toggle, label: "Repeat until pressed again" },
];

// --- Opposing-key pairs ----------------------------------------------------

/** Key pairs offered, by HID usage: each pair can use SOCD or rapid snap. */
const PAIRS = [
  { id: "wasd-ad", label: "A / D", a: 0x04, b: 0x07 },
  { id: "wasd-ws", label: "W / S", a: 0x1a, b: 0x16 },
  { id: "arrows-lr", label: "Left / Right arrow", a: 0x50, b: 0x4f },
  { id: "arrows-ud", label: "Up / Down arrow", a: 0x52, b: 0x51 },
];

/** Option values: -1 off, 0-3 SOCD rule, 10 rapid snap. */
const PAIR_OFF = -1;
const PAIR_SNAP = 10;
const PAIR_OPTIONS = [
  { value: PAIR_OFF, label: "Off" },
  { value: 0, label: "SOCD: last pressed wins" },
  { value: 1, label: "SOCD: first key wins" },
  { value: 2, label: "SOCD: second key wins" },
  { value: 3, label: "SOCD: neither" },
  { value: PAIR_SNAP, label: "Rapid snap" },
];

/** Layers a pair is applied to: the Windows and the Mac base layer. */
const PAIR_LAYERS = [0, 2];

const MIRROR = (rule: number) => (rule === 1 ? 2 : rule === 2 ? 1 : rule);

/** Matrix index of the key whose factory action on `layer` is this usage. */
async function colOf(client: any, layer: number, usage: number): Promise<number> {
  const factory: MchoseAction[] = await client.readDefaultKeymap(layer);
  const col = factory.findIndex((a) => a.type === MCHOSE_ACTION_TYPE.key && a.code1 === 0 && a.code2 === usage);
  if (col < 0) throw new RangeError("This keyboard layout has no such key.");
  return col;
}

/** The pair settings, as option values, read from the Windows layer. */
async function readPairs(client: any, profile: number): Promise<Record<string, number>> {
  const keymap: MchoseAction[] = await client.readKeymap(profile, PAIR_LAYERS[0]);
  const travel = await client.readKeyTravel(profile);
  const out: Record<string, number> = {};
  for (const pair of PAIRS) {
    const col = await colOf(client, PAIR_LAYERS[0], pair.a);
    const action = keymap[col];
    out[pair.id] = action.type === 0x93 ? PAIR_SNAP : action.type === 0x94 ? travel[col].priority : PAIR_OFF;
  }
  return out;
}

/** Sets a pair on both base layers; the keys' slots are written first and freed afterwards if unused. */
async function setPair(client: any, profile: number, pairId: string, option: number): Promise<void> {
  const pair = PAIRS.find((p) => p.id === pairId);
  if (!pair) throw new RangeError("That key pair does not exist.");
  if (option !== PAIR_OFF && option !== PAIR_SNAP && !(Number.isInteger(option) && option >= 0 && option <= 3)) throw new RangeError("Pick how the pair behaves.");
  const plans = new Map<number, { slotA: number; slotB: number }>();
  if (option !== PAIR_OFF) {
    const tables = await client.readAdvancedKeys(profile);
    const claimed = new Set<number>();
    const slotFor = (keymap: MchoseAction[], col: number): number => {
      const now = keymap[col];
      if ((now.type === 0x93 || now.type === 0x94) && !claimed.has(now.code1)) return now.code1;
      for (let s = 0; s < MCHOSE_ADVANCED_SLOTS; s += 1) {
        if (!claimed.has(s) && empty(tables.modTap[s].tap) && empty(tables.modTap[s].hold)) return s;
      }
      throw new RangeError("All mod-tap slots are in use.");
    };
    for (const layer of PAIR_LAYERS) {
      const keymap: MchoseAction[] = await client.readKeymap(profile, layer);
      const slotA = slotFor(keymap, await colOf(client, layer, pair.a));
      claimed.add(slotA);
      const slotB = slotFor(keymap, await colOf(client, layer, pair.b));
      claimed.add(slotB);
      plans.set(layer, { slotA, slotB });
    }
  }
  for (const layer of PAIR_LAYERS) {
    const colA = await colOf(client, layer, pair.a);
    const colB = await colOf(client, layer, pair.b);
    const factory: MchoseAction[] = await client.readDefaultKeymap(layer);
    const plainA = factory[colA];
    const plainB = factory[colB];
    if (option === PAIR_OFF) {
      await client.setKeymap(profile, layer, [{ index: colA, action: plainA }, { index: colB, action: plainB }]);
      continue;
    }
    const { slotA, slotB } = plans.get(layer)!;
    await client.setModTap(profile, slotA, { tap: plainA, hold: plainB });
    await client.setModTap(profile, slotB, { tap: plainB, hold: plainA });
    const type = option === PAIR_SNAP ? 0x93 : 0x94;
    await client.setKeymap(profile, layer, [
      { index: colA, action: { type, code1: slotA, code2: colB } },
      { index: colB, action: { type, code1: slotB, code2: colA } },
    ]);
  }
  // The rule lives on the keys' travel records, the same for both layers.
  const colA = await colOf(client, PAIR_LAYERS[0], pair.a);
  const colB = await colOf(client, PAIR_LAYERS[0], pair.b);
  const rule = option >= 0 && option <= 3 ? option : 0;
  await client.setKeyTravel(profile, [{ index: colA, priority: rule }, { index: colB, priority: MIRROR(rule) }]);
  await freeUnusedSlots(client, profile);
}

async function detachPair(client: any, profile: number, layer: number, col: number, action: MchoseAction): Promise<void> {
  if (action.type !== 0x93 && action.type !== 0x94) return;
  for (const pair of PAIRS) {
    if (col === await colOf(client, layer, pair.a) || col === await colOf(client, layer, pair.b)) {
      await setPair(client, profile, pair.id, PAIR_OFF);
      return;
    }
  }
}

// --- Calibration -----------------------------------------------------------

/** Progress of a calibration this session started: reports are collected while it runs. */
const calibration: { stop: (() => void) | null; seen: Map<string, string>; total: number; client: any; profile: number } =
  { stop: null, seen: new Map(), total: 0, client: null, profile: 0 };

function endCalibrationSession(): void {
  calibration.stop?.();
  calibration.stop = null;
  const client = calibration.client;
  calibration.client = null;
  if (client) {
    client.keepOpen = false;
    client.close().catch(() => undefined);
  }
}

const sameKeyboard = (a: any, b: any) => a?.device?.vendorId === b?.device?.vendorId && a?.device?.productId === b?.device?.productId;

const reportKey = (r: { type: number; code1: number; code2: number }) => `${r.type}:${r.code1}:${r.code2}`;

/** The calibration control as it stands now; needs no traffic to the keyboard, so it can be asked often. */
function calibrationStatus() {
  const running = calibration.stop !== null;
  const done = [...calibration.seen.values()].filter((state) => state === "done").length;
  const waiting = [...calibration.seen.values()].filter((state) => state === "pending").length;
  return {
    id: "mchose.kb.calibrate",
    label: "Calibrate keys",
    kind: "choice",
    current: -1,
    options: [{ value: -1, label: running ? `Running: ${done} of ${calibration.total} keys done${waiting ? `, ${waiting} pressed once` : ""}` : "Choose…" },
      ...(running ? [{ value: 1, label: "Finish" }, { value: 2, label: "Start over" }] : [{ value: 0, label: "Start" }])],
    description: "Start, then press every key all the way down twice (the key lights go blue, then green), then Finish. Don't touch settings while it runs.",
  };
}

const calibrationControl = async (_client: unknown, _profile: number) => calibrationStatus();

/** Starts, restarts or ends calibration of the active profile. */
async function runCalibration(client: any, profile: number, step: number): Promise<void> {
  if (step === 0) {
    if (calibration.stop) throw new RangeError("A calibration is already running.");
    try {
      await client.setDebugMode(profile, true);
      const factory: MchoseAction[] = await client.readDefaultKeymap(0);
      calibration.total = factory.filter((a) => a.type !== 0 && !(a.type === MCHOSE_ACTION_TYPE.key && a.code1 === 0 && a.code2 === 0)).length;
      calibration.seen.clear();
      client.keepOpen = true;
      calibration.client = client;
      calibration.profile = profile;
      calibration.stop = client.onKeyReport((r: { type: number; code1: number; code2: number; calibration: string }) => {
        if (r.calibration !== "none") calibration.seen.set(reportKey(r), r.calibration);
      });
      await client.calibrate("start");
    } catch (error) {
      await client.calibrate("end").catch(() => undefined);
      await client.setDebugMode(profile, false).catch(() => undefined);
      endCalibrationSession();
      throw error;
    }
  } else if (step === 2) {
    if (!calibration.stop) throw new RangeError("No calibration is running.");
    if (!sameKeyboard(client, calibration.client)) throw new RangeError("The calibration is running on another keyboard.");
    calibration.seen.clear();
    await calibration.client.calibrate("restart");
  } else if (step === 1) {
    if (!calibration.stop) throw new RangeError("No calibration is running.");
    if (!sameKeyboard(client, calibration.client)) throw new RangeError("The calibration is running on another keyboard.");
    const { client: running, profile: started } = calibration;
    try {
      await running.calibrate("end");
      await running.setDebugMode(started, false);
    } catch {
      await client.calibrate("end");
      await client.setDebugMode(started, false);
    } finally {
      endCalibrationSession();
    }
  } else {
    throw new RangeError("Pick what to do.");
  }
}

// --- Saved profiles --------------------------------------------------------

type Files = (action: string, name: string, text: string) => string;
const files = (): Files | null => (globalThis as any).__host?.profileFiles ?? null;

function fileCall(action: string, name = "", text = ""): any {
  const call = files();
  if (!call) throw new Error("Saved profiles are not available here.");
  const answer = JSON.parse(call(action, name, text));
  if (answer.error) throw new Error(answer.error);
  return answer.ok;
}

/** The saved profile controls: a name to save the active profile under, and the saved ones to load. */
function savedProfileControls(): object[] {
  if (!files()) return [];
  let names: string[] = [];
  try { names = fileCall("list"); } catch { /* an unreadable folder just lists nothing */ }
  return [
    { id: "mchose.kb.saveprofile", label: "Save profile as", kind: "text", current: "",
      description: "Saves the active profile's settings, lighting, keys and actuation to a file; macros and the name are not included. Type a name." },
    ...(names.length > 0 ? [{
      id: "mchose.kb.loadprofile", label: "Load saved profile", kind: "choice", current: "",
      options: [{ value: "", label: "Choose…" }, ...names.map((name) => ({ value: name, label: name }))],
      description: "Replaces the active profile's contents with a saved one.",
    }] : []),
  ];
}

async function saveProfileFile(client: any, profile: number, name: unknown): Promise<void> {
  if (typeof name !== "string" || name.trim() === "") throw new RangeError("Type a name for the saved profile.");
  const snapshot = await client.exportProfile(profile);
  fileCall("save", name.trim(), JSON.stringify({ productId: client.device.productId, snapshot }));
}

async function loadProfileFile(client: any, profile: number, name: unknown): Promise<void> {
  if (name === "") return;
  if (typeof name !== "string") throw new RangeError("Pick a saved profile.");
  let saved: any;
  try { saved = JSON.parse(fileCall("load", name)); } catch (error) {
    throw error instanceof SyntaxError ? new RangeError("That profile file is damaged.") : error;
  }
  if (saved?.productId !== client.device.productId) throw new RangeError("That profile was saved from a different keyboard model.");
  await client.importProfile(profile, saved.snapshot);
}

// --- Settings --------------------------------------------------------------

const PREFIX = "mchose.kb.";
export const isMchoseKeyboardControl = (action: string) => action.startsWith(`control:${PREFIX}`);

const toggle = (id: string, label: string, current: boolean, description?: string) => ({ id: PREFIX + id, label, kind: "toggle", current, description });
const choice = (id: string, label: string, current: number, options: { value: number; label: string }[], description?: string) =>
  ({ id: PREFIX + id, label, kind: "choice", current, options, description });

/** Settings that are one field of the keyboard's settings block. */
const SETTINGS: Record<string, { field: keyof MchoseSettings; type: "boolean" | "number"; max?: number }> = {
  scan: { field: "scanRateRaw", type: "number", max: 3 },
  debounce: { field: "debounce", type: "boolean" },
  stability: { field: "bottomRapidTrigger", type: "boolean" },
  check: { field: "travelCheck", type: "boolean" },
  berserk: { field: "tachyonMode", type: "boolean" },
  rtsmart: { field: "rtSmart", type: "number", max: 15 },
  lockwin: { field: "lockWin", type: "boolean" },
  lockalttab: { field: "lockAltTab", type: "boolean" },
  lockaltf4: { field: "lockAltF4", type: "boolean" },
  mac: { field: "macMode", type: "boolean" },
  sleep: { field: "sleepEnabled", type: "boolean" },
  sleeptime: { field: "sleepTime", type: "number", max: 255 },
};

/** The name to show: the user's own, or "Profile N" where the vendor app left a code. */
const profileName = (name: string | null | undefined, index: number): string =>
  mchoseDisplayProfileName(name ?? null) ?? `Profile ${index + 1}`;

/** Longest profile name the vendor app accepts. */
const NAME_LENGTH = 15;

const text = (id: string, label: string, current: string, description?: string) => ({ id: PREFIX + id, label, kind: "text", current, description });

/** Sleep delays offered, in the keyboard's 30-second steps; the current one is always among them. */
const SLEEP_MINUTES = [1, 2, 5, 10, 30, 60];

export async function mchoseSections(client: any) {
  const { activeProfile, profileCount, order } = await client.readBase();
  const [settings, names]: [MchoseSettings, (string | null)[]] = await Promise.all([
    client.readSettings(activeProfile),
    client.readProfileNames().catch(() => []),
  ]);
  const macros: MchoseMacro[] = await client.readMacros().catch(() => []);
  // Every macro in use, then one empty slot to start the next.
  const used = macros.map((m, i) => (m.steps.length > 0 ? i : -1)).filter((i) => i >= 0);
  const shown = [...used, ...(used.length < macros.length ? [macros.findIndex((m) => m.steps.length === 0)] : [])].filter((i) => i >= 0);
  const macroControls = shown.flatMap((i) => [
    text(`macro.${i}`, `Macro ${i + 1}`, formatMacro(macros[i].steps), i === shown[shown.length - 1] && macros[i].steps.length === 0
      ? "Keys by name: +Ctrl presses, -Ctrl releases, A taps, a number waits that many ms. Example: +Ctrl C -Ctrl 50 Enter. Empty removes the macro."
      : "Empty removes the macro."),
    choice(`macromode.${i}`, `Macro ${i + 1} plays`, macros[i].mode, MACRO_MODES.some((m) => m.value === macros[i].mode) ? MACRO_MODES : [...MACRO_MODES, { value: macros[i].mode, label: "Custom" }]),
  ]);
  const pairs = await readPairs(client, activeProfile);
  const saved = savedProfileControls();
  const sleeps = new Set<number>([...SLEEP_MINUTES.map((m) => m * 2), settings.sleepTime]);
  const others = (order as number[]).slice(0, profileCount)
    .filter((slot) => slot !== activeProfile)
    .map((slot) => ({ value: slot, label: profileName(names[slot], slot) }));
  return [
    { title: "Profile", controls: [
      choice("profile", "Active profile", activeProfile,
        (order as number[]).slice(0, profileCount).map((slot) => ({ value: slot, label: profileName(names[slot], slot) })),
        "Each profile keeps its own lighting, actuation and settings."),
      text("name", "Profile name", profileName(names[activeProfile], activeProfile), `Up to ${NAME_LENGTH} characters.`),
      ...(profileCount < MCHOSE_MAX_PROFILES ? [
        text("newprofile", "New profile", "", `Type a name to add a copy of the active profile (up to ${MCHOSE_MAX_PROFILES} on the keyboard).`),
      ] : []),
      ...(others.length > 0 ? [
        choice("deleteprofile", "Delete profile", -1, [{ value: -1, label: "Choose…" }, ...others],
          "Removes another profile from the keyboard. The active profile stays."),
        choice("resetprofile", "Reset profile", -1, [{ value: -1, label: "Choose…" }, ...others],
          "Sets another profile back to the factory settings. The keyboard restarts."),
      ] : []),
    ] },
    { title: "Opposing keys", controls: PAIRS.map((pair) =>
      choice(`pair.${pair.id}`, pair.label, pairs[pair.id], PAIR_OPTIONS,
        "SOCD decides what happens when both keys are held; rapid snap releases the first the moment the second goes down.")) },
    ...(saved.length ? [{ title: "Saved profiles", controls: saved }] : []),
    { title: "Calibration", controls: [await calibrationControl(client, activeProfile)] },
    { title: "Macros", controls: macroControls },
    { title: "Performance", controls: [
      choice("scan", "Key scan rate", settings.scanRateRaw, [0, 1, 2, 3].map((n) => ({ value: n, label: `${[1, 2, 4, 8][n]} kHz` })),
        "How often the keyboard checks its keys."),
      toggle("debounce", "Debounce optimisation", settings.debounce),
      toggle("stability", "Stability mode", settings.bottomRapidTrigger),
      toggle("check", "Travel self-check", settings.travelCheck),
    ] },
    { title: "Rapid trigger", controls: [
      choice("rtsmart", "Smart rapid trigger", settings.rtSmart,
        Array.from({ length: 16 }, (_, n) => ({ value: n, label: n === 0 ? "Off" : String(n) }))),
      toggle("berserk", "Berserk mode", settings.tachyonMode, "Allows the smallest rapid-trigger distances."),
    ] },
    { title: "Locks", controls: [
      toggle("lockwin", "Lock the Windows key", settings.lockWin),
      toggle("lockalttab", "Lock Alt+Tab", settings.lockAltTab),
      toggle("lockaltf4", "Lock Alt+F4", settings.lockAltF4),
      toggle("mac", "Mac layout", settings.macMode, "Uses the Mac layer; turning it on also releases the Windows key lock."),
    ] },
    { title: "Power", controls: [
      toggle("sleep", "Sleep when idle", settings.sleepEnabled),
      choice("sleeptime", "Sleep after", settings.sleepTime,
        [...sleeps].sort((a, b) => a - b).map((steps) => ({ value: steps, label: steps % 2 === 0 ? `${steps / 2} min` : `${steps * 30} s` }))),
    ] },
  ];
}

/** Writes one setting; the driver reads it back before this returns. */
export async function writeMchoseKeyboard(client: any, action: string, value: unknown): Promise<"rebooted" | void> {
  const id = action.slice(`control:${PREFIX}`.length);
  const { activeProfile } = await client.readBase();
  if (id === "profile") {
    if (!Number.isInteger(value)) throw new RangeError("Pick a profile.");
    await client.setActiveProfile(value);
    return;
  }
  if (id === "name") {
    const name = typeof value === "string" ? value.trim() : "";
    if (name === "" || [...name].length > NAME_LENGTH) throw new RangeError(`Use a name of 1 to ${NAME_LENGTH} characters.`);
    await client.setProfileName(activeProfile, name);
    return;
  }
  if (id === "newprofile") {
    const name = typeof value === "string" ? value.trim() : "";
    if (name === "" || [...name].length > NAME_LENGTH) throw new RangeError(`Use a name of 1 to ${NAME_LENGTH} characters.`);
    await client.createProfile(activeProfile, name, false);
    return;
  }
  if (id === "deleteprofile" || id === "resetprofile") {
    if (value === -1) return;
    if (!Number.isInteger(value)) throw new RangeError("Pick a profile.");
    // Only other profiles: the one in use is never touched from here.
    if (value === activeProfile) throw new RangeError("The active profile can't be removed or reset here.");
    if (id === "deleteprofile") await client.deleteProfile(value);
    else await client.factoryReset(value);
    return id === "resetprofile" ? "rebooted" : undefined;
  }
  if (id === "saveprofile") {
    await saveProfileFile(client, activeProfile, value);
    return;
  }
  if (id === "loadprofile") {
    await loadProfileFile(client, activeProfile, value);
    return;
  }
  if (id === "calibrate") {
    if (!Number.isInteger(value)) throw new RangeError("Pick what to do.");
    if (value === -1) return;
    await runCalibration(client, activeProfile, value as number);
    return;
  }
  const pairId = /^pair\.(.+)$/.exec(id);
  if (pairId) {
    if (!Number.isInteger(value)) throw new RangeError("Pick how the pair behaves.");
    await setPair(client, activeProfile, pairId[1], value as number);
    return;
  }
  const macroId = /^macro(mode)?\.(\d+)$/.exec(id);
  if (macroId) {
    const index = Number(macroId[2]);
    if (index < 0 || index >= 16) throw new RangeError("That macro does not exist.");
    const macros: MchoseMacro[] = await client.readMacros();
    if (macroId[1]) {
      if (!Number.isInteger(value) || (value as number) < 0 || (value as number) > 255) throw new RangeError("Pick how the macro plays.");
      macros[index] = { ...macros[index], mode: value as number };
    } else {
      macros[index] = { mode: macros[index].mode, steps: parseMacro(typeof value === "string" ? value : "") };
    }
    await client.setMacros(macros);
    return;
  }
  const setting = SETTINGS[id];
  if (!setting) throw new Error("Unknown MCHOSE keyboard control.");
  const valid = setting.type === "boolean" ? typeof value === "boolean"
    : Number.isInteger(value) && (value as number) >= 0 && (value as number) <= (setting.max ?? 255);
  if (!valid) throw new RangeError("That setting value is out of range.");
  const current: MchoseSettings = await client.readSettings(activeProfile);
  await client.setSettings(activeProfile, { ...current, [setting.field]: value });
}

export async function mchoseOp(client: any, op: string, args: any): Promise<unknown> {
  switch (op) {
    case "lighting":
      return readLights(client);
    case "setLighting":
      return setLights(client, args);
    case "keys":
      return readKeys(client, args?.layer);
    case "setKey":
      return setKey(client, args);
    case "setActuation":
      return setActuation(client, args);
    // Every change is already on the keyboard.
    case "save":
      return true;
    case "calibrationStatus":
      return calibrationStatus();
    case "keyColours":
      return readKeyColours(client);
    case "setKeyColours":
      return setKeyColours(client, args);
    default:
      throw new Error(`Unknown keyboard operation ${op}`);
  }
}
