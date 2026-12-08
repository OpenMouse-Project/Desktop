// AULA HERO 68 XS (8K wireless receiver, 372E:106C, Bytech V3 / Wireless8K):
// main & side lighting, per-key RGB, 68-key actuation / rapid trigger /
// deadzone, key remapping, polling rate, onboard profile and OS mode.
// Every write is confirmed by independent read-back in the driver.

import {
  AULA_HERO_68_XS_KEYS,
  AULA_LIGHTING_MAX_SPEED,
  AULA_MAIN_LIGHTING_MAX_BRIGHTNESS,
  AULA_MAIN_LIGHTING_MODES,
  AULA_POLLING_RATES,
  AULA_SIDE_LIGHTING_MAX_BRIGHTNESS,
  AULA_SIDE_LIGHTING_MODES,
  type AulaKeyDeadzoneEntry,
  type AulaKeyRapidTriggerEntry,
  type AulaKeyRgbEntry,
  type AulaKeyTravelEntry,
  type AulaKeymapEntry,
  type AulaLightingState,
} from "@openmouse/keyboard-protocol/aula";

export const AULA_FEATURES = { actuation: true, remap: true, lighting: true };

const CUSTOM_EFFECT = 19;
const DEFAULT_EFFECT = 1;
const NO_SPEED_EFFECTS = new Set([1, 19]);
const NO_COLOR_EFFECTS = new Set([3, 15, 16, 19]);
const beforeOff = new Map<string, number>();

const byte = (value: unknown): value is number =>
  Number.isInteger(value) && (value as number) >= 0 && (value as number) <= 255;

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

// --- Main lighting & per-key RGB -------------------------------------------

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

// --- Keys, actuation, rapid trigger & deadzone -----------------------------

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

// --- Settings sections -----------------------------------------------------

const PREFIX = "aula.kb.";
export const isAulaKeyboardControl = (action: string) => action.startsWith(`control:${PREFIX}`);

const toggle = (id: string, label: string, current: boolean, description?: string) => ({
  id: PREFIX + id, label, kind: "toggle", current, description,
});
const choice = (id: string, label: string, current: number, options: { value: number; label: string }[], description?: string) => ({
  id: PREFIX + id, label, kind: "choice", current, options, description,
});

export function aulaSections(status: any) {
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
      title: "Performance",
      controls: [
        choice(
          "polling",
          "Polling rate",
          aula.pollingRateHz ?? 1000,
          AULA_POLLING_RATES.map((hz) => ({ value: hz, label: `${hz} Hz` })),
          "Confirmed by read-back on the 8K wireless receiver.",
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

export async function writeAulaKeyboard(client: any, action: string, value: unknown): Promise<void> {
  const id = action.slice(`control:${PREFIX}`.length);
  if (id === "profile") {
    if (!Number.isInteger(value)) throw new RangeError("Pick a profile.");
    await client.setActiveProfile(value);
    return;
  }
  if (id === "polling") {
    if (!Number.isInteger(value)) throw new RangeError("Pick a polling rate.");
    await client.setPollingRate(value);
    return;
  }
  if (id === "system") {
    if (value !== 0 && value !== 1) throw new RangeError("Pick Windows or macOS.");
    await client.setSystemMode(value === 1 ? "macOS" : "Windows");
    return;
  }
  if (id === "sideMode" || id === "sideColorful" || id === "sideBrightness" || id === "sideSpeed") {
    const status = await client.readStatus();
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

export async function aulaOp(client: any, op: string, args: any): Promise<unknown> {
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
    case "save":
      return true;
    case "keyColours":
      return readKeyColours(client);
    case "setKeyColours":
      return setKeyColours(client, args);
    default:
      throw new Error(`Unknown keyboard operation ${op}`);
  }
}
