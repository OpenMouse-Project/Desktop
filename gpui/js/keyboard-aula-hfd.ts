// AULA MINI60HE MAX (SONiX HFD 0xAA/0x55 over USB 0C45:80A1 or the 2.4 GHz
// receiver 0C45:FEFC): lighting, per-key RGB, 61-key actuation / rapid trigger /
// continuous RT, key remapping (Normal + Fn), SOCD pairs and game-mode settings.
// Every write is confirmed by independent read-back in the driver.

import {
  AULA_HFD_LIGHTING_MAX_BRIGHTNESS,
  AULA_HFD_LIGHTING_MAX_SPEED,
  AULA_HFD_LIGHTING_MODES,
  AULA_HFD_MINI60_HE_MAX_KEYS,
  AULA_HFD_SOCD_MODES,
  type AulaHfdCustomLedEntry,
  type AulaHfdGameModeSettings,
  type AulaHfdKeyBinding,
  type AulaHfdLightingState,
  type AulaHfdMagneticRtEntry,
  type AulaHfdMagneticRtPatch,
  type AulaHfdSocdModeCode,
} from "@openmouse/keyboard-protocol/aula";

export const AULA_HFD_FEATURES = { actuation: true, remap: true, lighting: true };

const DEFAULT_EFFECT = 1;
const NO_SPEED_EFFECTS = new Set([1, 20]);
const NO_COLOR_EFFECTS = new Set([3, 4, 20]);
const beforeOff = new Map<string, number>();

const byte = (value: unknown): value is number =>
  Number.isInteger(value) && (value as number) >= 0 && (value as number) <= 255;

const LAYOUT = AULA_HFD_MINI60_HE_MAX_KEYS;
const LAYOUT_BY_SLOT = new Map(LAYOUT.map((key) => [key.slot, key] as const));
const VALID_SLOTS = new Set(LAYOUT.map((key) => key.slot));
const LAYOUT_WIDTH = Math.max(...LAYOUT.map((key) => key.x + key.width));

/** Tagged keycodes used by the Desktop key picker for non-usage bindings. */
const CODE_DEFAULT = 0;
const CODE_DISABLED = 0x01000000;
const CODE_SOCD = 0x02000000;
const CODE_CONSUMER = 0x03000000;
const CODE_MOUSE = 0x04000000;
const CODE_FUNC = 0x05000000;
const CODE_RAW = 0x06000000;

const STANDARD_KEYS: readonly [number, string][] = [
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

const MODIFIER_KEYS: readonly [number, string][] = [
  [0xe0, "L-Ctrl"],
  [0xe1, "L-Shift"],
  [0xe2, "L-Alt"],
  [0xe3, "L-Win"],
  [0xe4, "R-Ctrl"],
  [0xe5, "R-Shift"],
  [0xe6, "R-Alt"],
  [0xe7, "R-Win"],
];

const HID_LABELS = new Map<number, string>([
  ...STANDARD_KEYS,
  ...MODIFIER_KEYS,
]);

function hidLabel(usage: number): string {
  return HID_LABELS.get(usage) ?? `0x${usage.toString(16).toUpperCase()}`;
}

function formatModLabel(modMask: number, usage: number): string {
  const parts: string[] = [];
  if (modMask & 0x11) parts.push("Ctrl");
  if (modMask & 0x22) parts.push("Shift");
  if (modMask & 0x44) parts.push("Alt");
  if (modMask & 0x88) parts.push("Win");
  parts.push(hidLabel(usage));
  return parts.join("+");
}

function keyCategories() {
  return [
    {
      name: "Keys",
      keys: [
        { code: CODE_DEFAULT, label: "Default" },
        { code: CODE_DISABLED, label: "Disabled" },
        ...STANDARD_KEYS.map(([code, label]) => ({ code, label })),
      ],
    },
    {
      name: "Modifiers",
      keys: MODIFIER_KEYS.map(([code, label]) => ({ code, label })),
    },
  ];
}

function isAssignableUsage(code: number): boolean {
  return code >= 0x04 && code <= 0xe7;
}

function describeBinding(
  binding: AulaHfdKeyBinding | undefined,
  defaultLabel: string,
  defaultCode: number,
): { code: number; label: string } {
  if (!binding || binding.kind === "default") {
    return { code: defaultCode, label: defaultLabel };
  }
  switch (binding.kind) {
    case "disabled":
      return { code: CODE_DISABLED, label: "Disabled" };
    case "keyboard": {
      const modMask = binding.modMask & 0xff;
      const usage = binding.hidUsage & 0xff;
      return {
        code: modMask ? (modMask << 8) | usage : usage,
        label: modMask ? formatModLabel(modMask, usage) : hidLabel(usage),
      };
    }
    case "socd":
      return {
        code: CODE_SOCD | ((binding.mode & 0xff) << 16) | ((binding.hidKey1 & 0xff) << 8) | (binding.hidKey2 & 0xff),
        label: `SOCD ${hidLabel(binding.hidKey1)}/${hidLabel(binding.hidKey2)}`,
      };
    case "consumer":
      return { code: CODE_CONSUMER | (binding.usage & 0xffff), label: `Media 0x${binding.usage.toString(16).toUpperCase()}` };
    case "mouse":
      return { code: CODE_MOUSE | (binding.buttonMask & 0xff), label: "Mouse" };
    case "func":
      return { code: CODE_FUNC | ((binding.pageType & 0xff) << 8) | (binding.param1 & 0xff), label: "Fn" };
    case "raw":
      return { code: CODE_RAW | ((binding.pageType & 0xff) << 8) | (binding.param1 & 0xff), label: `0x${binding.pageType.toString(16).toUpperCase()}` };
  }
}

export function isAulaHfdClient(client: any): boolean {
  return typeof client?.readMagneticRt === "function" && typeof client?.readCustomLed === "function";
}

// --- Lighting & per-key RGB ------------------------------------------------

function lightingEffectsList() {
  return AULA_HFD_LIGHTING_MODES.slice(1).map((name, i) => {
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

function describeHfdLighting(lighting: AulaHfdLightingState, memory: string) {
  const on = lighting.mode !== 0;
  if (on) beforeOff.set(memory, lighting.mode);
  return {
    on,
    effect: on ? lighting.mode : beforeOff.get(memory) ?? DEFAULT_EFFECT,
    brightness: Math.round((lighting.brightness / AULA_HFD_LIGHTING_MAX_BRIGHTNESS) * 100),
    speed: lighting.speed,
    speedMax: AULA_HFD_LIGHTING_MAX_SPEED,
    direction: lighting.direction,
    rainbow: lighting.randomColor,
    rgb: [lighting.red, lighting.green, lighting.blue],
    effects: lightingEffectsList(),
  };
}

async function readLights(client: any) {
  const status = await client.readStatus();
  const lighting: AulaHfdLightingState | null = status.aulaHfd?.lighting ?? null;
  if (!lighting) throw new Error("The keyboard did not report its lighting.");
  return describeHfdLighting(lighting, String(client.device.productId));
}

function quantizeBrightness(wantedPct: number, currentLevel?: number): number {
  const max = AULA_HFD_LIGHTING_MAX_BRIGHTNESS;
  const scaled = (wantedPct / 100) * max;
  if (currentLevel === undefined) return Math.round(scaled);
  const currentPct = Math.round((currentLevel / max) * 100);
  if (wantedPct < currentPct) return Math.max(0, Math.min(currentLevel - 1, Math.floor(scaled)));
  if (wantedPct > currentPct) return Math.min(max, Math.max(currentLevel + 1, Math.ceil(scaled)));
  return currentLevel;
}

async function setLights(client: any, wanted: any) {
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
  const memory = String(client.device.productId);
  const status = await client.readStatus();
  const brightness = quantizeBrightness(wanted.brightness, status.aulaHfd?.lighting?.brightness);
  const confirmed: AulaHfdLightingState = await client.setLighting({
    mode: wanted.on ? effect : 0,
    randomColor: wanted.rainbow,
    red,
    green,
    blue,
    brightness,
    speed: wanted.speed,
  });
  if (!wanted.on) beforeOff.set(memory, effect);
  return describeHfdLighting(confirmed, memory);
}

async function readKeyColours(client: any) {
  const entries: AulaHfdCustomLedEntry[] = await client.readCustomLed();
  const rgbMap = new Map(entries.map((entry) => [entry.slot, entry] as const));
  return {
    layer: 0,
    layers: 1,
    width: LAYOUT_WIDTH,
    keys: LAYOUT.map((key) => {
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

async function setKeyColours(client: any, args: any) {
  const rgb: unknown[] = Array.isArray(args.rgb) ? args.rgb : [];
  const slots: unknown[] = Array.isArray(args.keys) ? args.keys : [];
  if (
    rgb.length !== 3 || !rgb.every(byte)
    || slots.length === 0 || !slots.every((slot) => Number.isInteger(slot) && VALID_SLOTS.has(slot as number))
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
    lights: describeHfdLighting(lighting, String(client.device.productId)),
  };
}

// --- Keys, actuation, rapid trigger & continuous RT ------------------------

const LAYERS = ["Normal", "Fn"] as const;

const FIELDS = [
  { id: "travel", name: "Actuation point", hint: "How far a key goes down before it registers.", min: 0.1, max: 3.8, step: 0.01 },
  { id: "rtPress", name: "Rapid trigger: press", hint: "How far back down it registers again.", min: 0.02, max: 2.0, step: 0.01 },
  { id: "rtRelease", name: "Rapid trigger: release", hint: "How far up it lets go.", min: 0.02, max: 2.0, step: 0.01 },
] as const;

const MODES = [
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

async function readKeys(client: any, layerArg?: unknown) {
  const layer = Number.isInteger(layerArg) && (layerArg as number) >= 0 && (layerArg as number) < LAYERS.length
    ? (layerArg as number)
    : 0;
  const matrix: AulaHfdKeyBinding[] = await client.readKeyMatrix(layer === 1 ? "fn" : "main");
  const rtEntries: AulaHfdMagneticRtEntry[] = await client.readMagneticRt();
  const bindingMap = new Map(matrix.map((entry) => [entry.slot, entry] as const));
  const rtMap = new Map(rtEntries.map((entry) => [entry.slot, entry] as const));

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
      const standardCode = layer === 1 ? CODE_DEFAULT : (key.defaultHidUsage || CODE_DEFAULT);
      const standardLabel = layer === 1 ? "Default" : key.label;
      const described = describeBinding(bindingMap.get(key.slot), standardLabel, standardCode);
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

async function setKey(client: any, args: any) {
  const { layer, col, code } = args;
  const key = Number.isInteger(col) ? LAYOUT_BY_SLOT.get(col) : undefined;
  const isKeyboardCode = Number.isInteger(code) && (code & ~0xffff) === 0 && isAssignableUsage(code & 0xff);
  if (
    !Number.isInteger(layer) || layer < 0 || layer >= LAYERS.length
    || !key
    || !Number.isInteger(code) || (code !== CODE_DEFAULT && code !== CODE_DISABLED && !isKeyboardCode)
  ) {
    throw new RangeError("That key can't be assigned.");
  }
  const modMask = isKeyboardCode ? (code >> 8) & 0xff : 0;
  const hidUsage = isKeyboardCode ? code & 0xff : 0;
  const binding: AulaHfdKeyBinding =
    code === CODE_DEFAULT || (layer === 0 && modMask === 0 && key.defaultHidUsage > 0 && hidUsage === key.defaultHidUsage)
      ? { slot: key.slot, kind: "default" }
      : code === CODE_DISABLED
        ? { slot: key.slot, kind: "disabled" }
        : { slot: key.slot, kind: "keyboard", hidUsage, modMask };

  const confirmed: AulaHfdKeyBinding[] = await client.setKeyMatrix([binding], layer === 1 ? "fn" : "main");
  const actual = confirmed.find((entry) => entry.slot === key.slot) ?? binding;
  const standardCode = layer === 1 ? CODE_DEFAULT : (key.defaultHidUsage || CODE_DEFAULT);
  const standardLabel = layer === 1 ? "Default" : key.label;
  const described = describeBinding(actual, standardLabel, standardCode);
  return { row: args.row ?? key.row, col: key.slot, code: described.code, label: described.label };
}

async function setActuation(client: any, args: any) {
  const keys: unknown[] = Array.isArray(args.keys) ? args.keys : [];
  const patch: Record<string, number> = args.patch ?? {};
  const known = new Set<string>([...FIELDS.map((f) => f.id), "mode"]);
  if (
    keys.length === 0 || Object.keys(patch).length === 0
    || Object.keys(patch).some((name) => !known.has(name) || !Number.isFinite(patch[name]))
    || !keys.every((k) => Array.isArray(k) && Number.isInteger(k[1]) && VALID_SLOTS.has(k[1]))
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

// --- Settings sections & SOCD pairs ----------------------------------------

const PREFIX = "aula.hfd.";
export const isAulaHfdKeyboardControl = (action: string) => action.startsWith(`control:${PREFIX}`);

const SOCD_PAIRS = [
  { id: "ad", label: "A / D", slot1: 49, slot2: 51, hidKey1: 0x04, hidKey2: 0x07 },
  { id: "ws", label: "W / S", slot1: 34, slot2: 50, hidKey1: 0x1a, hidKey2: 0x16 },
] as const;

const SOCD_OPTIONS = [
  { value: 0, label: "Off" },
  { value: AULA_HFD_SOCD_MODES.lastInputPriority, label: "Last input" },
  { value: AULA_HFD_SOCD_MODES.key1Priority, label: "First key priority" },
  { value: AULA_HFD_SOCD_MODES.key2Priority, label: "Second key priority" },
  { value: AULA_HFD_SOCD_MODES.cancel, label: "Neutral (cancel)" },
];

const toggle = (id: string, label: string, current: boolean, description?: string) => ({
  id: PREFIX + id, label, kind: "toggle", current, description,
});
const choice = (id: string, label: string, current: number, options: { value: number; label: string }[], description?: string) => ({
  id: PREFIX + id, label, kind: "choice", current, options, description,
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
) => ({
  id: PREFIX + id,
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

function pairSocdMode(
  matrix: readonly AulaHfdKeyBinding[],
  pair: (typeof SOCD_PAIRS)[number],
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

export async function aulaHfdSections(client: any, status: any) {
  const gameMode: AulaHfdGameModeSettings | undefined = status.aulaHfd?.gameMode;
  if (!gameMode) return [];
  const matrix: AulaHfdKeyBinding[] | null = typeof client?.readKeyMatrix === "function"
    ? await client.readKeyMatrix("main").catch(() => null)
    : null;

  return [
    ...(matrix ? [{
      title: "Opposing keys",
      controls: SOCD_PAIRS.map((pair) => choice(
        `pair.${pair.id}`,
        pair.label,
        pairSocdMode(matrix, pair),
        SOCD_OPTIONS,
        "SOCD decides what happens when both opposing keys are held at the same time.",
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
        ),
      ],
    },
    {
      title: "Performance",
      controls: [
        number("topDeadzone", "Top dead zone", gameMode.topDeadzoneMm, 0, 1, 0.05, 2, "mm"),
        number("bottomDeadzone", "Bottom dead zone", gameMode.bottomDeadzoneMm, 0, 1, 0.05, 2, "mm"),
        toggle("stability", "Stability mode", gameMode.stabilityMode),
        toggle("autoCal", "Auto calibration", gameMode.autoCalibration),
        toggle("nkro", "NKRO", gameMode.nkroEnabled),
      ],
    },
    {
      title: "Game mode",
      controls: [
        toggle("lockWin", "Lock Windows key", gameMode.disableWinKey),
        toggle("lockAltTab", "Lock Alt+Tab", gameMode.disableAltTab),
        toggle("lockAltF4", "Lock Alt+F4", gameMode.disableAltF4),
      ],
    },
    {
      title: "Power",
      controls: [
        number("sleep", "Sleep after", gameMode.sleepMinutes, 0, 30, 1, 0, "min", "Never"),
      ],
    },
  ];
}

export async function writeAulaHfdKeyboard(client: any, action: string, value: unknown): Promise<void> {
  const id = action.slice(`control:${PREFIX}`.length);
  const pairMatch = /^pair\.(.+)$/.exec(id);
  if (pairMatch) {
    const pair = SOCD_PAIRS.find((entry) => entry.id === pairMatch[1]);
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

export async function aulaHfdOp(client: any, op: string, args: any): Promise<unknown> {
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
