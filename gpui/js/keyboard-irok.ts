// IROK MG68 (Rongyuan RY5088, 3151:502D, device id 2504) Desktop UI adapter.
// Exposes lighting, per-key RGB, 68-key remapping (Base + Fn), per-key
// actuation / release / rapid trigger / deadzone, polling rate, RT
// stabilization, Touch Guard, opposing-key SOCD/KME, MT/TGL/DKS, macros,
// calibration, sleep timers, and factory reset.

import {
  IROK_MG68_BRIGHTNESS_MAX,
  IROK_MG68_FN_FACTORY_DEFAULTS,
  IROK_MG68_FN_SLOT,
  IROK_MG68_KEYS,
  IROK_MG68_KEY_MODE,
  IROK_MG68_LIGHT_EFFECTS,
  IROK_MG68_MAG_SUBOP,
  IROK_MG68_MAX_DEADZONE_MM,
  IROK_MG68_MAX_TRAVEL_MM,
  IROK_MG68_POLLING_RATES,
  IROK_MG68_RT_STAB_VALUES,
  IROK_MG68_SLOT_COUNT,
  IROK_MG68_SPEED_MAX,
  type IrokMg68DksAction,
  type IrokMg68KeyEntry,
  type IrokMg68Lighting,
  type IrokMg68MacroStep,
} from "@openmouse/keyboard-protocol/attackshark";

export const IROK_FEATURES = { actuation: true, remap: true, lighting: true };

const PREFIX = "irok.kb.";
export const isIrokKeyboardControl = (action: string) => action.startsWith(`control:${PREFIX}`);
export const isIrokMg68 = (status: any): boolean => Boolean(status?.irok?.model === "mg68");

const CUSTOM_EFFECT = 13;
const DEFAULT_EFFECT = 1;
const beforeOff = new Map<string, number>();

const KEYS_BY_SLOT = new Map(IROK_MG68_KEYS.map((k) => [k.slot, k]));
const LAYOUT_WIDTH = Math.max(...IROK_MG68_KEYS.map((k) => k.x + k.w));

const STANDARD_KEYS: readonly { hid: number; label: string }[] = [
  { hid: 0x00, label: "Disabled" },
  ...Array.from({ length: 26 }, (_, i) => ({ hid: 0x04 + i, label: String.fromCharCode(65 + i) })),
  ...Array.from({ length: 9 }, (_, i) => ({ hid: 0x1e + i, label: String(i + 1) })),
  { hid: 0x27, label: "0" },
  { hid: 0x28, label: "Enter" }, { hid: 0x29, label: "Esc" }, { hid: 0x2a, label: "Backspace" },
  { hid: 0x2b, label: "Tab" }, { hid: 0x2c, label: "Space" }, { hid: 0x2d, label: "-" },
  { hid: 0x2e, label: "=" }, { hid: 0x2f, label: "[" }, { hid: 0x30, label: "]" },
  { hid: 0x31, label: "\\" }, { hid: 0x33, label: ";" }, { hid: 0x34, label: "'" },
  { hid: 0x35, label: "`" }, { hid: 0x36, label: "," }, { hid: 0x37, label: "." },
  { hid: 0x38, label: "/" }, { hid: 0x39, label: "Caps" },
  ...Array.from({ length: 12 }, (_, i) => ({ hid: 0x3a + i, label: `F${i + 1}` })),
  { hid: 0x46, label: "PrtSc" }, { hid: 0x47, label: "ScrLk" }, { hid: 0x48, label: "Pause" },
  { hid: 0x49, label: "Ins" }, { hid: 0x4a, label: "Home" }, { hid: 0x4b, label: "PgUp" },
  { hid: 0x4c, label: "Del" }, { hid: 0x4d, label: "End" }, { hid: 0x4e, label: "PgDn" },
  { hid: 0x4f, label: "Right" }, { hid: 0x50, label: "Left" }, { hid: 0x51, label: "Down" },
  { hid: 0x52, label: "Up" },
];

const MODIFIERS: readonly { hid: number; label: string }[] = [
  { hid: 0xe0, label: "LCtrl" }, { hid: 0xe1, label: "LShift" }, { hid: 0xe2, label: "LAlt" }, { hid: 0xe3, label: "LWin" },
  { hid: 0xe4, label: "RCtrl" }, { hid: 0xe5, label: "RShift" }, { hid: 0xe6, label: "RAlt" }, { hid: 0xe7, label: "RWin" },
];
const MODIFIER_LABELS: Readonly<Record<number, string>> = {
  0xe0: "LCtrl", 0xe1: "LShift", 0xe2: "LAlt", 0xe3: "LWin",
  0xe4: "RCtrl", 0xe5: "RShift", 0xe6: "RAlt", 0xe7: "RWin",
};
const MOUSE_BUTTONS: readonly { code: number; label: string }[] = [
  { code: 1, label: "Mouse Left" }, { code: 2, label: "Mouse Right" }, { code: 4, label: "Mouse Middle" },
  { code: 8, label: "Mouse Back" }, { code: 16, label: "Mouse Forward" },
];
const MEDIA_KEYS: readonly { usage: number; label: string }[] = [
  { usage: 0x00cd, label: "Play/Pause" }, { usage: 0x00b5, label: "Next Track" }, { usage: 0x00b6, label: "Prev Track" },
  { usage: 0x00b7, label: "Stop" }, { usage: 0x00e2, label: "Mute" }, { usage: 0x00e9, label: "Volume +" },
  { usage: 0x00ea, label: "Volume -" }, { usage: 0x018a, label: "Mail" }, { usage: 0x0192, label: "Calculator" },
  { usage: 0x0194, label: "My PC" }, { usage: 0x0223, label: "Browser Home" },
];

const HID_LABEL = new Map<number, string>([
  ...STANDARD_KEYS.map((k) => [k.hid, k.label] as const),
  ...Object.entries(MODIFIER_LABELS).map(([k, v]) => [Number(k), v] as const),
]);

const packCode = (entry: readonly [number, number, number, number]): number =>
  (((entry[0] & 0xff) << 24) | ((entry[1] & 0xff) << 16) | ((entry[2] & 0xff) << 8) | (entry[3] & 0xff)) >>> 0;

const unpackCode = (code: number): [number, number, number, number] => [
  (code >>> 24) & 0xff,
  (code >>> 16) & 0xff,
  (code >>> 8) & 0xff,
  code & 0xff,
];

function entryToTuple(entry?: IrokMg68KeyEntry): [number, number, number, number] {
  return [entry?.kind ?? 0, entry?.modifier ?? 0, entry?.usage ?? 0, entry?.extra ?? 0];
}

function entryLabel(entry?: IrokMg68KeyEntry): string {
  if (!entry) return "Disabled";
  const { kind, modifier, usage } = entry;
  if (kind === 0 && modifier === 0 && usage === 0) return "Disabled";
  if (kind === 0) return HID_LABEL.get(usage) ?? `0x${usage.toString(16).toUpperCase()}`;
  if (kind === 1) return MOUSE_BUTTONS.find((m) => m.code === usage)?.label ?? `Mouse ${usage}`;
  if (kind === 3) {
    const media = (entry.extra << 8) | usage;
    return MEDIA_KEYS.find((m) => m.usage === media)?.label ?? `Media 0x${media.toString(16).toUpperCase()}`;
  }
  if (kind === 9) return `Macro ${usage + 1}`;
  if (kind === 0x0a) {
    if (modifier === 1) return "Fn";
    if (modifier === 3) return "Win Lock";
    if (modifier === 5) return usage === 0 ? "Func 1" : "Func 2";
    if (modifier === 0x0c) return "Fn Reset";
    return `Fn:${modifier}:${usage}`;
  }
  if (kind === 0x0d) {
    if (modifier === 1) return "LED Mode";
    if (modifier === 2) return usage === 1 ? "LED +" : "LED -";
    if (modifier === 3) return usage === 1 ? "Speed -" : "Speed +";
    if (modifier === 5) return "LED Color";
    return `LED:${modifier}:${usage}`;
  }
  return `${kind}:${modifier}:${usage}`;
}

function categories() {
  return [
    { name: "Keys", keys: STANDARD_KEYS.map((k) => ({ code: packCode([0, 0, k.hid, 0]), label: k.label })) },
    { name: "Modifiers", keys: MODIFIERS.map((k) => ({ code: packCode([0, 0, k.hid, 0]), label: k.label })) },
    { name: "Mouse", keys: MOUSE_BUTTONS.map((m) => ({ code: packCode([1, 1, m.code, 0]), label: m.label })) },
    { name: "Media", keys: MEDIA_KEYS.map((m) => ({ code: packCode([3, 0, m.usage & 0xff, m.usage >> 8]), label: m.label })) },
    { name: "Macros", keys: Array.from({ length: 16 }, (_, n) => ({ code: packCode([9, 0, n, 0]), label: `Macro ${n + 1}` })) },
    {
      name: "Keyboard",
      keys: [
        { code: packCode([0x0a, 0x03, 0, 0]), label: "Win Lock" },
        { code: packCode([0x0d, 0x01, 0, 0]), label: "LED Mode" },
        { code: packCode([0x0d, 0x02, 1, 0]), label: "LED +" },
        { code: packCode([0x0d, 0x02, 2, 0]), label: "LED -" },
        { code: packCode([0x0d, 0x03, 1, 0]), label: "Speed -" },
        { code: packCode([0x0d, 0x03, 2, 0]), label: "Speed +" },
        { code: packCode([0x0d, 0x05, 1, 0]), label: "LED Color" },
      ],
    },
  ];
}

const byte = (v: unknown): v is number => Number.isInteger(v) && (v as number) >= 0 && (v as number) <= 255;

function describeLighting(lights: IrokMg68Lighting, memory: string) {
  const on = lights.effect !== 0;
  if (on) beforeOff.set(memory, lights.effect);
  return {
    on,
    effect: on ? lights.effect : beforeOff.get(memory) ?? DEFAULT_EFFECT,
    brightness: Math.round((lights.brightness / IROK_MG68_BRIGHTNESS_MAX) * 100),
    speed: lights.speed,
    speedMax: IROK_MG68_SPEED_MAX,
    direction: lights.direction,
    rainbow: lights.rainbow,
    rgb: [lights.rgb.r, lights.rgb.g, lights.rgb.b],
    effects: IROK_MG68_LIGHT_EFFECTS.map((e) => ({
      value: e.id,
      name: e.name,
      speed: e.speed,
      direction: e.directions !== null,
      colour: e.color,
      directions: e.directions ? [...e.directions] : null,
    })),
  };
}

async function readLights(client: any, deviceKey: string) {
  const lights: IrokMg68Lighting = await client.readLighting();
  return describeLighting(lights, deviceKey);
}

async function setLights(client: any, deviceKey: string, wanted: any) {
  const rgb: unknown[] = Array.isArray(wanted.rgb) ? wanted.rgb : [];
  const effect = Number(wanted.effect);
  const validEffect = IROK_MG68_LIGHT_EFFECTS.some((e) => e.id === effect);
  if (
    !validEffect
    || typeof wanted.on !== "boolean"
    || typeof wanted.rainbow !== "boolean"
    || !Number.isInteger(wanted.brightness) || wanted.brightness < 0 || wanted.brightness > 100
    || !Number.isInteger(wanted.speed) || wanted.speed < 0 || wanted.speed > IROK_MG68_SPEED_MAX
    || !Number.isInteger(wanted.direction) || wanted.direction < 0 || wanted.direction > 3
    || rgb.length !== 3 || !rgb.every(byte)
  ) {
    throw new RangeError("That lighting value is out of range.");
  }
  const [r, g, b] = rgb as number[];
  const current: IrokMg68Lighting = await client.readLighting();
  const curPct = Math.round((current.brightness / IROK_MG68_BRIGHTNESS_MAX) * 100);
  let brightness = Math.round((wanted.brightness / 100) * IROK_MG68_BRIGHTNESS_MAX);
  if (wanted.brightness < curPct && brightness === current.brightness) {
    brightness = Math.max(0, current.brightness - 1);
  } else if (wanted.brightness > curPct && brightness === current.brightness) {
    brightness = Math.min(IROK_MG68_BRIGHTNESS_MAX, current.brightness + 1);
  }
  const confirmed: IrokMg68Lighting = await client.setLighting({
    effect: wanted.on ? effect : 0,
    speed: wanted.speed,
    brightness,
    direction: wanted.direction,
    rainbow: wanted.rainbow,
    rgb: { r, g, b },
  });
  if (!wanted.on) beforeOff.set(deviceKey, effect);
  return describeLighting(confirmed, deviceKey);
}

const keyColorsByDevice = new Map<string, Map<number, { r: number; g: number; b: number }>>();
const KEY_COLORS_STORAGE_PREFIX = "openmouse-irok-key-colors-v1:";

function loadKeyColors(deviceKey: string): Map<number, { r: number; g: number; b: number }> {
  try {
    if (typeof localStorage === "undefined") return new Map();
    const raw = localStorage.getItem(KEY_COLORS_STORAGE_PREFIX + deviceKey);
    if (!raw) return new Map();
    const parsed = JSON.parse(raw) as Record<string, { r?: unknown; g?: unknown; b?: unknown }>;
    const out = new Map<number, { r: number; g: number; b: number }>();
    for (const [slot, value] of Object.entries(parsed ?? {})) {
      const n = Number(slot);
      if (!Number.isInteger(n) || !value || typeof value !== "object") continue;
      if (byte(value.r) && byte(value.g) && byte(value.b)) out.set(n, { r: value.r, g: value.g, b: value.b });
    }
    return out;
  } catch {
    return new Map();
  }
}

function saveKeyColors(deviceKey: string, colors: Map<number, { r: number; g: number; b: number }>): void {
  keyColorsByDevice.set(deviceKey, colors);
  try {
    if (typeof localStorage === "undefined") return;
    localStorage.setItem(KEY_COLORS_STORAGE_PREFIX + deviceKey, JSON.stringify(Object.fromEntries(colors)));
  } catch {
    // Storage is best effort; the in-memory cache still protects this session.
  }
}

function forgetKeyColors(deviceKey: string): void {
  keyColorsByDevice.delete(deviceKey);
  try {
    if (typeof localStorage !== "undefined") localStorage.removeItem(KEY_COLORS_STORAGE_PREFIX + deviceKey);
  } catch {
    // Ignore blocked storage.
  }
}

function keyColorsFor(deviceKey: string): Map<number, { r: number; g: number; b: number }> {
  let cache = keyColorsByDevice.get(deviceKey);
  if (!cache) {
    cache = loadKeyColors(deviceKey);
    keyColorsByDevice.set(deviceKey, cache);
  }
  return cache;
}

async function readKeyColours(client: any, deviceKey: string) {
  const lights: IrokMg68Lighting = await client.readLighting();
  const cache = keyColorsByDevice.get(deviceKey);
  return {
    layer: 0,
    layers: 1,
    width: LAYOUT_WIDTH,
    keys: IROK_MG68_KEYS.map((k) => {
      const c = cache?.get(k.slot) ?? { r: lights.rgb.r, g: lights.rgb.g, b: lights.rgb.b };
      return { row: k.row, col: k.slot, x: k.x, y: k.row, w: k.w, label: k.label, colour: [c.r, c.g, c.b] };
    }),
    categories: [],
  };
}

async function setKeyColours(client: any, deviceKey: string, args: any) {
  const rgb: unknown[] = Array.isArray(args.rgb) ? args.rgb : [];
  const slots: unknown[] = Array.isArray(args.keys) ? args.keys : [];
  if (
    rgb.length !== 3 || !rgb.every(byte)
    || slots.length === 0 || !slots.every((s) => Number.isInteger(s) && KEYS_BY_SLOT.has(s as number))
  ) {
    throw new RangeError("Those keys or that colour can't be set.");
  }
  const [r, g, b] = rgb as number[];
  const lights: IrokMg68Lighting = await client.readLighting();
  // The firmware replaces the whole board colour table, so keep every key:
  // known cache entries first, then the keyboard's current global colour.
  const candidate = new Map<number, { r: number; g: number; b: number }>();
  for (const k of IROK_MG68_KEYS) {
    candidate.set(k.slot, keyColorsFor(deviceKey).get(k.slot) ?? { r: lights.rgb.r, g: lights.rgb.g, b: lights.rgb.b });
  }
  for (const s of slots as number[]) candidate.set(s, { r, g, b });
  const confirmed: IrokMg68Lighting = await client.setCustomKeyColors(candidate);
  saveKeyColors(deviceKey, candidate);
  return {
    keys: (slots as number[]).map((col) => ({ col, colour: [r, g, b] })),
    lights: describeLighting(confirmed, deviceKey),
  };
}

function scaleOf(status: any) {
  const countsPerMm = Number(status?.irok?.countsPerMm) || 100;
  const minCount = Number(status?.irok?.minCount) || 1;
  const maxCount = Number(status?.irok?.maxCount) || Math.round(countsPerMm * IROK_MG68_MAX_TRAVEL_MM);
  return { countsPerMm, minCount, maxCount, stepMm: 1 / countsPerMm, minMm: minCount / countsPerMm, maxMm: maxCount / countsPerMm };
}

function buildFields(scale: ReturnType<typeof scaleOf>) {
  return [
    { id: "travel", name: "Actuation point", hint: "How far a key presses down before it registers.", min: scale.minMm, max: scale.maxMm, step: scale.stepMm },
    { id: "release", name: "Release point", hint: "How far a key travels up before it releases.", min: scale.minMm, max: scale.maxMm, step: scale.stepMm },
    { id: "rtPress", name: "Rapid trigger: press", hint: "How far back down it registers again (0 disables).", min: 0, max: scale.maxMm, step: scale.stepMm },
    { id: "rtRelease", name: "Rapid trigger: release", hint: "How far up it lets go (0 disables).", min: 0, max: scale.maxMm, step: scale.stepMm },
    { id: "deadPress", name: "Dead zone", hint: "Top/bottom travel margin that does not trigger.", min: 0, max: IROK_MG68_MAX_DEADZONE_MM, step: scale.stepMm },
  ];
}

const MODES = [
  { value: 0, label: "Standard" },
  { value: 1, label: "Rapid trigger" },
] as const;

const LAYERS = ["Base", "Fn"];

function packActuation(
  scale: ReturnType<typeof scaleOf>,
  act: number[],
  rel: number[],
  rtP: number[],
  rtR: number[],
  dz: number[],
  modes: number[],
  slot: number,
) {
  const c = scale.countsPerMm;
  return {
    travel: (act[slot] ?? 0) / c,
    release: (rel[slot] ?? 0) / c,
    rtPress: (rtP[slot] ?? 0) / c,
    rtRelease: (rtR[slot] ?? 0) / c,
    deadPress: (dz[slot] ?? 0) / c,
    mode: ((modes[slot] ?? 0) & IROK_MG68_KEY_MODE.rtFlag) !== 0 ? 1 : 0,
  };
}

async function readKeys(client: any, layerArg?: unknown) {
  const layer = layerArg === 1 ? 1 : 0;
  const status = await client.readStatus();
  const scale = scaleOf(status);
  const [km, fn, act, rel, rtP, rtR, dz, modes] = await Promise.all([
    client.readKeymap(0),
    client.readFnKeymap(),
    client.readActuationTravel(),
    client.readReleaseTravel(),
    client.readRapidTriggerPress(),
    client.readRapidTriggerRelease(),
    client.readDeadzone(),
    client.readKeyModes(),
  ]);
  const map = layer === 1 ? fn : km;
  return {
    layer,
    layers: LAYERS.length,
    layerNames: LAYERS,
    width: LAYOUT_WIDTH,
    stored: true,
    fields: buildFields(scale),
    modes: MODES,
    categories: categories(),
    keys: IROK_MG68_KEYS.map((k) => {
      const entry = map[k.slot] as IrokMg68KeyEntry | undefined;
      const fnDef = IROK_MG68_FN_FACTORY_DEFAULTS.get(k.slot) ?? [0, 0, 0, 0];
      const stdTuple: [number, number, number, number] = layer === 1 ? [...fnDef] : [0, 0, k.hid, 0];
      const stdEntry: IrokMg68KeyEntry = { kind: stdTuple[0], modifier: stdTuple[1], usage: stdTuple[2], extra: stdTuple[3] };
      return {
        row: k.row,
        col: k.slot,
        x: k.x,
        y: k.row,
        w: k.w,
        code: packCode(entryToTuple(entry)),
        label: entryLabel(entry),
        standard: packCode(stdTuple),
        standardLabel: entryLabel(stdEntry),
        actuation: packActuation(scale, act, rel, rtP, rtR, dz, modes, k.slot),
      };
    }),
  };
}

async function setKey(client: any, args: any) {
  const { layer, col, code } = args;
  if (![0, 1].includes(layer) || !Number.isInteger(col) || !KEYS_BY_SLOT.has(col) || !Number.isInteger(code)) {
    throw new RangeError("That key can't be assigned.");
  }
  if (col === IROK_MG68_FN_SLOT) throw new RangeError("The Fn key itself can't be remapped.");
  const tuple = unpackCode(code);
  if (layer === 1) {
    const fn = await client.writeFnSlot(col, tuple);
    const updated = fn[col] as IrokMg68KeyEntry;
    return { row: args.row ?? 0, col, code: packCode(entryToTuple(updated)), label: entryLabel(updated) };
  }
  const updated: IrokMg68KeyEntry = await client.writeKeymapSlot(col, tuple, 0, true);
  return { row: args.row ?? 0, col, code: packCode(entryToTuple(updated)), label: entryLabel(updated) };
}

async function setActuation(client: any, args: any) {
  const keys: unknown[] = Array.isArray(args.keys) ? args.keys : [];
  const patch: Record<string, number> = args.patch ?? {};
  const status = await client.readStatus();
  const scale = scaleOf(status);
  const fields = buildFields(scale);
  const known = new Set<string>([...fields.map((f) => f.id), "mode"]);
  if (
    keys.length === 0 || Object.keys(patch).length === 0
    || Object.keys(patch).some((k) => !known.has(k) || !Number.isFinite(patch[k]))
    || !keys.every((k) => Array.isArray(k) && Number.isInteger(k[1]) && KEYS_BY_SLOT.has(k[1]))
  ) {
    throw new RangeError("Those keys or values can't be set.");
  }
  for (const field of fields) {
    const v = patch[field.id];
    if (v !== undefined && (v < field.min - 1e-9 || v > field.max + 1e-9)) {
      throw new RangeError(`${field.name} must be ${field.min} to ${field.max} mm.`);
    }
  }
  const slots = (keys as [number, number][]).map(([, slot]) => slot);
  const toCount = (mm: number) => Math.round(mm * scale.countsPerMm);

  let act = await client.readActuationTravel();
  let rel = await client.readReleaseTravel();
  let rtP = await client.readRapidTriggerPress();
  let rtR = await client.readRapidTriggerRelease();
  let dz = await client.readDeadzone();
  let modes = await client.readKeyModes();

  if (patch.travel !== undefined) {
    const count = toCount(patch.travel);
    act = await client.writeActuationSlots(slots.map((slot) => ({ slot, count })));
  }
  if (patch.release !== undefined) {
    const count = toCount(patch.release);
    rel = await client.writeReleaseSlots(slots.map((slot) => ({ slot, count })));
  }
  if (patch.rtPress !== undefined) {
    const next = [...rtP];
    const count = toCount(patch.rtPress);
    for (const s of slots) next[s] = count;
    rtP = await client.writeMagnetColumnU16(IROK_MG68_MAG_SUBOP.rtPressTravel, next, true);
  }
  if (patch.rtRelease !== undefined) {
    const next = [...rtR];
    const count = toCount(patch.rtRelease);
    for (const s of slots) next[s] = count;
    rtR = await client.writeMagnetColumnU16(IROK_MG68_MAG_SUBOP.rtReleaseTravel, next, true);
  }
  if (patch.deadPress !== undefined) {
    const next = [...dz];
    const count = toCount(patch.deadPress);
    for (const s of slots) next[s] = count;
    dz = await client.writeMagnetColumnU16(IROK_MG68_MAG_SUBOP.deadzone, next, true);
  }
  if (patch.mode !== undefined) {
    const nextModes = [...modes];
    for (const s of slots) {
      const base = (nextModes[s] ?? 0) & 0x7f;
      nextModes[s] = patch.mode === 1 ? base | IROK_MG68_KEY_MODE.rtFlag : base;
    }
    modes = await client.writeMagnetColumnU8(IROK_MG68_MAG_SUBOP.keyMode, nextModes, true);
  }
  return (keys as [number, number][]).map(([row, col]) => ({
    row,
    col,
    actuation: packActuation(scale, act, rel, rtP, rtR, dz, modes, col),
  }));
}

// --- Opposing keys (KME / SOCD) --------------------------------------------

const PAIRS = [
  { id: "ad", label: "A / D", a: 9, b: 21 },
  { id: "ws", label: "W / S", a: 14, b: 15 },
  { id: "lr", label: "Left / Right arrow", a: 77, b: 89 },
  { id: "ud", label: "Up / Down arrow", a: 82, b: 83 },
] as const;

const PAIR_OPTIONS = [
  { value: 0, label: "Off" },
  { value: 7, label: "Last input wins" },
];

// --- Macros ----------------------------------------------------------------

const NAME_TO_HID = new Map<string, number>([
  ...STANDARD_KEYS.filter((k) => k.hid > 0).map((k) => [k.label.toLowerCase(), k.hid] as const),
  ...MODIFIERS.map((m) => [m.label.toLowerCase(), m.hid] as const),
  ["ctrl", 0xe0], ["shift", 0xe1], ["alt", 0xe2], ["win", 0xe3], ["rctrl/rwin", 0xe7],
]);
const HID_TO_NAME = new Map<number, string>([
  ...STANDARD_KEYS.filter((k) => k.hid > 0).map((k) => [k.hid, k.label] as const),
  ...Object.entries(MODIFIER_LABELS).map(([k, v]) => [Number(k), v] as const),
]);

const DEFAULT_MACRO_DELAY_MS = 20;

export function formatMacro(steps: readonly IrokMg68MacroStep[]): string {
  const out: string[] = [];
  for (let i = 0; i < steps.length; i += 1) {
    const s = steps[i]!;
    const n = steps[i + 1];
    const name = HID_TO_NAME.get(s.hid) ?? `0x${s.hid.toString(16)}`;
    const ambiguousBare = /^[0-9+-]$/.test(name);
    if (!ambiguousBare && s.press && n && !n.press && n.hid === s.hid && s.delayMs === DEFAULT_MACRO_DELAY_MS) {
      out.push(name);
      if (n.delayMs !== DEFAULT_MACRO_DELAY_MS) out.push(String(n.delayMs));
      i += 1;
    } else {
      out.push(`${s.press ? "+" : "-"}${name}`);
      if (s.delayMs !== DEFAULT_MACRO_DELAY_MS) out.push(String(s.delayMs));
    }
  }
  return out.join(" ");
}

export function parseMacro(text: string): IrokMg68MacroStep[] {
  const steps: IrokMg68MacroStep[] = [];
  for (const tok of text.split(/\s+/).filter(Boolean)) {
    if (/^\d+$/.test(tok)) {
      const ms = Math.min(60000, Number(tok));
      if (steps.length === 0) throw new RangeError("Start the macro with a key, not a delay.");
      steps[steps.length - 1]!.delayMs = ms;
      continue;
    }
    const sign = tok[0] === "+" || tok[0] === "-" ? tok[0] : "";
    const key = (sign ? tok.slice(1) : tok).toLowerCase();
    const hid = key.startsWith("0x") ? parseInt(key, 16) : NAME_TO_HID.get(key);
    if (!hid || !Number.isInteger(hid) || hid <= 0 || hid > 255) {
      throw new RangeError(`Unknown key "${tok}" in macro.`);
    }
    if (sign === "") {
      steps.push(
        { hid, press: true, delayMs: DEFAULT_MACRO_DELAY_MS },
        { hid, press: false, delayMs: DEFAULT_MACRO_DELAY_MS },
      );
    } else {
      steps.push({ hid, press: sign === "+", delayMs: DEFAULT_MACRO_DELAY_MS });
    }
  }
  return steps;
}

// --- Calibration session ---------------------------------------------------

const calibrationByDevice = new Map<string, { active: boolean; keys: Set<number> }>();

function calibrationFor(deviceKey: string): { active: boolean; keys: Set<number> } {
  let state = calibrationByDevice.get(deviceKey);
  if (!state) {
    state = { active: false, keys: new Set() };
    calibrationByDevice.set(deviceKey, state);
  }
  return state;
}

// --- Sections & writes -----------------------------------------------------

const choice = (id: string, label: string, current: number, options: { value: number; label: string }[], description?: string) =>
  ({ id: PREFIX + id, label, kind: "choice", current, options, description });
const toggle = (id: string, label: string, current: boolean, description?: string) =>
  ({ id: PREFIX + id, label, kind: "toggle", current, description });
const text = (id: string, label: string, current: string, description?: string, optional = false) =>
  ({ id: PREFIX + id, label, kind: "text", current, description, ...(optional ? { optional: true } : {}) });

export async function irokSections(client: any, deviceKey = "default") {
  const [rate, info, modes, sleep, charging] = await Promise.all([
    client.readPollingRate().catch(() => null),
    client.readKeyboardInfo().catch(() => null),
    client.readKeyModes().catch(() => Array(IROK_MG68_SLOT_COUNT).fill(0)),
    client.readSleepTime().catch(() => null),
    client.readCharging().catch(() => null),
  ]);
  const macros = await Promise.all(Array.from({ length: 16 }, (_, slot) => client.readMacro(slot).catch(() => ({ repeatCount: 1, steps: [] }))));
  const cal = calibrationFor(deviceKey);
  if (cal.active) {
    const live: number[] = await client.readLiveTravel().catch(() => []);
    live.forEach((v, slot) => { if (v > 330) cal.keys.add(slot); });
  }
  return [
    {
      title: "Performance",
      controls: [
        choice(
          "rate",
          "Polling rate",
          rate ?? 1000,
          IROK_MG68_POLLING_RATES.map((r) => ({ value: r.hz, label: `${r.hz} Hz` })),
          "USB report rate.",
        ),
        toggle(
          "touchGuard",
          "Touch guard",
          Boolean(info?.touchGuard),
          "Prevents accidental touches from registering.",
        ),
        choice(
          "rtStab",
          "Rapid trigger stabilization",
          info?.rtStabilization ?? 0,
          IROK_MG68_RT_STAB_VALUES.map((v) => ({ value: v, label: v === 0 ? "Off" : String(v) })),
          "Filters small Hall-effect jitter during rapid trigger.",
        ),
      ],
    },
    {
      title: "Opposing keys (SOCD / KME)",
      controls: PAIRS.map((p) => {
        const m = (modes[p.a] ?? 0) & 0x0f;
        const cur = m === IROK_MG68_KEY_MODE.kme ? IROK_MG68_KEY_MODE.kme : 0;
        return choice(`pair.${p.id}`, p.label, cur, PAIR_OPTIONS, "Resolves simultaneous presses of opposite movement keys.");
      }),
    },
    {
      title: "Advanced keys (MT / TGL / DKS)",
      controls: [
        text("adv.spec", "Apply binding", "", "Examples: `9=mt:A,LCtrl,20` (MT 200ms), `20=tgl:E` (TGL), `20=tgl+:E` (continuous), `21=dks:D,F,50` (DKS), `9=A` (clear)."),
      ],
    },
    {
      title: "Calibration",
      controls: [
        choice(
          "calibrate",
          "Key travel calibration",
          -1,
          [
            { value: -1, label: cal.active ? `Running (${cal.keys.size} keys seen)` : "Choose…" },
            ...(cal.active ? [{ value: 1, label: "Sample & Finish" }] : [{ value: 0, label: "Start calibration" }]),
          ],
          "Start calibration, press every key fully down, then choose Sample & Finish.",
        ),
      ],
    },
    {
      title: "Macros",
      controls: macros.flatMap((m, i) => {
        const counts = Array.from(new Set([1, 2, 3, 5, 10, m.repeatCount])).sort((a, b) => a - b);
        return [
          text(`macro.${i}`, `Macro ${i + 1}`, formatMacro(m.steps), i === 0 ? "Syntax: +Ctrl C -Ctrl 50 Enter. Leave empty to clear." : "Leave empty to clear.", true),
          choice(`macroRepeat.${i}`, `Macro ${i + 1} repeat`, m.repeatCount, counts.map((v) => ({ value: v, label: `${v}×` }))),
        ];
      }),
    },
    {
      title: "Fn & reset",
      controls: [
        choice("fnReset", "Restore Fn defaults", 0, [
          { value: 0, label: "Choose…" },
          { value: 1, label: "Restore all Fn keys" },
        ], "Resets every factory Fn shortcut back to default."),
        choice("factoryReset", "Factory reset", 0, [
          { value: 0, label: "Choose…" },
          { value: 1, label: "Reset keyboard to defaults" },
        ], "Erases all custom settings on the keyboard."),
        ...(charging ? [{ id: `${PREFIX}info.power`, label: "Reported power", kind: "info", current: `${charging.batteryPercent}%` }] : []),
        ...(sleep ? [{ id: `${PREFIX}info.sleep`, label: "Sleep timers", kind: "info", current: `${sleep.wireless24}s / ${sleep.deepWireless24}s` }] : []),
      ],
    },
  ];
}

export async function writeIrokKeyboard(client: any, deviceKey: string, action: string, value: unknown): Promise<void> {
  const id = action.slice(`control:${PREFIX}`.length);
  if (id === "rate") {
    await client.setPollingRate(Number(value));
    return;
  }
  if (id === "touchGuard") {
    await client.setKeyboardInfo({ touchGuard: Boolean(value) });
    return;
  }
  if (id === "rtStab") {
    await client.setKeyboardInfo({ rtStabilization: Number(value) });
    return;
  }
  const pairMatch = /^pair\.(.+)$/.exec(id);
  if (pairMatch) {
    const pair = PAIRS.find((p) => p.id === pairMatch[1]);
    if (!pair) throw new RangeError("Unknown opposing key pair.");
    const v = Number(value);
    await client.setKmePair(pair.a, pair.b, v === 0 ? "off" : "last");
    return;
  }
  if (id === "calibrate") {
    const step = Number(value);
    const cal = calibrationFor(deviceKey);
    if (step === 0) {
      await client.startCalibration();
      cal.keys = new Set();
      cal.active = true;
    } else if (step === 1) {
      const live: number[] = await client.readLiveTravel().catch(() => []);
      await client.endCalibration();
      live.forEach((v, slot) => { if (v > 330) cal.keys.add(slot); });
      cal.active = false;
    }
    return;
  }
  if (id === "adv.spec") {
    const raw = String(value ?? "").trim();
    if (!raw) return;
    const eq = raw.indexOf("=");
    const slotStr = eq >= 0 ? raw.slice(0, eq) : "";
    const rest = eq >= 0 ? raw.slice(eq + 1) : "";
    const slot = Number(slotStr);
    if (!Number.isInteger(slot) || !KEYS_BY_SLOT.has(slot) || slot === IROK_MG68_FN_SLOT || !rest) {
      throw new RangeError("Use format slot=key[,hold[,ms]] (e.g. 9=mt:A,LCtrl,20).");
    }
    const rawSpec = rest.trim();
    const prefixMatch = /^(mt|tgl\+|tgl|dks):(.+)$/i.exec(rawSpec);
    const kind = prefixMatch ? prefixMatch[1]!.toLowerCase() : null;
    const parts = (prefixMatch ? prefixMatch[2]! : rawSpec).split(",").map((s) => s.trim());
    const lookup = (tok: string) => NAME_TO_HID.get(tok.toLowerCase()) ?? (tok.startsWith("0x") ? parseInt(tok, 16) : 0);
    const first = lookup(parts[0]!);
    if (!first) throw new RangeError(`Unknown key "${parts[0]}".`);
    if (kind === "tgl") {
      await client.setTglKey(slot, [0, 0, first, 0], false);
    } else if (kind === "tgl+") {
      await client.setTglKey(slot, [0, 0, first, 0], true);
    } else if (kind === "mt") {
      const hold = lookup(parts[1] ?? "");
      const dur = parts[2] !== undefined ? Number(parts[2]) : 20;
      if (!hold || !Number.isInteger(dur) || dur < 1 || dur > 255) {
        throw new RangeError("MT format: slot=mt:tap,hold[,durationSteps 1-255].");
      }
      await client.setMtKey(slot, { tap: [0, 0, first, 0], hold: [0, 0, hold, 0], durationSteps: dur });
    } else if (kind === "dks") {
      const second = lookup(parts[1] ?? "");
      const press = parts[2] !== undefined ? Number(parts[2]) : 50;
      if (!second || !Number.isInteger(press) || press < 1 || press > 340) {
        throw new RangeError("DKS format: slot=dks:first,second[,pressCounts 1-340].");
      }
      await client.setDksKey(slot, {
        pressCount: press,
        actions: [[0, 0, first, 0], [0, 0, second, 0], [0, 0, 0, 0], [0, 0, 0, 0]],
        flags: [[1, 0, 0, 1], [0, 1, 1, 0], [0, 0, 0, 0], [0, 0, 0, 0]],
      });
    } else if (parts.length === 1) {
      await client.clearAdvancedKey(slot, first);
    } else if (parts.length === 2 && parts[1]!.toLowerCase() === "tgl") {
      await client.setTglKey(slot, [0, 0, first, 0], false);
    } else if (parts.length === 2 && parts[1]!.toLowerCase() === "tgl+") {
      await client.setTglKey(slot, [0, 0, first, 0], true);
    } else {
      throw new RangeError("Use slot=key, slot=mt:tap,hold,steps, slot=tgl:key, slot=tgl+:key, or slot=dks:first,second,press.");
    }
    return;
  }
  const repMatch = /^macroRepeat\.(\d+)$/.exec(id);
  if (repMatch) {
    const slot = Number(repMatch[1]);
    const rep = Math.max(1, Math.min(65534, Math.round(Number(value) || 1)));
    const existing = await client.readMacro(slot);
    await client.writeMacro(slot, existing.steps, rep > 1 ? 1 : 0, rep);
    return;
  }
  const macroMatch = /^macro\.(\d+)$/.exec(id);
  if (macroMatch) {
    const slot = Number(macroMatch[1]);
    const steps = parseMacro(typeof value === "string" ? value : "");
    const existing = await client.readMacro(slot);
    const rep = steps.length === 0 ? 1 : Math.max(1, existing.repeatCount || 1);
    await client.writeMacro(slot, steps, rep > 1 ? 1 : 0, rep);
    return;
  }
  if (id === "fnReset" && Number(value) === 1) {
    for (const key of IROK_MG68_KEYS) {
      await client.writeFnSlot(key.slot, IROK_MG68_FN_FACTORY_DEFAULTS.get(key.slot) ?? [0, 0, 0, 0]);
    }
    return;
  }
  if (id === "factoryReset" && Number(value) === 1) {
    await client.factoryReset();
    forgetKeyColors(deviceKey);
    calibrationByDevice.delete(deviceKey);
    beforeOff.delete(deviceKey);
    return;
  }
  throw new Error(`Unknown IROK MG68 control ${id}.`);
}

export async function irokOp(client: any, deviceKey: string, op: string, args: any): Promise<unknown> {
  switch (op) {
    case "lighting": return readLights(client, deviceKey);
    case "setLighting": return setLights(client, deviceKey, args);
    case "keys": return readKeys(client, args?.layer);
    case "setKey": return setKey(client, args);
    case "setActuation": return setActuation(client, args);
    case "keyColours": return readKeyColours(client, deviceKey);
    case "setKeyColours": return setKeyColours(client, deviceKey, args);
    case "liveTravel": return client.readLiveTravel();
    case "liveRaw": return client.readLiveRawValues();
    case "save": return true;
    default: throw new Error(`Unknown keyboard operation ${op}`);
  }
}
