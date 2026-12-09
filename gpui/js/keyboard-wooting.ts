import {
  wootingActuationMm,
  wootingColorToRgb565,
  wootingDksChangeLabel,
  wootingDksPayload,
  wootingJitActivationLabel,
  wootingMatrixKeyId,
  wootingRgb565ToColor,
  wootingRgbEffectDefaults,
  wootingRgbEffectFields,
  wootingRgbLayerLimit,
  wootingSocdModeLabel,
} from "@openmouse/keyboard-protocol/wooting";

const PREFIX = "wooting.kb.";
export const isWootingKeyboardControl = (action: string) => action.startsWith(`control:${PREFIX}`);

const k = (id: string, label: string, width = 4) => ({ id, label, width });
const letters = (ids: string) => [...ids].map((c) => k(c, c.toUpperCase()));
const LAYOUT_60 = [
  [k("esc", "Esc"), k("1", "1"), k("2", "2"), k("3", "3"), k("4", "4"), k("5", "5"), k("6", "6"), k("7", "7"), k("8", "8"), k("9", "9"), k("0", "0"),
    k("minus", "-"), k("equal", "="), k("backspace", "Backspace", 8)],
  [k("tab", "Tab", 6), ...letters("qwertyuiop"), k("lbracket", "["), k("rbracket", "]"), k("backslash", "\\", 6)],
  [k("caps", "Caps", 7), ...letters("asdfghjkl"), k("semicolon", ";"), k("quote", "'"), k("enter", "Enter", 9)],
  [k("lshift", "L-Shift", 9), ...letters("zxcvbnm"), k("comma", ","), k("period", "."), k("slash", "/"), k("rshift", "R-Shift", 11)],
  [k("lctrl", "Ctrl", 5), k("lwin", "Win", 5), k("lalt", "Alt", 5), k("space", "Space", 25), k("ralt", "Alt", 5), k("menu", "Menu", 5), k("rctrl", "Ctrl", 5), k("fn1", "Fn 1", 5)],
];

const MATRIX_BY_ID: ReadonlyMap<string, number | null> = (() => {
  const found = new Map<string, number | null>();
  for (let row = 0; row < 8; row++) {
    for (let col = 0; col < 31; col++) {
      const id = wootingMatrixKeyId(row, col);
      if (id) found.set(id, found.has(id) ? null : (row << 5) | col);
    }
  }
  return found;
})();

const KEYS = LAYOUT_60.flatMap((caps, row) => {
  let x = 0;
  return caps.map((cap, col) => {
    const key = { row, col, x: x / 4, y: row, w: cap.width / 4, label: cap.label, matrix: MATRIX_BY_ID.get(cap.id) ?? null };
    x += cap.width;
    return key;
  });
}).filter((key): key is typeof key & { matrix: number } => key.matrix !== null);
const LABEL_BY_MATRIX = new Map(KEYS.map((key) => [key.matrix, key.label]));

const FOLLOW = 0, OFF = 1, CUSTOM = 2, CUSTOM_STRICT = 3;
const round2 = (value: number) => Math.round(value * 100) / 100;

export function wootingFeatures(status: any) {
  const caps = status.capabilities;
  return caps?.perKeyActuation || (caps?.perKeyRapidTrigger && caps.perKeyRapidTrigger !== "none") ? { actuation: true } : null;
}

function rtBase(status: any) {
  const fields: { field: number; value: number }[] = status.analogProfile?.profileFields ?? [];
  const value = (field: number) => fields.find((entry) => entry.field === field)?.value ?? null;
  const enabled = value(3), sensitivity = value(4), strict = value(7);
  return {
    enabled: enabled === null ? null : enabled !== 0,
    sensitivityMm: sensitivity === null ? null : wootingActuationMm(sensitivity),
    continuous: strict === null ? null : strict === 0,
  };
}

type RtState = { mode: number; sensitivityMm: number | null; secondarySensitivityMm: number | null };

function rtStates(status: any): Map<number, RtState> {
  const states = new Map<number, RtState>();
  for (const group of status.perKeyRapidTrigger?.groups ?? []) {
    const state: RtState = group.config
      ? {
        mode: group.config.continuousMode ? CUSTOM : CUSTOM_STRICT,
        sensitivityMm: group.config.primarySensitivityMm,
        secondarySensitivityMm: group.config.secondarySensitivityMm,
      }
      : { mode: group.enabled === false ? OFF : FOLLOW, sensitivityMm: null, secondarySensitivityMm: null };
    for (const matrix of group.keys) states.set(matrix, state);
  }
  return states;
}

function actuationFor(status: any, matrix: number) {
  const override = status.perKeyActuation?.overrides?.find((entry: any) => entry.key === matrix)?.actuationMm;
  const travel = override ?? status.analogProfile?.actuationMm ?? null;
  const rt = rtStates(status).get(matrix) ?? { mode: FOLLOW, sensitivityMm: null };
  const sensitivity = rt.sensitivityMm ?? rtBase(status).sensitivityMm;
  return {
    ...(travel === null ? {} : { travel: round2(travel) }),
    ...(sensitivity === null ? {} : { rtSensitivity: round2(sensitivity) }),
    mode: rt.mode,
  };
}

function readKeys(status: any) {
  const caps = status.capabilities ?? {};
  const rt = caps.perKeyRapidTrigger ?? "none";
  if (!wootingFeatures(status)) throw new Error("This keyboard's firmware doesn't take per-key settings from here.");
  return {
    layer: 0,
    layers: 1,
    width: 15,
    stored: true,
    categories: [],
    fields: [
      ...(caps.perKeyActuation ? [{ id: "travel", name: "Actuation point", hint: "How far a key goes down before it registers.", min: 0.1, max: 4, reset: "Use profile default" }] : []),
      ...(rt === "full" ? [{ id: "rtSensitivity", name: "Rapid trigger sensitivity", hint: "For keys set to Custom.", min: 0.1, max: 4 }] : []),
    ],
    modes: rt === "none" ? [] : [
      { value: FOLLOW, label: "Follow profile" },
      { value: OFF, label: "Off" },
      ...(rt === "full" ? [{ value: CUSTOM, label: "Custom" }, { value: CUSTOM_STRICT, label: "Custom, strict" }] : []),
    ],
    modeTitle: "Rapid trigger",
    modeHint: "Custom uses its own sensitivity. Strict only retriggers inside the actuation range.",
    keys: KEYS.map((key) => ({
      row: key.row, col: key.col, x: key.x, y: key.y, w: key.w,
      code: key.matrix, label: key.label, standard: key.matrix, standardLabel: key.label,
      actuation: actuationFor(status, key.matrix),
    })),
  };
}

async function freshStatus(client: any) {
  await client.close().catch(() => undefined);
  const fresh = new client.constructor(client.device);
  await fresh.open();
  try {
    return await fresh.readStatus();
  } finally {
    await fresh.close().catch(() => undefined);
  }
}

async function setActuation(client: any, args: any) {
  const status = await client.readStatus();
  const caps = status.capabilities ?? {};
  const keys: [number, number][] = Array.isArray(args.keys) ? args.keys : [];
  const patch: Record<string, number> = args.patch ?? {};
  const matrices = keys.map((key) => (Array.isArray(key) ? KEYS.find((k) => k.row === key[0] && k.col === key[1])?.matrix : undefined));
  const known = new Set(["travel", "travelReset", "rtSensitivity", "mode"]);
  if (matrices.length === 0 || matrices.some((m) => m === undefined) || Object.keys(patch).length === 0
    || Object.entries(patch).some(([name, value]) => !known.has(name) || !Number.isFinite(value))) {
    throw new RangeError("Those keys or values can't be set.");
  }
  const targets = matrices as number[];
  if ((patch.travel !== undefined || patch.travelReset !== undefined) && !caps.perKeyActuation) throw new Error("This keyboard doesn't take per-key actuation.");
  if (patch.travel !== undefined && (patch.travel < 0.1 || patch.travel > 4)) throw new RangeError("Actuation must be 0.1 to 4.0 mm.");
  if (patch.rtSensitivity !== undefined && (patch.rtSensitivity < 0.1 || patch.rtSensitivity > 4)) throw new RangeError("Sensitivity must be 0.1 to 4.0 mm.");
  const rtSupport = caps.perKeyRapidTrigger ?? "none";
  if ((patch.mode !== undefined || patch.rtSensitivity !== undefined) && rtSupport === "none") throw new Error("This keyboard doesn't take per-key rapid trigger.");
  if (patch.mode !== undefined && ![FOLLOW, OFF, ...(rtSupport === "full" ? [CUSTOM, CUSTOM_STRICT] : [])].includes(patch.mode)) {
    throw new RangeError("That rapid trigger mode isn't available on this keyboard.");
  }

  const states = rtStates(status);
  const base = rtBase(status);
  const groups = new Map<string, { target: any; keys: number[] }>();
  if (patch.mode !== undefined || patch.rtSensitivity !== undefined) {
    for (const matrix of targets) {
      const current = states.get(matrix) ?? { mode: FOLLOW, sensitivityMm: null, secondarySensitivityMm: null };
      const mode = patch.mode ?? current.mode;
      let target: any;
      if (mode === FOLLOW || mode === OFF) {
        if (patch.rtSensitivity !== undefined) throw new RangeError("Choose Custom before changing a key's rapid trigger sensitivity.");
        target = mode === FOLLOW ? null : { enabled: false };
      } else {
        const sensitivityMm = patch.rtSensitivity ?? current.sensitivityMm ?? base.sensitivityMm;
        if (sensitivityMm === null) throw new Error("The keyboard didn't report a rapid trigger sensitivity to start from.");
        target = {
          sensitivityMm,
          ...(current.secondarySensitivityMm === null ? {} : { secondarySensitivityMm: current.secondarySensitivityMm }),
          continuous: mode === CUSTOM,
        };
      }
      const id = JSON.stringify(target);
      const group = groups.get(id) ?? { target, keys: [] };
      group.keys.push(matrix);
      groups.set(id, group);
    }
  }

  const actuationMm = patch.travelReset !== undefined ? null : patch.travel ?? undefined;
  let failure: unknown = null;
  if (actuationMm !== undefined) {
    for (const matrix of targets) {
      try {
        await client.editPerKeyActuation(matrix, actuationMm, true);
      } catch (error) {
        failure = error;
        break;
      }
    }
  }
  const checkActuation = (status: any) => {
    if (actuationMm === undefined) return;
    for (const matrix of targets) {
      const actual = status.perKeyActuation?.overrides?.find((entry: any) => entry.key === matrix)?.actuationMm ?? null;
      const matches = actuationMm === null ? actual === null : actual !== null && Math.round(actual * 100) === Math.round(actuationMm * 100);
      if (!matches) {
        const reason = failure instanceof Error ? `${failure.message} ` : "";
        throw new Error(`${reason}The ${LABEL_BY_MATRIX.get(matrix)} key reads ${actual === null ? "the profile default" : `${actual.toFixed(2)} mm`}.`);
      }
    }
  };
  if (failure) checkActuation(await freshStatus(client));
  for (const { target, keys: group } of groups.values()) {
    await client.editPerKeyRapidTrigger(group, target, true);
  }

  const confirmed = await freshStatus(client);
  checkActuation(confirmed);
  if (groups.size > 0) {
    const after = rtStates(confirmed);
    for (const { target, keys: group } of groups.values()) {
      for (const matrix of group) {
        const state = after.get(matrix) ?? { mode: FOLLOW, sensitivityMm: null, secondarySensitivityMm: null };
        const mode = target === null ? FOLLOW : target.enabled === false ? OFF : target.continuous ? CUSTOM : CUSTOM_STRICT;
        const kept = state.mode === mode
          && (target?.sensitivityMm === undefined || (state.sensitivityMm !== null && Math.round(state.sensitivityMm * 100) === Math.round(target.sensitivityMm * 100)));
        if (!kept) throw new Error(`The ${LABEL_BY_MATRIX.get(matrix)} key kept a different rapid trigger setting.`);
      }
    }
  }
  return keys.map(([row, col], index) => ({ row, col, actuation: actuationFor(confirmed, targets[index]!) }));
}

export async function wootingOp(client: any, op: string, args: any): Promise<unknown> {
  switch (op) {
    case "keys":
      return readKeys(await client.readStatus());
    case "setActuation":
      return setActuation(client, args);
    default:
      throw new Error(`Unknown keyboard operation ${op}`);
  }
}

const EFFECT_LABELS: Record<string, string> = {
  wave: "Wave", scan: "Scan", breath: "Breath", cycle: "Cycle", keyRipple: "Key ripple", keyTrail: "Key trail",
  analogTouch: "Analog touch", analogJelly: "Analog jelly", analogBomb: "Analog bomb", analogMixing: "Analog mixing",
  rapidTrigger: "Rapid trigger", snake: "Snake", heatmap: "Heatmap", noise: "Noise", spiral: "Spiral",
};
const AKC_KINDS: Record<string, string> = { toggleKey: "Toggle key", modTap: "Mod tap", rappySnappy: "Rappy snappy", socd: "SOCD", dks: "DKS" };
const AKC_LIMIT = 40;

const colourHex = (colour: number) => {
  const { red, green, blue } = wootingRgb565ToColor(colour);
  return `#${[red, green, blue].map((channel) => channel.toString(16).padStart(2, "0")).join("")}`;
};
function hexColour(value: unknown) {
  const match = typeof value === "string" ? /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(value) : null;
  if (!match) throw new RangeError("Pick a colour.");
  const [red, green, blue] = match.slice(1).map((part) => parseInt(part, 16));
  return wootingColorToRgb565({ red: red!, green: green!, blue: blue! });
}

type AkcDraft = { key: number | null; layer: number; kind: string; values: Record<string, unknown> };
const drafts = new Map<string, AkcDraft>();

export function forgetWootingConnections(active: ReadonlySet<string>) {
  for (const scope of drafts.keys()) if (!active.has(scope)) drafts.delete(scope);
}
const draftFor = (scope: string) => {
  const draft = drafts.get(scope) ?? { key: null, layer: 0, kind: "toggleKey", values: {} };
  drafts.set(scope, draft);
  return draft;
};

const choice = (id: string, label: string, current: unknown, options: { value: number | string; label: string }[], description?: string) =>
  ({ id: PREFIX + id, label, kind: "choice", current, options, description });
const text = (id: string, label: string, current: unknown, description?: string, optional = false) =>
  ({ id: PREFIX + id, label, kind: "text", current: current === undefined || current === null ? "" : String(current), description, ...(optional ? { optional } : {}) });
const button = (id: string, label: string, action: string) => ({ id: PREFIX + id, label, kind: "button", current: 1, options: [{ value: 1, label: action }] });
const info = (id: string, label: string, current: string) => ({ id: PREFIX + id, label, kind: "info", current });
const number = (id: string, label: string, current: number, min: number, max: number, step: number, unit?: string) =>
  ({ id: PREFIX + id, label, kind: "number", current, min, max, step, decimals: step < 1 ? 2 : 0, ...(unit ? { unit } : {}) });

const DKS_POINTS = ["Start of press", "Fully pressed", "Released from fully pressed", "Fully released"];

async function confirmAkc(client: any, keyIndex: number, layer: number, present: boolean) {
  const combos = (await client.readStatus()).akc?.combos;
  if (!Array.isArray(combos)) throw new Error("The keyboard didn't report its advanced keys after the change.");
  if (combos.some((combo: any) => combo.keyIndex === keyIndex && combo.layer === layer) !== present) {
    throw new Error(present ? "The keyboard didn't keep the advanced key." : "The keyboard still has that advanced key.");
  }
}

function akcControls(draft: AkcDraft) {
  const value = (name: string, fallback: unknown = "") => draft.values[name] ?? fallback;
  const raw = (name: string, label: string, description?: string) => text(`akc.f.${name}`, label, value(name), description, description?.startsWith("Leave empty") ?? false);
  const pick = (name: string, label: string, values: number[], nameOf: (v: number) => string, fallback = 0) =>
    choice(`akc.f.${name}`, label, value(name, fallback), values.map((v) => ({ value: v, label: nameOf(v) })));
  const controls: any[] = [
    choice("akc.key", "Key", draft.key ?? -1, [{ value: -1, label: "Choose…" }, ...KEYS.map((key) => ({ value: key.matrix, label: key.label }))]),
    choice("akc.layer", "Layer", draft.layer, [0, 1, 2, 3].map((layer) => ({ value: layer, label: `Layer ${layer + 1}` }))),
    choice("akc.kind", "Action", draft.kind, Object.entries(AKC_KINDS).map(([value, label]) => ({ value, label }))),
  ];
  if (draft.kind === "toggleKey") controls.push(raw("keybind", "Keybind", "A key code, as a number."));
  if (draft.kind === "modTap") {
    controls.push(raw("tapKey", "Tap keybind"), raw("holdKey", "Hold keybind"), raw("holdDuration", "Hold duration (raw)", "Leave empty for the keyboard's default."),
      pick("jitActivation", "JIT behaviour", [0, 1, 2, 3], wootingJitActivationLabel));
  }
  if (draft.kind === "rappySnappy" || draft.kind === "socd") {
    controls.push(raw("secondaryKey", "Secondary key"), pick("socdMode", "SOCD mode", [0, 1, 2, 3, 4], wootingSocdModeLabel, 3));
  }
  if (draft.kind === "socd") controls.push({ id: `${PREFIX}akc.f.bottomOut`, label: "Both active at bottom out", kind: "toggle", current: value("bottomOut", false) === true });
  if (draft.kind === "dks") {
    for (const action of [0, 1, 2, 3]) {
      controls.push(raw(`dksKey${action}`, `Action ${action + 1} keybind`, "Leave empty for no key."));
      for (const point of [0, 1, 2, 3]) {
        controls.push(pick(`dksTransition${action}-${point}`, `Action ${action + 1}: ${DKS_POINTS[point]}`, [0, 1, 2, 3], wootingDksChangeLabel));
      }
    }
    controls.push(raw("secondaryActuation", "Secondary actuation (raw)", "Leave empty for the keyboard's default."));
  }
  controls.push(button("akc.save", "Save advanced key", "Save"), button("akc.remove", "Remove from this key and layer", "Remove"));
  return controls;
}

function akcPayload(draft: AkcDraft) {
  const whole = (name: string, optional = false): number | undefined => {
    const raw = String(draft.values[name] ?? "").trim();
    if (raw === "") {
      if (optional) return undefined;
      throw new RangeError("Fill in every keybind first.");
    }
    const parsed = Number(raw);
    if (!Number.isInteger(parsed) || parsed < 0) throw new RangeError(`"${raw}" isn't a whole number.`);
    return parsed;
  };
  const picked = (name: string, fallback = 0) => (typeof draft.values[name] === "number" ? draft.values[name] as number : fallback);
  if (draft.kind === "toggleKey") return { kind: "toggleKey", keybind: whole("keybind")! };
  if (draft.kind === "modTap") {
    const holdDurationRaw = whole("holdDuration", true);
    return { kind: "modTap", tapKey: whole("tapKey")!, holdKey: whole("holdKey")!, ...(holdDurationRaw === undefined ? {} : { holdDurationRaw }), jitActivation: picked("jitActivation") };
  }
  if (draft.kind === "rappySnappy") return { kind: "rappySnappy", secondaryKey: whole("secondaryKey")!, socdMode: picked("socdMode", 3) };
  if (draft.kind === "socd") {
    return { kind: "socd", secondaryKey: whole("secondaryKey")!, socdMode: picked("socdMode", 3), inputBothOnBottomOut: draft.values.bottomOut === true };
  }
  const actions = [0, 1, 2, 3].map((action) => ({
    keybind: whole(`dksKey${action}`, true) ?? null,
    transitions: [0, 1, 2, 3].map((point) => picked(`dksTransition${action}-${point}`)),
  }));
  return wootingDksPayload(actions as any, whole("secondaryActuation", true));
}

export async function wootingSections(client: any, status: any, scope: string) {
  const sections: any[] = [];
  const caps = status.capabilities ?? {};
  const base = rtBase(status);
  const actuation = status.analogProfile?.actuationMm ?? null;
  if (actuation !== null || base.enabled !== null) {
    const controls: any[] = [];
    if (actuation !== null) controls.push(number("default.actuation", "Actuation point", round2(actuation), 0.1, 4, 0.05, "mm"));
    if (base.enabled !== null) controls.push({ id: `${PREFIX}default.rt`, label: "Rapid trigger", kind: "toggle", current: base.enabled });
    if (base.sensitivityMm !== null) controls.push(number("default.rtSensitivity", "Rapid trigger sensitivity", round2(base.sensitivityMm), 0.1, 4, 0.05, "mm"));
    sections.push({ title: "Profile defaults", controls });
  }

  const limit = wootingRgbLayerLimit(client.device.productId);
  if (caps.transport === "arm" && limit > 0) {
    const core = await client.readRgbCore().catch(() => null);
    if (core?.base) {
      const layers: any[] = core.layers ?? [];
      sections.push({ title: "Lighting", controls: [
        number("rgb.brightness", "Brightness", core.base.brightness, 0, 255, 1),
        choice("rgb.add", "Add effect", -1, [{ value: -1, label: layers.length >= limit ? "All effect layers are in use" : "Choose…" },
          ...(layers.length >= limit ? [] : Object.entries(EFFECT_LABELS).map(([value, label]) => ({ value, label })))]),
        { id: `${PREFIX}rgb.static`, label: "All keys colour", kind: "color", current: "", description: "Replaces the effects with one colour on every key." },
        button("rgb.save", "Save lighting", "Save to flash"),
        info("rgb.note", "Note", "Lighting changes stay on the keyboard until you save them to flash."),
      ] });
      layers.forEach((effect, index) => {
        const controls: any[] = wootingRgbEffectFields(effect.kind).map((field) => {
          const id = `rgb.layer.${index}.${effect.kind}.${field.key}`;
          const current = effect[field.key];
          if (field.kind === "boolean") return { id: PREFIX + id, label: field.label, kind: "toggle", current: Boolean(current) };
          if (field.kind === "enum") return choice(id, field.label, Number(current ?? 0), Object.entries(field.options ?? {}).map(([value, label]) => ({ value: Number(value), label })));
          if (field.kind === "color") return { id: PREFIX + id, label: field.label, kind: "color", current: current == null ? "" : colourHex(Number(current)) };
          return text(id, field.label, current ?? 0, "Raw value.");
        });
        controls.push(button(`rgb.layer.${index}.${effect.kind}.remove.${effectPrint(effect)}`, "Remove this effect", "Remove"));
        sections.push({ title: `Effect ${index + 1}: ${EFFECT_LABELS[effect.kind] ?? effect.kind}`, controls });
      });
    }
  }

  if (caps.transport === "arm") {
    const draft = draftFor(scope);
    sections.push({ title: "Advanced keys", controls: akcControls(draft) });
    const combos: any[] = status.akc?.combos ?? [];
    sections.push({ title: `Advanced keys on this profile (${combos.length} of ${AKC_LIMIT})`, controls: combos.length
      ? combos.map((combo) => button(`akc.delete.${combo.keyIndex}.${combo.layer}`,
        `${AKC_KINDS[combo.kind] ?? "Unknown"} · ${LABEL_BY_MATRIX.get(combo.keyIndex) ?? `0x${combo.keyIndex.toString(16)}`} · Layer ${combo.layer + 1}`, "Remove"))
      : [info("akc.none", "Advanced keys", "None yet")] });
  }

  const global = status.analogProfile?.global;
  const minutes = (value: number | null | undefined) => (value == null ? "Not reported" : `${value} min`);
  sections.push({ title: "Global settings", controls: [
    info("global.debounce", "Debounce filter", global?.debounceFilter == null ? "Not reported" : global.debounceFilter ? "On" : "Off"),
    info("global.dim", "RGB dim after", minutes(global?.rgbSleep?.dimMinutes)),
    info("global.off", "RGB off after", minutes(global?.rgbSleep?.offMinutes)),
    info("global.pressed", "Keys pressed when read", status.analogSnapshot?.available ? String(status.analogSnapshot.keys.length) : "Not reported"),
  ] });
  return sections;
}

const effectPrint = (effect: unknown) => {
  let hash = 0;
  for (const char of JSON.stringify(effect)) hash = (hash * 31 + char.charCodeAt(0)) >>> 0;
  return hash.toString(36);
};

const lightingOf = (core: any) => JSON.stringify({ base: core?.base ?? null, legacy: core?.legacy ?? null, layers: core?.layers ?? null });

async function writeRgb(client: any, change: (core: any) => any) {
  const core = await client.readRgbCore();
  if (!core?.base) throw new Error("The keyboard did not report its lighting.");
  const next = change({ base: core.base, legacy: core.legacy ?? null, layers: core.layers ?? null });
  await client.writeRgbCore(next);
  const confirmed = await client.readRgbCore();
  if (lightingOf(confirmed) !== lightingOf(next)) {
    throw new Error("The keyboard reported different lighting after the write.");
  }
}

export async function writeWootingKeyboard(client: any, action: string, value: unknown, scope: string): Promise<void> {
  const id = action.slice(`control:${PREFIX}`.length);
  if (id.startsWith("default.")) {
    const field = id.slice("default.".length);
    if (field === "rt") {
      if (typeof value !== "boolean") throw new RangeError("Turn rapid trigger on or off.");
      await client.writeAnalogDefaults({ rapidTriggerEnabled: value }, true);
    } else {
      if (typeof value !== "number" || value < 0.1 || value > 4) throw new RangeError("Pick 0.1 to 4.0 mm.");
      await client.writeAnalogDefaults(field === "actuation" ? { actuationMm: value } : { rapidTriggerSensitivityMm: value }, true);
    }
    return;
  }
  if (id === "rgb.brightness") {
    if (!Number.isInteger(value) || (value as number) < 0 || (value as number) > 255) throw new RangeError("Brightness is 0 to 255.");
    return writeRgb(client, (core) => ({ ...core, base: { ...core.base, brightness: value } }));
  }
  if (id === "rgb.add") {
    if (value === -1) return;
    if (typeof value !== "string" || !(value in EFFECT_LABELS)) throw new RangeError("Pick an effect.");
    const limit = wootingRgbLayerLimit(client.device.productId);
    return writeRgb(client, (core) => {
      const layers = core.layers ?? [];
      if (layers.length >= limit) throw new RangeError("All effect layers are in use.");
      return { ...core, legacy: null, layers: [...layers, wootingRgbEffectDefaults(value as any)] };
    });
  }
  const layer = /^rgb\.layer\.(\d+)\.([^.]+)\.([^.]+)(?:\.([0-9a-z]+))?$/.exec(id);
  if (layer) {
    const index = Number(layer[1]), kind = layer[2]!, key = layer[3]!, print = layer[4];
    return writeRgb(client, (core) => {
      const effect = core.layers?.[index];
      if (!effect || effect.kind !== kind || (key === "remove" && effectPrint(effect) !== print)) {
        throw new RangeError("That effect has changed since the list was shown. Try again.");
      }
      if (key === "remove") return { ...core, layers: core.layers.filter((_: unknown, i: number) => i !== index) };
      const field = wootingRgbEffectFields(effect.kind).find((entry) => entry.key === key);
      if (!field) throw new RangeError("That effect has no such setting.");
      let next: unknown = value;
      if (field.kind === "color") next = hexColour(value);
      else if (field.kind === "boolean") { if (typeof value !== "boolean") throw new RangeError("Turn it on or off."); }
      else if (field.kind === "enum") { if (!Number.isInteger(value)) throw new RangeError("Pick an option."); }
      else {
        next = Number(String(value).trim());
        if (String(value).trim() === "" || !Number.isFinite(next as number)) throw new RangeError("Type a number.");
      }
      return { ...core, layers: core.layers.map((entry: any, i: number) => (i === index ? { ...entry, [key]: next } : entry)) };
    });
  }
  if (id === "rgb.static") {
    const colour = hexColour(value);
    const [pages1, pages2] = await Promise.all([client.readRgbColors(1), client.readRgbColors(2)]);
    if (!pages1 || !pages2) throw new Error("The keyboard did not report its key colours.");
    await writeRgb(client, (core) => ({ ...core, legacy: null, layers: [{ kind: "analogBomb", baseBrightness: 127, useAnalogCurve: false }] }));
    await client.writeRgbColors(1, pages1.rows.map((row: number[]) => row.map(() => colour)), true);
    await client.writeRgbColors(2, pages2.rows.map((row: number[]) => row.map(() => colour)), true);
    return;
  }
  if (id === "rgb.save") {
    const active = (await client.readStatus()).activeProfile;
    if (active === null) throw new Error("Could not identify the active Wooting profile.");
    await client.saveProfile(0x08, active, true);
    return;
  }

  const draft = draftFor(scope);
  if (id === "akc.key") {
    if (value === -1) { draft.key = null; return; }
    if (!KEYS.some((key) => key.matrix === value)) throw new RangeError("Pick a key.");
    draft.key = value as number;
    return;
  }
  if (id === "akc.layer") {
    if (![0, 1, 2, 3].includes(value as number)) throw new RangeError("Pick a layer.");
    draft.layer = value as number;
    return;
  }
  if (id === "akc.kind") {
    if (typeof value !== "string" || !(value in AKC_KINDS)) throw new RangeError("Pick an action.");
    draft.kind = value;
    draft.values = {};
    return;
  }
  if (id.startsWith("akc.f.")) {
    draft.values[id.slice("akc.f.".length)] = value;
    return;
  }
  if (id === "akc.save" || id === "akc.remove") {
    if (draft.key === null) throw new RangeError("Pick a key first.");
    const status = await client.readStatus();
    const combos: any[] = status.akc?.combos ?? [];
    const payload = id === "akc.save" ? akcPayload(draft) : null;
    const replacing = combos.some((combo) => combo.keyIndex === draft.key && combo.layer === draft.layer);
    if (payload && !replacing && combos.length >= AKC_LIMIT) throw new RangeError(`The advanced-key list is full (${AKC_LIMIT}).`);
    await client.editAkcItem(0, draft.key, draft.layer, payload, true);
    await confirmAkc(client, draft.key, draft.layer, payload !== null);
    return;
  }
  const remove = /^akc\.delete\.(\d+)\.(\d+)$/.exec(id);
  if (remove) {
    const keyIndex = Number(remove[1]), layer = Number(remove[2]);
    const combo = ((await client.readStatus()).akc?.combos ?? []).find((entry: any) => entry.keyIndex === keyIndex && entry.layer === layer);
    if (!combo) throw new RangeError("That advanced key is no longer there.");
    await client.editAkcItem(0, combo.keyIndex, combo.layer, null, true);
    await confirmAkc(client, keyIndex, layer, false);
    return;
  }
  throw new Error(`Unknown Wooting keyboard control ${id}.`);
}
