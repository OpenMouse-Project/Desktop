// AULA keyboards:
// - HERO 68 XS (Bytech V3 over USB 372E:103E or the 8K receiver 372E:106C):
//   main & side lighting, per-key RGB, 68-key actuation / rapid trigger /
//   deadzone, key remapping, onboard profile and OS mode.
// - MINI60HE MAX (SONiX HFD 0xAA/0x55 over USB 0C45:80A1 or the 2.4 GHz
//   receiver 0C45:FEFC): lighting, per-key RGB, 61-key actuation / rapid
//   trigger / continuous RT, key remapping (Normal + Fn), SOCD pairs and
//   game-mode settings.
// Every write is confirmed by independent read-back in the driver.

import {
  AULA_HERO_68_XS_KEYS,
  AULA_HFD_LIGHTING_MAX_BRIGHTNESS,
  AULA_HFD_LIGHTING_MAX_SPEED,
  AULA_HFD_LIGHTING_MODES,
  AULA_HFD_MINI60_HE_MAX_KEYS,
  AULA_HFD_SOCD_MODES,
  AULA_LIGHTING_MAX_SPEED,
  AULA_MAIN_LIGHTING_MAX_BRIGHTNESS,
  AULA_MAIN_LIGHTING_MODES,
  AULA_SIDE_LIGHTING_MAX_BRIGHTNESS,
  AULA_SIDE_LIGHTING_MODES,
  type AulaHfdCustomLedEntry,
  type AulaHfdGameModeSettings,
  type AulaHfdKeyBinding,
  type AulaHfdLightingState,
  type AulaHfdMagneticRtEntry,
  type AulaHfdMagneticRtPatch,
  type AulaHfdSocdModeCode,
  type AulaKeyDeadzoneEntry,
  type AulaKeyRapidTriggerEntry,
  type AulaKeyRgbEntry,
  type AulaKeyTravelEntry,
  type AulaKeymapEntry,
  type AulaLightingState,
} from "@openmouse/keyboard-protocol/aula";

export const AULA_FEATURES = { actuation: true, remap: true, lighting: true };

const byte = (value: unknown): value is number =>
  Number.isInteger(value) && (value as number) >= 0 && (value as number) <= 255;

const PREFIX = "aula.kb.";
const HFD_PREFIX = "aula.hfd.";
export const isAulaKeyboardControl = (action: string) =>
  action.startsWith(`control:${PREFIX}`) || action.startsWith(`control:${HFD_PREFIX}`);

const toggle = (id: string, label: string, current: boolean, description?: string, prefix = PREFIX) => ({
  id: prefix + id, label, kind: "toggle", current, description,
});
const choice = (
  id: string,
  label: string,
  current: number,
  options: { value: number; label: string }[],
  description?: string,
  prefix = PREFIX,
) => ({
  id: prefix + id, label, kind: "choice", current, options, description,
});
const number = (
  id: string,
  label: string,
  current: number,
  min: number,
  max: number,
  step: number,
  decimals: number,
  unit: string,
  zeroLabel?: string,
  prefix = PREFIX,
) => ({
  id: prefix + id,
  label,
  kind: "number",
  current,
  min,
  max,
  step,
  decimals,
  unit,
  ...(zeroLabel ? { zeroLabel } : {}),
});

// --- HERO 68 XS (Bytech V3) ------------------------------------------------

const CUSTOM_EFFECT = 19;
const DEFAULT_EFFECT = 1;
const NO_SPEED_EFFECTS = new Set([1, 19]);
const NO_COLOR_EFFECTS = new Set([3, 15, 16, 19]);
const beforeOff = new Map<string, number>();

function keyWidth(label: string): number {
  switch (label) {
    case "Space": return 6.25;
    case "L-Shift": return 2.25;
    case "Enter": return 2.25;
    case "Backspace": return 2;
    case "CapsLock": return 1.75;
    case "R-Shift": return 1.75;
    case "Tab": return 1.5;
    case "\\": return 1.5;
    case "L-Ctrl":
    case "L-Win":
    case "L-Alt":
      return 1.25;
    default: return 1;
  }
}

interface PlacedKey {
  row: number;
  keyId: number;
  x: number;
  w: number;
  label: string;
  defaultKeycode: number;
}

const LAYOUT: readonly PlacedKey[] = (() => {
  const placed: PlacedKey[] = [];
  for (let row = 1; row <= 5; row += 1) {
    let x = 0;
    for (const key of AULA_HERO_68_XS_KEYS) {
      if (key.row !== row) continue;
      const w = keyWidth(key.label);
      placed.push({
        row: row - 1,
        keyId: key.keyId,
        x,
        w,
        label: key.label,
        defaultKeycode: key.defaultKeycode,
      });
      x += w;
    }
  }
  return placed;
})();

const ALL_KEY_IDS = LAYOUT.map((key) => key.keyId);
const VALID_KEY_IDS = new Set(ALL_KEY_IDS);
const LAYOUT_WIDTH = Math.max(...LAYOUT.map((key) => key.x + key.w));
const KEYCODE_LABELS = new Map<number, string>([
  [0, "Disabled"],
  ...AULA_HERO_68_XS_KEYS.map((key) => [key.defaultKeycode, key.label] as const),
]);

function keycodeLabel(code: number): string {
  return KEYCODE_LABELS.get(code) ?? `0x${code.toString(16).toUpperCase()}`;
}

function keyCategories() {
  const modifiers = AULA_HERO_68_XS_KEYS.filter((k) => (k.defaultKeycode & 0x00ff0000) !== 0 && (k.defaultKeycode & 0xff000000) === 0);
  const special = AULA_HERO_68_XS_KEYS.filter((k) => (k.defaultKeycode & 0xff000000) !== 0);
  const standard = AULA_HERO_68_XS_KEYS.filter((k) => (k.defaultKeycode & 0xffff0000) === 0);
  return [
    {
      name: "Keys",
      keys: [
        { code: 0, label: "Disabled" },
        ...standard.map((k) => ({ code: k.defaultKeycode, label: k.label })),
      ],
    },
    {
      name: "Modifiers",
      keys: modifiers.map((k) => ({ code: k.defaultKeycode, label: k.label })),
    },
    ...(special.length ? [{
      name: "Keyboard",
      keys: special.map((k) => ({ code: k.defaultKeycode, label: k.label })),
    }] : []),
  ];
}

function mainEffectsList() {
  return AULA_MAIN_LIGHTING_MODES.slice(1).map((name, i) => {
    const value = i + 1;
    return {
      value,
      name,
      speed: !NO_SPEED_EFFECTS.has(value),
      direction: false,
      colour: !NO_COLOR_EFFECTS.has(value),
      directions: null,
    };
  });
}

function describeMainLighting(main: AulaLightingState, memory: string) {
  const on = main.mode !== 0;
  if (on) beforeOff.set(memory, main.mode);
  return {
    on,
    effect: on ? main.mode : beforeOff.get(memory) ?? DEFAULT_EFFECT,
    brightness: Math.round((main.brightness / AULA_MAIN_LIGHTING_MAX_BRIGHTNESS) * 100),
    speed: main.speed,
    speedMax: AULA_LIGHTING_MAX_SPEED,
    direction: 0,
    rainbow: main.colorful,
    rgb: [main.r, main.g, main.b],
    effects: mainEffectsList(),
  };
}

async function readLights(client: any) {
  const status = await client.readStatus();
  const main: AulaLightingState | null = status.aula?.mainLighting ?? null;
  if (!main) throw new Error("The keyboard did not report its lighting.");
  return describeMainLighting(main, `${client.device.productId}:${status.activeProfile ?? 0}`);
}

async function setLights(client: any, wanted: any) {
  const rgb: unknown[] = Array.isArray(wanted.rgb) ? wanted.rgb : [];
  const effect = Number(wanted.effect);
  if (
    !Number.isInteger(effect) || effect < 1 || effect >= AULA_MAIN_LIGHTING_MODES.length
    || typeof wanted.on !== "boolean" || typeof wanted.rainbow !== "boolean"
    || !Number.isInteger(wanted.brightness) || wanted.brightness < 0 || wanted.brightness > 100
    || !Number.isInteger(wanted.speed) || wanted.speed < 0 || wanted.speed > AULA_LIGHTING_MAX_SPEED
    || rgb.length !== 3 || !rgb.every(byte)
  ) {
    throw new RangeError("That lighting value is out of range.");
  }
  const [r, g, b] = rgb as number[];
  const status = await client.readStatus();
  const memory = `${client.device.productId}:${status.activeProfile ?? 0}`;
  const brightness = Math.round((wanted.brightness / 100) * AULA_MAIN_LIGHTING_MAX_BRIGHTNESS);
  const confirmed: AulaLightingState = await client.setLighting("main", {
    mode: wanted.on ? effect : 0,
    colorful: wanted.rainbow,
    r,
    g,
    b,
    brightness,
    speed: wanted.speed,
  });
  if (!wanted.on) beforeOff.set(memory, effect);
  return describeMainLighting(confirmed, memory);
}

async function readKeyColours(client: any) {
  const entries: AulaKeyRgbEntry[] = await client.readPerKeyRgb(ALL_KEY_IDS);
  const rgbMap = new Map(entries.map((e) => [e.keyId, e]));
  return {
    layer: 0,
    layers: 1,
    width: LAYOUT_WIDTH,
    keys: LAYOUT.map((key) => {
      const c = rgbMap.get(key.keyId) ?? { r: 0, g: 0, b: 0 };
      return {
        row: key.row,
        col: key.keyId,
        x: key.x,
        y: key.row,
        w: key.w,
        label: key.label,
        colour: [c.r, c.g, c.b],
      };
    }),
    categories: [],
  };
}

async function setKeyColours(client: any, args: any) {
  const rgb: unknown[] = Array.isArray(args.rgb) ? args.rgb : [];
  const keyIds: unknown[] = Array.isArray(args.keys) ? args.keys : [];
  if (
    rgb.length !== 3 || !rgb.every(byte)
    || keyIds.length === 0 || !keyIds.every((id) => Number.isInteger(id) && VALID_KEY_IDS.has(id as number))
  ) {
    throw new RangeError("Those keys or that colour can't be set.");
  }
  const [r, g, b] = rgb as number[];
  const written: AulaKeyRgbEntry[] = await client.setPerKeyRgb(
    (keyIds as number[]).map((keyId) => ({ keyId, r, g, b })),
  );
  const status = await client.readStatus();
  let main: AulaLightingState | null = status.aula?.mainLighting ?? null;
  if (!main) {
    throw new Error("Per-key colours were saved, but the keyboard did not report its lighting mode. Retry to switch to Custom lighting.");
  }
  if (main.mode !== CUSTOM_EFFECT) {
    main = await client.setLighting("main", { ...main, mode: CUSTOM_EFFECT });
  }
  const writtenMap = new Map(written.map((e) => [e.keyId, e]));
  return {
    keys: (keyIds as number[]).map((col) => {
      const c = writtenMap.get(col) ?? { r, g, b };
      return { col, colour: [c.r, c.g, c.b] };
    }),
    lights: describeMainLighting(main, `${client.device.productId}:${status.activeProfile ?? 0}`),
  };
}

const LAYERS = ["Normal", "Fn1", "Fn2"];

const FIELDS = [
  { id: "travel", name: "Actuation point", hint: "How far a key goes down before it registers.", min: 0.1, max: 3.4 },
  { id: "rtPress", name: "Rapid trigger: press", hint: "How far back down it registers again.", min: 0.005, max: 2.0 },
  { id: "rtRelease", name: "Rapid trigger: release", hint: "How far up it lets go.", min: 0.005, max: 2.0 },
  { id: "deadPress", name: "Top dead zone", hint: "Travel at the top that does not count.", min: 0, max: 1.0 },
  { id: "deadRelease", name: "Bottom dead zone", hint: "Travel at the bottom that does not count.", min: 0, max: 1.0 },
] as const;

const MODES = [
  { value: 0, label: "Standard" },
  { value: 1, label: "Rapid trigger" },
] as const;

function packActuation(
  travel?: AulaKeyTravelEntry,
  rt?: AulaKeyRapidTriggerEntry,
  dz?: AulaKeyDeadzoneEntry,
) {
  return {
    travel: (travel?.travelUm ?? 200) / 1000,
    rtPress: (rt?.pressUm ?? 0) / 1000,
    rtRelease: (rt?.releaseUm ?? 0) / 1000,
    deadPress: (dz?.topUm ?? 26) / 1000,
    deadRelease: (dz?.bottomUm ?? 25) / 1000,
    mode: rt?.enabled ? 1 : 0,
  };
}

async function readKeys(client: any, layerArg?: unknown) {
  const layer = Number.isInteger(layerArg) && (layerArg as number) >= 0 && (layerArg as number) < LAYERS.length
    ? (layerArg as number)
    : 0;
  const status = await client.readStatus();
  const system = status.aula?.systemMode === "macOS" ? 1 : 0;
  const [keymap, travel, rt, dz]: [
    AulaKeymapEntry[],
    AulaKeyTravelEntry[],
    AulaKeyRapidTriggerEntry[],
    AulaKeyDeadzoneEntry[],
  ] = await Promise.all([
    client.readKeymap(layer, system, ALL_KEY_IDS),
    client.readKeyTravel(0, system, ALL_KEY_IDS),
    client.readRapidTrigger(0, system, ALL_KEY_IDS),
    client.readDeadzone(ALL_KEY_IDS),
  ]);
  const kmMap = new Map(keymap.map((e) => [e.keyId, e.keycode]));
  const trMap = new Map(travel.map((e) => [e.keyId, e]));
  const rtMap = new Map(rt.map((e) => [e.keyId, e]));
  const dzMap = new Map(dz.map((e) => [e.keyId, e]));

  return {
    layer,
    layers: LAYERS.length,
    layerNames: LAYERS,
    width: LAYOUT_WIDTH,
    stored: true,
    fields: FIELDS,
    modes: MODES,
    categories: keyCategories(),
    keys: LAYOUT.map((key) => {
      const code = kmMap.get(key.keyId) ?? key.defaultKeycode;
      return {
        row: key.row,
        col: key.keyId,
        x: key.x,
        y: key.row,
        w: key.w,
        code,
        label: keycodeLabel(code),
        standard: key.defaultKeycode,
        standardLabel: key.label,
        actuation: packActuation(trMap.get(key.keyId), rtMap.get(key.keyId), dzMap.get(key.keyId)),
      };
    }),
  };
}

async function setKey(client: any, args: any) {
  const { layer, col, code } = args;
  if (
    !Number.isInteger(layer) || layer < 0 || layer >= LAYERS.length
    || !Number.isInteger(col) || !VALID_KEY_IDS.has(col)
    || !Number.isInteger(code) || code < 0 || code > 0xffffffff
  ) {
    throw new RangeError("That key can't be assigned.");
  }
  const status = await client.readStatus();
  const system = status.aula?.systemMode === "macOS" ? 1 : 0;
  const confirmed: AulaKeymapEntry[] = await client.setKeymap(layer, system, [{ keyId: col, keycode: code }]);
  const actual = confirmed.find((e) => e.keyId === col)?.keycode ?? code;
  return { row: args.row ?? 0, col, code: actual, label: keycodeLabel(actual) };
}

async function setActuation(client: any, args: any) {
  const keys: unknown[] = Array.isArray(args.keys) ? args.keys : [];
  const patch: Record<string, number> = args.patch ?? {};
  const known = new Set<string>([...FIELDS.map((f) => f.id), "mode"]);
  if (
    keys.length === 0 || Object.keys(patch).length === 0
    || Object.keys(patch).some((name) => !known.has(name) || !Number.isFinite(patch[name]))
    || !keys.every((k) => Array.isArray(k) && Number.isInteger(k[1]) && VALID_KEY_IDS.has(k[1]))
  ) {
    throw new RangeError("Those keys or values can't be set.");
  }
  for (const field of FIELDS) {
    const value = patch[field.id];
    if (value !== undefined && (value < field.min - 1e-9 || value > field.max + 1e-9)) {
      throw new RangeError(`${field.name} must be ${field.min} to ${field.max} mm.`);
    }
  }
  if (patch.mode !== undefined && !MODES.some((m) => m.value === patch.mode)) {
    throw new RangeError("That trigger mode does not exist.");
  }

  const keyIds = (keys as [number, number][]).map(([, id]) => id);
  const status = await client.readStatus();
  const system = status.aula?.systemMode === "macOS" ? 1 : 0;

  let travelMap = new Map((await client.readKeyTravel(0, system, keyIds) as AulaKeyTravelEntry[]).map((e) => [e.keyId, e]));
  let rtMap = new Map((await client.readRapidTrigger(0, system, keyIds) as AulaKeyRapidTriggerEntry[]).map((e) => [e.keyId, e]));
  let dzMap = new Map((await client.readDeadzone(keyIds) as AulaKeyDeadzoneEntry[]).map((e) => [e.keyId, e]));

  let rtEntries: AulaKeyRapidTriggerEntry[] | null = null;
  if (patch.mode !== undefined || patch.rtPress !== undefined || patch.rtRelease !== undefined) {
    const editingDistances = patch.rtPress !== undefined || patch.rtRelease !== undefined;
    rtEntries = keyIds.map((keyId) => {
      const prev = rtMap.get(keyId);
      const enabled = patch.mode !== undefined ? patch.mode === 1 : (prev?.enabled ?? false);
      if (editingDistances && !enabled) {
        throw new RangeError("Select Rapid trigger mode before changing Rapid trigger distances.");
      }
      const pressUm = patch.rtPress !== undefined ? Math.round(patch.rtPress * 1000) : (prev?.pressUm || 100);
      const releaseUm = patch.rtRelease !== undefined ? Math.round(patch.rtRelease * 1000) : (prev?.releaseUm || 100);
      return { keyId, enabled, pressUm: enabled ? pressUm : 0, releaseUm: enabled ? releaseUm : 0 };
    });
  }

  if (patch.travel !== undefined) {
    const travelUm = Math.round(patch.travel * 1000);
    const confirmed: AulaKeyTravelEntry[] = await client.setKeyTravel(
      0,
      system,
      keyIds.map((keyId) => ({ keyId, travelUm })),
    );
    travelMap = new Map(confirmed.map((e) => [e.keyId, e]));
  }

  if (rtEntries) {
    const confirmed: AulaKeyRapidTriggerEntry[] = await client.setRapidTrigger(0, system, rtEntries);
    rtMap = new Map(confirmed.map((e) => [e.keyId, e]));
  }

  if (patch.deadPress !== undefined || patch.deadRelease !== undefined) {
    const entries: AulaKeyDeadzoneEntry[] = keyIds.map((keyId) => {
      const prev = dzMap.get(keyId);
      return {
        keyId,
        topUm: patch.deadPress !== undefined ? Math.round(patch.deadPress * 1000) : (prev?.topUm ?? 26),
        bottomUm: patch.deadRelease !== undefined ? Math.round(patch.deadRelease * 1000) : (prev?.bottomUm ?? 25),
        enabled: prev?.enabled ?? true,
      };
    });
    const confirmed: AulaKeyDeadzoneEntry[] = await client.setDeadzone(entries);
    dzMap = new Map(confirmed.map((e) => [e.keyId, e]));
  }

  return (keys as [number, number][]).map(([row, col]) => ({
    row,
    col,
    actuation: packActuation(travelMap.get(col), rtMap.get(col), dzMap.get(col)),
  }));
}

// --- MINI60HE MAX (SONiX HFD 0xAA/0x55) ------------------------------------

const HFD_DEFAULT_EFFECT = 1;
const HFD_NO_SPEED_EFFECTS = new Set([1, 20]);
const HFD_NO_COLOR_EFFECTS = new Set([3, 4, 20]);
const hfdBeforeOff = new Map<string, number>();

const HFD_LAYOUT = AULA_HFD_MINI60_HE_MAX_KEYS;
const HFD_LAYOUT_BY_SLOT = new Map(HFD_LAYOUT.map((key) => [key.slot, key] as const));
const HFD_VALID_SLOTS = new Set(HFD_LAYOUT.map((key) => key.slot));
const HFD_LAYOUT_WIDTH = Math.max(...HFD_LAYOUT.map((key) => key.x + key.width));

/** Tagged keycodes used by the Desktop key picker for non-usage bindings. */
const HFD_CODE_DEFAULT = 0;
const HFD_CODE_DISABLED = 0x01000000;
const HFD_CODE_SOCD = 0x02000000;
const HFD_CODE_CONSUMER = 0x03000000;
const HFD_CODE_MOUSE = 0x04000000;
const HFD_CODE_FUNC = 0x05000000;
const HFD_CODE_RAW = 0x06000000;

const HFD_STANDARD_KEYS: readonly [number, string][] = [
  ...Array.from({ length: 26 }, (_, i) => [0x04 + i, String.fromCharCode(65 + i)] as [number, string]),
  ...Array.from({ length: 9 }, (_, i) => [0x1e + i, String(i + 1)] as [number, string]),
  [0x27, "0"],
  [0x28, "Enter"],
  [0x29, "Esc"],
  [0x2a, "Bksp"],
  [0x2b, "Tab"],
  [0x2c, "Space"],
  [0x2d, "-"],
  [0x2e, "="],
  [0x2f, "["],
  [0x30, "]"],
  [0x31, "\\"],
  [0x33, ";"],
  [0x34, "'"],
  [0x35, "`"],
  [0x36, ","],
  [0x37, "."],
  [0x38, "/"],
  [0x39, "Caps"],
  ...Array.from({ length: 12 }, (_, i) => [0x3a + i, `F${i + 1}`] as [number, string]),
  [0x46, "PrtSc"],
  [0x47, "ScrLk"],
  [0x48, "Pause"],
  [0x49, "Ins"],
  [0x4a, "Home"],
  [0x4b, "PgUp"],
  [0x4c, "Del"],
  [0x4d, "End"],
  [0x4e, "PgDn"],
  [0x4f, "Right"],
  [0x50, "Left"],
  [0x51, "Down"],
  [0x52, "Up"],
  [0x65, "Menu"],
];

const HFD_MODIFIER_KEYS: readonly [number, string][] = [
  [0xe0, "L-Ctrl"],
  [0xe1, "L-Shift"],
  [0xe2, "L-Alt"],
  [0xe3, "L-Win"],
  [0xe4, "R-Ctrl"],
  [0xe5, "R-Shift"],
  [0xe6, "R-Alt"],
  [0xe7, "R-Win"],
];

const HFD_HID_LABELS = new Map<number, string>([
  ...HFD_STANDARD_KEYS,
  ...HFD_MODIFIER_KEYS,
]);

function hfdHidLabel(usage: number): string {
  return HFD_HID_LABELS.get(usage) ?? `0x${usage.toString(16).toUpperCase()}`;
}

function formatHfdModLabel(modMask: number, usage: number): string {
  const parts: string[] = [];
  if (modMask & 0x11) parts.push("Ctrl");
  if (modMask & 0x22) parts.push("Shift");
  if (modMask & 0x44) parts.push("Alt");
  if (modMask & 0x88) parts.push("Win");
  parts.push(hfdHidLabel(usage));
  return parts.join("+");
}

function hfdKeyCategories() {
  return [
    {
      name: "Keys",
      keys: [
        { code: HFD_CODE_DEFAULT, label: "Default" },
        { code: HFD_CODE_DISABLED, label: "Disabled" },
        ...HFD_STANDARD_KEYS.map(([code, label]) => ({ code, label })),
      ],
    },
    {
      name: "Modifiers",
      keys: HFD_MODIFIER_KEYS.map(([code, label]) => ({ code, label })),
    },
  ];
}

function isHfdAssignableUsage(code: number): boolean {
  return code >= 0x04 && code <= 0xe7;
}

function describeHfdBinding(
  binding: AulaHfdKeyBinding | undefined,
  defaultLabel: string,
  defaultCode: number,
): { code: number; label: string } {
  if (!binding || binding.kind === "default") {
    return { code: defaultCode, label: defaultLabel };
  }
  switch (binding.kind) {
    case "disabled":
      return { code: HFD_CODE_DISABLED, label: "Disabled" };
    case "keyboard": {
      const modMask = binding.modMask & 0xff;
      const usage = binding.hidUsage & 0xff;
      return {
        code: modMask ? (modMask << 8) | usage : usage,
        label: modMask ? formatHfdModLabel(modMask, usage) : hfdHidLabel(usage),
      };
    }
    case "socd":
      return {
        code: HFD_CODE_SOCD | ((binding.mode & 0xff) << 16) | ((binding.hidKey1 & 0xff) << 8) | (binding.hidKey2 & 0xff),
        label: `SOCD ${hfdHidLabel(binding.hidKey1)}/${hfdHidLabel(binding.hidKey2)}`,
      };
    case "consumer":
      return { code: HFD_CODE_CONSUMER | (binding.usage & 0xffff), label: `Media 0x${binding.usage.toString(16).toUpperCase()}` };
    case "mouse":
      return { code: HFD_CODE_MOUSE | (binding.buttonMask & 0xff), label: "Mouse" };
    case "func":
      return { code: HFD_CODE_FUNC | ((binding.pageType & 0xff) << 8) | (binding.param1 & 0xff), label: "Fn" };
    case "raw":
      return { code: HFD_CODE_RAW | ((binding.pageType & 0xff) << 8) | (binding.param1 & 0xff), label: `0x${binding.pageType.toString(16).toUpperCase()}` };
  }
}

export function isAulaHfdClient(client: any): boolean {
  return typeof client?.readMagneticRt === "function" && typeof client?.readCustomLed === "function";
}

function hfdLightingEffectsList() {
  return AULA_HFD_LIGHTING_MODES.slice(1).map((name, i) => {
    const value = i + 1;
    return {
      value,
      name,
      speed: !HFD_NO_SPEED_EFFECTS.has(value),
      direction: false,
      colour: !HFD_NO_COLOR_EFFECTS.has(value),
      directions: null,
    };
  });
}

function describeHfdLighting(lighting: AulaHfdLightingState, memory: string) {
  const on = lighting.mode !== 0;
  if (on) hfdBeforeOff.set(memory, lighting.mode);
  return {
    on,
    effect: on ? lighting.mode : hfdBeforeOff.get(memory) ?? HFD_DEFAULT_EFFECT,
    brightness: Math.round((lighting.brightness / AULA_HFD_LIGHTING_MAX_BRIGHTNESS) * 100),
    speed: lighting.speed,
    speedMax: AULA_HFD_LIGHTING_MAX_SPEED,
    direction: lighting.direction,
    rainbow: lighting.randomColor,
    rgb: [lighting.red, lighting.green, lighting.blue],
    effects: hfdLightingEffectsList(),
  };
}

function hfdMemoryKey(client: any, scope?: string): string {
  return scope ?? String(client.device.productId);
}

async function readHfdLights(client: any, scope?: string) {
  const status = await client.readStatus();
  const lighting: AulaHfdLightingState | null = status.aulaHfd?.lighting ?? null;
  if (!lighting) throw new Error("The keyboard did not report its lighting.");
  return describeHfdLighting(lighting, hfdMemoryKey(client, scope));
}

function quantizeHfdBrightness(wantedPct: number, currentLevel?: number): number {
  const max = AULA_HFD_LIGHTING_MAX_BRIGHTNESS;
  const scaled = (wantedPct / 100) * max;
  if (currentLevel === undefined) return Math.round(scaled);
  const currentPct = Math.round((currentLevel / max) * 100);
  if (wantedPct < currentPct) return Math.max(0, Math.min(currentLevel - 1, Math.floor(scaled)));
  if (wantedPct > currentPct) return Math.min(max, Math.max(currentLevel + 1, Math.ceil(scaled)));
  return currentLevel;
}

async function setHfdLights(client: any, wanted: any, scope?: string) {
  const rgb: unknown[] = Array.isArray(wanted.rgb) ? wanted.rgb : [];
  const effect = Number(wanted.effect);
  if (
    !Number.isInteger(effect) || effect < 1 || effect >= AULA_HFD_LIGHTING_MODES.length
    || typeof wanted.on !== "boolean" || typeof wanted.rainbow !== "boolean"
    || !Number.isInteger(wanted.brightness) || wanted.brightness < 0 || wanted.brightness > 100
    || !Number.isInteger(wanted.speed) || wanted.speed < 0 || wanted.speed > AULA_HFD_LIGHTING_MAX_SPEED
    || rgb.length !== 3 || !rgb.every(byte)
  ) {
    throw new RangeError("That lighting value is out of range.");
  }
  const [red, green, blue] = rgb as number[];
  const memory = hfdMemoryKey(client, scope);
  const status = await client.readStatus();
  const brightness = quantizeHfdBrightness(wanted.brightness, status.aulaHfd?.lighting?.brightness);
  const confirmed: AulaHfdLightingState = await client.setLighting({
    mode: wanted.on ? effect : 0,
    randomColor: wanted.rainbow,
    red,
    green,
    blue,
    brightness,
    speed: wanted.speed,
  });
  if (!wanted.on) hfdBeforeOff.set(memory, effect);
  return describeHfdLighting(confirmed, memory);
}

async function readHfdKeyColours(client: any) {
  const entries: AulaHfdCustomLedEntry[] = await client.readCustomLed();
  const rgbMap = new Map(entries.map((entry) => [entry.slot, entry] as const));
  return {
    layer: 0,
    layers: 1,
    width: HFD_LAYOUT_WIDTH,
    keys: HFD_LAYOUT.map((key) => {
      const c = rgbMap.get(key.slot) ?? { red: 0, green: 0, blue: 0 };
      return {
        row: key.row,
        col: key.slot,
        x: key.x,
        y: key.row,
        w: key.width,
        label: key.label,
        colour: [c.red, c.green, c.blue],
      };
    }),
    categories: [],
  };
}

async function setHfdKeyColours(client: any, args: any, scope?: string) {
  const rgb: unknown[] = Array.isArray(args.rgb) ? args.rgb : [];
  const slots: unknown[] = Array.isArray(args.keys) ? args.keys : [];
  if (
    rgb.length !== 3 || !rgb.every(byte)
    || slots.length === 0 || !slots.every((slot) => Number.isInteger(slot) && HFD_VALID_SLOTS.has(slot as number))
  ) {
    throw new RangeError("Those keys or that colour can't be set.");
  }
  const [red, green, blue] = rgb as number[];
  const written: AulaHfdCustomLedEntry[] = await client.setCustomLed(
    (slots as number[]).map((slot) => ({ slot, red, green, blue })),
  );
  const status = await client.readStatus();
  const lighting: AulaHfdLightingState | null = status.aulaHfd?.lighting ?? null;
  if (!lighting) {
    throw new Error("Per-key colours were saved, but the keyboard did not report its lighting mode.");
  }
  const writtenMap = new Map(written.map((entry) => [entry.slot, entry] as const));
  return {
    keys: (slots as number[]).map((col) => {
      const c = writtenMap.get(col) ?? { red, green, blue };
      return { col, colour: [c.red, c.green, c.blue] };
    }),
    lights: describeHfdLighting(lighting, hfdMemoryKey(client, scope)),
  };
}

const HFD_LAYERS = ["Normal", "Fn"] as const;

const HFD_FIELDS = [
  { id: "travel", name: "Actuation point", hint: "How far a key goes down before it registers.", min: 0.1, max: 3.8, step: 0.01 },
  { id: "rtPress", name: "Rapid trigger: press", hint: "How far back down it registers again.", min: 0.02, max: 2.0, step: 0.01 },
  { id: "rtRelease", name: "Rapid trigger: release", hint: "How far up it lets go.", min: 0.02, max: 2.0, step: 0.01 },
] as const;

const HFD_MODES = [
  { value: 0, label: "Standard" },
  { value: 1, label: "Rapid trigger" },
  { value: 2, label: "Continuous RT" },
] as const;

function packHfdActuation(rt?: AulaHfdMagneticRtEntry) {
  const mode = rt?.rapidTriggerEnabled ? (rt.continuousRt ? 2 : 1) : 0;
  return {
    travel: rt?.actuationMm ?? 1.0,
    rtPress: rt?.rapidTriggerEnabled && rt.pressRtMm >= 0.02 ? rt.pressRtMm : 0,
    rtRelease: rt?.rapidTriggerEnabled && rt.releaseRtMm >= 0.02 ? rt.releaseRtMm : 0,
    mode,
  };
}

async function readHfdKeys(client: any, layerArg?: unknown) {
  const layer = Number.isInteger(layerArg) && (layerArg as number) >= 0 && (layerArg as number) < HFD_LAYERS.length
    ? (layerArg as number)
    : 0;
  const matrix: AulaHfdKeyBinding[] = await client.readKeyMatrix(layer === 1 ? "fn" : "main");
  const rtEntries: AulaHfdMagneticRtEntry[] = await client.readMagneticRt();
  const bindingMap = new Map(matrix.map((entry) => [entry.slot, entry] as const));
  const rtMap = new Map(rtEntries.map((entry) => [entry.slot, entry] as const));

  return {
    layer,
    layers: HFD_LAYERS.length,
    layerNames: HFD_LAYERS,
    width: HFD_LAYOUT_WIDTH,
    stored: true,
    fields: HFD_FIELDS,
    modes: HFD_MODES,
    categories: hfdKeyCategories(),
    keys: HFD_LAYOUT.map((key) => {
      const standardCode = layer === 1 ? HFD_CODE_DEFAULT : (key.defaultHidUsage || HFD_CODE_DEFAULT);
      const standardLabel = layer === 1 ? "Default" : key.label;
      const described = describeHfdBinding(bindingMap.get(key.slot), standardLabel, standardCode);
      return {
        row: key.row,
        col: key.slot,
        x: key.x,
        y: key.row,
        w: key.width,
        code: described.code,
        label: described.label,
        standard: standardCode,
        standardLabel,
        actuation: packHfdActuation(rtMap.get(key.slot)),
      };
    }),
  };
}

async function setHfdKey(client: any, args: any) {
  const { layer, col, code } = args;
  const key = Number.isInteger(col) ? HFD_LAYOUT_BY_SLOT.get(col) : undefined;
  const isKeyboardCode = Number.isInteger(code) && (code & ~0xffff) === 0 && isHfdAssignableUsage(code & 0xff);
  if (
    !Number.isInteger(layer) || layer < 0 || layer >= HFD_LAYERS.length
    || !key
    || !Number.isInteger(code) || (code !== HFD_CODE_DEFAULT && code !== HFD_CODE_DISABLED && !isKeyboardCode)
  ) {
    throw new RangeError("That key can't be assigned.");
  }
  const modMask = isKeyboardCode ? (code >> 8) & 0xff : 0;
  const hidUsage = isKeyboardCode ? code & 0xff : 0;
  const binding: AulaHfdKeyBinding =
    code === HFD_CODE_DEFAULT || (layer === 0 && modMask === 0 && key.defaultHidUsage > 0 && hidUsage === key.defaultHidUsage)
      ? { slot: key.slot, kind: "default" }
      : code === HFD_CODE_DISABLED
        ? { slot: key.slot, kind: "disabled" }
        : { slot: key.slot, kind: "keyboard", hidUsage, modMask };

  const confirmed: AulaHfdKeyBinding[] = await client.setKeyMatrix([binding], layer === 1 ? "fn" : "main");
  const actual = confirmed.find((entry) => entry.slot === key.slot) ?? binding;
  const standardCode = layer === 1 ? HFD_CODE_DEFAULT : (key.defaultHidUsage || HFD_CODE_DEFAULT);
  const standardLabel = layer === 1 ? "Default" : key.label;
  const described = describeHfdBinding(actual, standardLabel, standardCode);
  return { row: args.row ?? key.row, col: key.slot, code: described.code, label: described.label };
}

async function setHfdActuation(client: any, args: any) {
  const keys: unknown[] = Array.isArray(args.keys) ? args.keys : [];
  const patch: Record<string, number> = args.patch ?? {};
  const known = new Set<string>([...HFD_FIELDS.map((f) => f.id), "mode"]);
  if (
    keys.length === 0 || Object.keys(patch).length === 0
    || Object.keys(patch).some((name) => !known.has(name) || !Number.isFinite(patch[name]))
    || !keys.every((k) => Array.isArray(k) && Number.isInteger(k[1]) && HFD_VALID_SLOTS.has(k[1]))
  ) {
    throw new RangeError("Those keys or values can't be set.");
  }
  for (const field of HFD_FIELDS) {
    const value = patch[field.id];
    if (value !== undefined && (value < field.min - 1e-9 || value > field.max + 1e-9)) {
      throw new RangeError(`${field.name} must be ${field.min} to ${field.max} mm.`);
    }
  }
  if (patch.mode !== undefined && !HFD_MODES.some((m) => m.value === patch.mode)) {
    throw new RangeError("That trigger mode does not exist.");
  }

  const current: AulaHfdMagneticRtEntry[] = await client.readMagneticRt();
  const currentMap = new Map(current.map((entry) => [entry.slot, entry] as const));
  const editingDistances = patch.rtPress !== undefined || patch.rtRelease !== undefined;

  const updates: AulaHfdMagneticRtPatch[] = (keys as [number, number][]).map(([, slot]) => {
    const prev = currentMap.get(slot);
    if (!prev || prev.axisType === 0) {
      throw new RangeError(`Slot ${slot} does not have a magnetic switch axis.`);
    }
    const prevMode = prev.rapidTriggerEnabled ? (prev.continuousRt ? 2 : 1) : 0;
    const mode = patch.mode !== undefined ? patch.mode : prevMode;
    if (editingDistances && mode === 0) {
      throw new RangeError("Select Rapid trigger mode before changing Rapid trigger distances.");
    }
    const rtOn = mode > 0;
    const update: AulaHfdMagneticRtPatch = {
      slot,
      rapidTriggerEnabled: rtOn,
      continuousRt: mode === 2,
    };
    if (patch.travel !== undefined) update.actuationMm = Number(patch.travel.toFixed(2));
    if (rtOn) {
      update.pressRtMm = patch.rtPress !== undefined
        ? Number(patch.rtPress.toFixed(2))
        : (prev.pressRtMm >= 0.02 ? prev.pressRtMm : 0.1);
      update.releaseRtMm = patch.rtRelease !== undefined
        ? Number(patch.rtRelease.toFixed(2))
        : (prev.releaseRtMm >= 0.02 ? prev.releaseRtMm : 0.1);
    }
    return update;
  });

  const confirmed: AulaHfdMagneticRtEntry[] = await client.setMagneticRt(updates);
  const confirmedMap = new Map(confirmed.map((entry) => [entry.slot, entry] as const));
  return (keys as [number, number][]).map(([row, col]) => ({
    row,
    col,
    actuation: packHfdActuation(confirmedMap.get(col)),
  }));
}

const HFD_SOCD_PAIRS = [
  { id: "ad", label: "A / D", slot1: 49, slot2: 51, hidKey1: 0x04, hidKey2: 0x07 },
  { id: "ws", label: "W / S", slot1: 34, slot2: 50, hidKey1: 0x1a, hidKey2: 0x16 },
] as const;

const HFD_SOCD_OPTIONS = [
  { value: 0, label: "Off" },
  { value: AULA_HFD_SOCD_MODES.lastInputPriority, label: "Last input" },
  { value: AULA_HFD_SOCD_MODES.key1Priority, label: "First key priority" },
  { value: AULA_HFD_SOCD_MODES.key2Priority, label: "Second key priority" },
  { value: AULA_HFD_SOCD_MODES.cancel, label: "Neutral (cancel)" },
];

function pairSocdMode(
  matrix: readonly AulaHfdKeyBinding[],
  pair: (typeof HFD_SOCD_PAIRS)[number],
): number {
  const bySlot = new Map(matrix.map((entry) => [entry.slot, entry] as const));
  const first = bySlot.get(pair.slot1);
  const second = bySlot.get(pair.slot2);
  if (
    first?.kind !== "socd" || second?.kind !== "socd"
    || first.mode !== second.mode
    || first.hidKey1 !== second.hidKey1 || first.hidKey2 !== second.hidKey2
    || first.mode < 1 || first.mode > 4
  ) return 0;
  const reversed = first.hidKey1 === pair.hidKey2 && first.hidKey2 === pair.hidKey1;
  const matches = reversed || (first.hidKey1 === pair.hidKey1 && first.hidKey2 === pair.hidKey2);
  if (!matches) return 0;
  if (reversed && first.mode === AULA_HFD_SOCD_MODES.key1Priority) return AULA_HFD_SOCD_MODES.key2Priority;
  if (reversed && first.mode === AULA_HFD_SOCD_MODES.key2Priority) return AULA_HFD_SOCD_MODES.key1Priority;
  return first.mode;
}

async function hfdSections(client: any, status: any) {
  const gameMode: AulaHfdGameModeSettings | undefined = status.aulaHfd?.gameMode;
  if (!gameMode) return [];
  const matrix: AulaHfdKeyBinding[] | null = typeof client?.readKeyMatrix === "function"
    ? await client.readKeyMatrix("main").catch(() => null)
    : null;

  return [
    ...(matrix ? [{
      title: "Opposing keys",
      controls: HFD_SOCD_PAIRS.map((pair) => choice(
        `pair.${pair.id}`,
        pair.label,
        pairSocdMode(matrix, pair),
        HFD_SOCD_OPTIONS,
        "SOCD decides what happens when both opposing keys are held at the same time.",
        HFD_PREFIX,
      )),
    }] : []),
    {
      title: "System",
      controls: [
        choice(
          "system",
          "Operating system",
          gameMode.systemMode === "macos" ? 1 : 0,
          [{ value: 0, label: "Windows" }, { value: 1, label: "macOS" }],
          undefined,
          HFD_PREFIX,
        ),
      ],
    },
    {
      title: "Performance",
      controls: [
        number("topDeadzone", "Top dead zone", gameMode.topDeadzoneMm, 0, 1, 0.05, 2, "mm", undefined, HFD_PREFIX),
        number("bottomDeadzone", "Bottom dead zone", gameMode.bottomDeadzoneMm, 0, 1, 0.05, 2, "mm", undefined, HFD_PREFIX),
        toggle("stability", "Stability mode", gameMode.stabilityMode, undefined, HFD_PREFIX),
        toggle("autoCal", "Auto calibration", gameMode.autoCalibration, undefined, HFD_PREFIX),
        toggle("nkro", "NKRO", gameMode.nkroEnabled, undefined, HFD_PREFIX),
      ],
    },
    {
      title: "Game mode",
      controls: [
        toggle("lockWin", "Lock Windows key", gameMode.disableWinKey, undefined, HFD_PREFIX),
        toggle("lockAltTab", "Lock Alt+Tab", gameMode.disableAltTab, undefined, HFD_PREFIX),
        toggle("lockAltF4", "Lock Alt+F4", gameMode.disableAltF4, undefined, HFD_PREFIX),
      ],
    },
    {
      title: "Power",
      controls: [
        number("sleep", "Sleep after", gameMode.sleepMinutes, 0, 30, 1, 0, "min", "Never", HFD_PREFIX),
      ],
    },
  ];
}

async function writeHfdKeyboard(client: any, action: string, value: unknown): Promise<void> {
  const id = action.slice(`control:${HFD_PREFIX}`.length);
  const pairMatch = /^pair\.(.+)$/.exec(id);
  if (pairMatch) {
    const pair = HFD_SOCD_PAIRS.find((entry) => entry.id === pairMatch[1]);
    if (!pair) throw new Error(`Unknown SOCD pair ${pairMatch[1]}.`);
    if (!Number.isInteger(value) || (value as number) < 0 || (value as number) > 4) {
      throw new RangeError("Pick how the pair behaves.");
    }
    if (value === 0) {
      const matrix: AulaHfdKeyBinding[] = await client.readKeyMatrix("main");
      const toClear = matrix
        .filter((entry) =>
          (entry.slot === pair.slot1 || entry.slot === pair.slot2)
          && entry.kind === "socd"
          && ((entry.hidKey1 === pair.hidKey1 && entry.hidKey2 === pair.hidKey2)
            || (entry.hidKey1 === pair.hidKey2 && entry.hidKey2 === pair.hidKey1)),
        )
        .map((entry) => ({ slot: entry.slot, kind: "default" as const }));
      if (toClear.length > 0) await client.setKeyMatrix(toClear, "main");
      return;
    }
    await client.setSocdPair({
      slot1: pair.slot1,
      slot2: pair.slot2,
      hidKey1: pair.hidKey1,
      hidKey2: pair.hidKey2,
      mode: value as AulaHfdSocdModeCode,
    });
    return;
  }
  switch (id) {
    case "system":
      if (value !== 0 && value !== 1) throw new RangeError("Pick Windows or macOS.");
      await client.setGameMode({ systemMode: value === 1 ? "macos" : "windows" });
      return;
    case "topDeadzone":
      if (typeof value !== "number" || !Number.isFinite(value) || value < 0 || value > 1) {
        throw new RangeError("Top dead zone must be 0 to 1.00 mm.");
      }
      await client.setGameMode({ topDeadzoneMm: Number(value.toFixed(2)) });
      return;
    case "bottomDeadzone":
      if (typeof value !== "number" || !Number.isFinite(value) || value < 0 || value > 1) {
        throw new RangeError("Bottom dead zone must be 0 to 1.00 mm.");
      }
      await client.setGameMode({ bottomDeadzoneMm: Number(value.toFixed(2)) });
      return;
    case "stability":
      await client.setGameMode({ stabilityMode: Boolean(value) });
      return;
    case "autoCal":
      await client.setGameMode({ autoCalibration: Boolean(value) });
      return;
    case "nkro":
      await client.setGameMode({ nkroEnabled: Boolean(value) });
      return;
    case "lockWin":
      await client.setGameMode({ disableWinKey: Boolean(value) });
      return;
    case "lockAltTab":
      await client.setGameMode({ disableAltTab: Boolean(value) });
      return;
    case "lockAltF4":
      await client.setGameMode({ disableAltF4: Boolean(value) });
      return;
    case "sleep":
      if (!Number.isInteger(value) || (value as number) < 0 || (value as number) > 30) {
        throw new RangeError("Sleep timeout must be 0 to 30 min.");
      }
      await client.setGameMode({ sleepMinutes: value as number });
      return;
    default:
      throw new Error(`Unknown AULA HFD keyboard control ${id}.`);
  }
}

// --- Settings sections & shared dispatch -----------------------------------

export async function aulaSections(status: any, client?: any) {
  if (status.aulaHfd) return hfdSections(client, status);
  const aula = status.aula;
  if (!aula) return [];
  const profileCount = status.profileCount ?? 3;
  const activeProfile = status.activeProfile ?? 0;

  return [
    {
      title: "Profile",
      controls: [
        choice(
          "profile",
          "Active profile",
          activeProfile,
          Array.from({ length: profileCount }, (_, i) => ({ value: i, label: `Profile ${i + 1}` })),
          "Each onboard profile keeps its own actuation, rapid trigger and lighting.",
        ),
      ],
    },
    {
      title: "System",
      controls: [
        choice(
          "system",
          "Operating system",
          aula.systemMode === "macOS" ? 1 : 0,
          [{ value: 0, label: "Windows" }, { value: 1, label: "macOS" }],
        ),
      ],
    },
  ];
}

export function aulaLightingSections(status: any) {
  const side: AulaLightingState | null = status.aula?.sideLighting ?? null;
  if (!side) return [];
  return [
    {
      title: "Side lighting",
      controls: [
        choice(
          "sideMode",
          "Effect",
          side.mode,
          AULA_SIDE_LIGHTING_MODES.map((label, value) => ({ value, label })),
        ),
        toggle("sideColorful", "Colorful", side.colorful),
        choice(
          "sideBrightness",
          "Brightness",
          side.brightness,
          Array.from({ length: AULA_SIDE_LIGHTING_MAX_BRIGHTNESS + 1 }, (_, value) => ({ value, label: `${value + 1}` })),
        ),
        choice(
          "sideSpeed",
          "Speed",
          side.speed,
          Array.from({ length: AULA_LIGHTING_MAX_SPEED + 1 }, (_, value) => ({ value, label: `${value + 1}` })),
        ),
      ],
    },
  ];
}

export async function writeAulaKeyboard(client: any, action: string, value: unknown, status?: any): Promise<void> {
  if (action.startsWith(`control:${HFD_PREFIX}`)) {
    if (!isAulaHfdClient(client)) throw new Error("This control requires an AULA HFD keyboard.");
    await writeHfdKeyboard(client, action, value);
    return;
  }
  if (isAulaHfdClient(client)) throw new Error("This control requires an AULA HERO 68 XS.");
  const id = action.slice(`control:${PREFIX}`.length);
  if (id === "profile") {
    if (!Number.isInteger(value)) throw new RangeError("Pick a profile.");
    await client.setActiveProfile(value);
    return;
  }
  if (id === "system") {
    if (value !== 0 && value !== 1) throw new RangeError("Pick Windows or macOS.");
    await client.setSystemMode(value === 1 ? "macOS" : "Windows");
    return;
  }
  if (id === "sideMode" || id === "sideColorful" || id === "sideBrightness" || id === "sideSpeed") {
    const current: AulaLightingState = status.aula?.sideLighting ?? {
      mode: 1, colorful: true, r: 0, g: 0, b: 0, brightness: 2, speed: 1,
    };
    const next: AulaLightingState = { ...current };
    if (id === "sideMode") next.mode = Number(value);
    if (id === "sideColorful") next.colorful = Boolean(value);
    if (id === "sideBrightness") next.brightness = Number(value);
    if (id === "sideSpeed") next.speed = Number(value);
    await client.setLighting("side", next);
    return;
  }
  throw new Error(`Unknown AULA keyboard control ${id}.`);
}

export async function aulaOp(client: any, op: string, args: any, scope?: string): Promise<unknown> {
  const hfd = isAulaHfdClient(client);
  switch (op) {
    case "lighting":
      return hfd ? readHfdLights(client, scope) : readLights(client);
    case "setLighting":
      return hfd ? setHfdLights(client, args, scope) : setLights(client, args);
    case "keys":
      return hfd ? readHfdKeys(client, args?.layer) : readKeys(client, args?.layer);
    case "setKey":
      return hfd ? setHfdKey(client, args) : setKey(client, args);
    case "setActuation":
      return hfd ? setHfdActuation(client, args) : setActuation(client, args);
    case "save":
      return true;
    case "keyColours":
      return hfd ? readHfdKeyColours(client) : readKeyColours(client);
    case "setKeyColours":
      return hfd ? setHfdKeyColours(client, args, scope) : setKeyColours(client, args);
    default:
      throw new Error(`Unknown keyboard operation ${op}`);
  }
}
