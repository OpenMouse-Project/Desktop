import {
  KEYCHRON_WORK_MODE,
  keychronKeycodeCatalog,
  keychronKeycodeLegend,
  keychronKeyTarget,
  keychronLayoutFor,
} from "@openmouse/keyboard-protocol/keychron";

export const KEYCHRON_FEATURES = { actuation: true, remap: true };

const PREFIX = "keychron.kb.";
export const isKeychronKeyboardControl = (action: string) => action.startsWith(`control:${PREFIX}`);

const STANDARD = KEYCHRON_WORK_MODE.static;
const RAPID = KEYCHRON_WORK_MODE.quickTrigger;
const MODES = [
  { value: STANDARD, label: "Standard" },
  { value: RAPID, label: "Rapid trigger" },
];

type Slot = { mode: number; distance: number; advancePress: number; advanceRelease: number };
type Target = { mode: number; press: number; rtPress: number; rtRelease: number };

const round = (value: number) => Number(value.toFixed(4));

export function travelBounds(state: any) {
  const step: number = state.unit;
  const encodable = round((state.heVersion >= 5 ? 0x3fff : 0x3f) * step);
  const declaredMax = state.travel?.max;
  const max = declaredMax === undefined ? encodable : Math.min(round(declaredMax + (state.travel?.deadzone ?? 0)), encodable);
  return { step, min: round(Math.max(state.travel?.min ?? step, step)), max };
}

function fields(state: any) {
  const { step, min, max } = travelBounds(state);
  return [
    { id: "travel", name: "Actuation point", hint: "How far a key goes down before it registers.", min, max, step },
    { id: "rtPress", name: "Rapid trigger: press", hint: "How far back down it registers again.", min, max, step },
    { id: "rtRelease", name: "Rapid trigger: release", hint: "How far up it lets go.", min, max, step },
  ];
}

const pack = (slot: Slot, unit: number) => ({
  travel: round(slot.distance * unit),
  rtPress: round(slot.advancePress * unit),
  rtRelease: round(slot.advanceRelease * unit),
  mode: slot.mode,
});

function keychronState(status: any) {
  if (!status.keychron) throw new Error("The keyboard did not report its Hall-effect settings.");
  return status.keychron;
}

const originals = new Map<string, number>();
const originalId = (scope: string, layer: number, row: number, col: number) => `${scope}:${layer}:${row}:${col}`;

async function keymapContext(client: any) {
  const keymapReadable = await client.readViaProtocol().then(() => true, () => false);
  if (!keymapReadable) return null;
  const context = await client.keycodeContext();
  const layers: number = await client.readLayerCount();
  return { context, layers };
}

async function readKeys(client: any, requested: number, scope: string) {
  const state = keychronState(await client.readStatus());
  const profile = await client.readProfile();
  const layout = keychronLayoutFor(client.device.productId);
  const shapes = layout?.keys.length
    ? layout.keys.filter((key) => key.encoder === null)
    : Array.from({ length: state.rows * state.cols }, (_, i) => ({ row: Math.floor(i / state.cols), col: i % state.cols, x: i % state.cols, y: Math.floor(i / state.cols), w: 1, h: 1 }));
  const remap = await keymapContext(client).catch(() => null);
  const layer = remap ? Math.min(Math.max(0, Number.isInteger(requested) ? requested : 0), Math.max(0, remap.layers - 1)) : 0;
  const keymap: number[][] | null = remap ? await client.readKeymap(layer).catch(() => null) : null;
  const legend = (code: number) => keychronKeycodeLegend(code, remap?.context).label;
  return {
    layer,
    layers: keymap ? remap!.layers : 1,
    width: layout?.width ?? state.cols,
    stored: true,
    fields: fields(state),
    modes: MODES,
    categories: keymap
      ? keychronKeycodeCatalog({ ...remap!.context, layerCount: remap!.layers }).map((category) => ({
        name: category.label,
        keys: category.entries.map((entry) => ({ code: entry.code, label: entry.label })),
      }))
      : [],
    keys: shapes.map((key) => {
      const code = keymap?.[key.row]?.[key.col] ?? 0;
      const label = keymap ? legend(code) : `${key.row},${key.col}`;
      const standard = originals.get(originalId(scope, layer, key.row, key.col)) ?? code;
      const slot: Slot | undefined = profile.keys[key.row]?.[key.col];
      return {
        row: key.row, col: key.col, x: key.x, y: key.y, w: key.w, h: key.h,
        code, label, standard, standardLabel: keymap ? legend(standard) : "",
        actuation: slot ? pack(slot, state.unit) : null,
      };
    }),
  };
}

async function setKey(client: any, args: any, scope: string) {
  const state = keychronState(await client.readStatus());
  const { layer, row, col, code } = args;
  if (![layer, row, col, code].every(Number.isInteger) || row < 0 || row >= state.rows || col < 0 || col >= state.cols) {
    throw new RangeError("That key is outside the keyboard's matrix.");
  }
  const layers: number = await client.readLayerCount();
  if (layer < 0 || layer >= layers) throw new RangeError("That layer does not exist on this keyboard.");
  const previous: number | undefined = (await client.readKeymap(layer))[row]?.[col];
  if (previous === undefined) throw new RangeError("That key is not in the keymap.");
  const warnings: string[] = await client.remapWarnings(layer, row, col, code);
  if (warnings.length > 0 && args.confirmed !== true) return { warnings };
  const confirmed: number = await client.setKeycode(layer, row, col, code);
  const id = originalId(scope, layer, row, col);
  if (originals.get(id) === confirmed) originals.delete(id);
  else if (!originals.has(id)) originals.set(id, previous);
  const context = await client.keycodeContext().catch(() => undefined);
  return { row, col, code: confirmed, label: keychronKeycodeLegend(confirmed, context).label };
}

function targetFor(slot: Slot, fallback: Slot, patch: Record<string, number>, step: number): Target {
  const steps = (mm: number) => Math.round(mm / step + 1e-9);
  const mode = patch.mode ?? (slot.mode === RAPID ? RAPID : STANDARD);
  if (mode !== RAPID && (patch.rtPress !== undefined || patch.rtRelease !== undefined)) {
    throw new RangeError("Select Rapid trigger mode before changing Rapid trigger distances.");
  }
  return {
    mode,
    press: patch.travel !== undefined ? steps(patch.travel) : slot.distance || fallback.distance,
    rtPress: patch.rtPress !== undefined ? steps(patch.rtPress) : slot.advancePress || fallback.advancePress,
    rtRelease: patch.rtRelease !== undefined ? steps(patch.rtRelease) : slot.advanceRelease || fallback.advanceRelease,
  };
}

async function setActuation(client: any, args: any) {
  const state = keychronState(await client.readStatus());
  const keys: [number, number][] = Array.isArray(args.keys) ? args.keys : [];
  const patch: Record<string, number> = args.patch ?? {};
  const known = new Set(["travel", "rtPress", "rtRelease", "mode"]);
  if (
    keys.length === 0 || Object.keys(patch).length === 0
    || Object.entries(patch).some(([name, value]) => !known.has(name) || !Number.isFinite(value))
    || !keys.every((key) => Array.isArray(key) && Number.isInteger(key[0]) && Number.isInteger(key[1])
      && key[0] >= 0 && key[0] < state.rows && key[1] >= 0 && key[1] < state.cols)
  ) {
    throw new RangeError("Those keys or values can't be set.");
  }
  if (state.heVersion >= 5) {
    throw new Error("Per-key actuation can't be written on this firmware yet: keyboard-protocol's command v5 per-key frame does not fit one report.");
  }
  const { step, min, max } = travelBounds(state);
  for (const name of ["travel", "rtPress", "rtRelease"]) {
    const value = patch[name];
    if (value !== undefined && (value < min - 1e-9 || value > max + 1e-9)) throw new RangeError(`Travel values must be ${min} to ${max} mm.`);
  }
  if (patch.mode !== undefined && patch.mode !== STANDARD && patch.mode !== RAPID) throw new RangeError("That trigger mode does not exist.");

  const profile = await client.readProfile();
  const groups = new Map<string, { target: Target; keys: { row: number; col: number }[] }>();
  for (const [row, col] of keys) {
    const target = targetFor(profile.keys[row][col], profile.global, patch, step);
    if (target.press <= 0 || (target.mode === RAPID && (target.rtPress <= 0 || target.rtRelease <= 0))) {
      throw new RangeError("Set an actuation point and both Rapid trigger distances first.");
    }
    const id = JSON.stringify(target);
    const group = groups.get(id) ?? { target, keys: [] };
    group.keys.push({ row, col });
    groups.set(id, group);
  }
  for (const { target, keys: group } of groups.values()) {
    await client.setTravel({
      workMode: target.mode,
      press: target.press,
      ...(target.mode === RAPID ? { sensitivePress: target.rtPress, sensitiveRelease: target.rtRelease } : {}),
      ...keychronKeyTarget(group),
    });
  }
  await client.saveProfile();

  const confirmed = await client.readProfile();
  const changed = [];
  for (const { target, keys: group } of groups.values()) {
    for (const { row, col } of group) {
      const slot: Slot = confirmed.keys[row][col];
      const matches = slot.mode === target.mode && slot.distance === target.press
        && (target.mode !== RAPID || (slot.advancePress === target.rtPress && slot.advanceRelease === target.rtRelease));
      if (!matches) throw new Error(`The keyboard kept a different value for key ${row},${col}.`);
      changed.push({ row, col, actuation: pack(slot, state.unit) });
    }
  }
  return changed;
}

export async function keychronOp(client: any, op: string, args: any, scope: string): Promise<unknown> {
  switch (op) {
    case "keys":
      return readKeys(client, Number(args.layer) || 0, scope);
    case "setKey":
      return setKey(client, args, scope);
    case "setActuation":
      return setActuation(client, args);
    default:
      throw new Error(`Unknown keyboard operation ${op}`);
  }
}

export const CURVE_MAX_Y = 127;

async function curveMaxX(client: any, state: any): Promise<number> {
  const travel = state.travel;
  const mm = travel?.max !== undefined ? travel.max + (travel.deadzone ?? 0) : (await client.readAxisType().catch(() => null))?.maxMm ?? null;
  return mm === null || mm <= 0 ? 255 : Math.min(255, Math.floor(mm / 0.1 + 1e-6));
}

let travelCheck: { scope: string; text: string } | null = null;
let calibration: { scope: string; text: string } | null = null;

export function forgetKeychronConnections(active: ReadonlySet<string>) {
  for (const id of originals.keys()) if (![...active].some((scope) => id.startsWith(`${scope}:`))) originals.delete(id);
  if (travelCheck && !active.has(travelCheck.scope)) travelCheck = null;
  if (calibration && !active.has(calibration.scope)) calibration = null;
}

const choice = (id: string, label: string, options: { value: number; label: string }[], description?: string) =>
  ({ id: PREFIX + id, label, kind: "choice", current: -1, options: [{ value: -1, label: "Choose…" }, ...options], description });
const info = (id: string, label: string, current: string) => ({ id: PREFIX + id, label, kind: "info", current });

export async function keychronSections(client: any, status: any, scope: string) {
  const state = status.keychron;
  if (!state) return [];
  const sections: any[] = [];
  const active: number = status.activeProfile ?? 0;
  sections.push({ title: "Profile name", controls: [{
    id: `${PREFIX}name`, label: "Name", kind: "text", current: status.profileNames?.[active] ?? "",
    description: "Renames the active profile, 1 to 14 characters. Saved straight away.",
  }] });
  sections.push({ title: "Clear profile", controls: [choice("clear", "Clear active profile", [{ value: 1, label: "Clear" }],
    "Puts the active profile's actuation, rapid trigger and other key settings back to the defaults.")] });

  const curve = await client.readCurve().catch(() => null);
  if (curve) {
    const maxX = await curveMaxX(client, state);
    sections.push({ title: "Response curve", controls: curve.flatMap(([x, y]: [number, number], i: number) => [
      { id: `${PREFIX}curve.${i}.speed`, label: `Point ${i + 1} travel`, kind: "number", current: x, min: 0, max: maxX, step: 1 },
      { id: `${PREFIX}curve.${i}.gain`, label: `Point ${i + 1} output`, kind: "number", current: y, min: 0, max: CURVE_MAX_Y, step: 1 },
    ]) });
  }

  const layout = keychronLayoutFor(client.device.productId);
  const remap = await keymapContext(client).catch(() => null);
  const keymap: number[][] | null = remap ? await client.readKeymap(0).catch(() => null) : null;
  const keys = (layout?.keys.filter((key) => key.encoder === null) ?? [])
    .map((key) => ({ value: key.row * 256 + key.col, label: keymap ? keychronKeycodeLegend(keymap[key.row]?.[key.col] ?? 0, remap?.context).label : `Row ${key.row + 1}, column ${key.col + 1}` }));
  const matrix = keys.length ? keys : Array.from({ length: state.rows * state.cols }, (_, i) => {
    const row = Math.floor(i / state.cols), col = i % state.cols;
    return { value: row * 256 + col, label: `Row ${row + 1}, column ${col + 1}` };
  });
  const travel = travelCheck?.scope === scope ? travelCheck.text : "Not checked yet";
  const calibrated = calibration?.scope === scope ? calibration.text : "Not checked yet";
  sections.push({ title: "Calibration", controls: [
    choice("calibrate", "Calibration", [{ value: 0, label: "Start" }, { value: 1, label: "Stop" }, { value: 2, label: "Check status" }],
      "Start, press every key all the way down, then Stop. The keyboard doesn't report when it is done, so check its status after."),
    info("calibration", "Last status", calibrated),
    choice("travel", "Check a key's travel", matrix, "Hold a key down, then pick it here to see how far the keyboard reads it as pressed."),
    info("travelResult", "Last reading", travel),
  ] });
  return sections;
}

export async function writeKeychronKeyboard(client: any, action: string, value: unknown, scope: string): Promise<void> {
  const id = action.slice(`control:${PREFIX}`.length);
  const status = await client.readStatus();
  const state = keychronState(status);
  if (id === "name") {
    if (typeof value !== "string") throw new RangeError("Type a profile name.");
    const slot: number = status.activeProfile ?? 0;
    await client.renameProfile(slot, value);
    const names = (await client.readStatus()).profileNames ?? [];
    if (names[slot] !== value.trim()) throw new Error("The keyboard kept a different profile name.");
  } else if (id === "clear") {
    if (value !== 1) return;
    await client.clearProfile();
  } else if (id === "curve") {
    const maxX = await curveMaxX(client, state);
    const points = value as number[][];
    let previous = 0;
    const valid = Array.isArray(points) && points.length === 4 && points.every((point) => {
      const ok = Array.isArray(point) && point.length === 2 && point.every(Number.isInteger)
        && point[0] >= previous && point[0] <= maxX && point[1] >= 0 && point[1] <= CURVE_MAX_Y;
      previous = point?.[0];
      return ok;
    });
    if (!valid) throw new RangeError(`The curve needs four points, travel 0 to ${maxX} in rising order and output 0 to ${CURVE_MAX_Y}, in whole numbers.`);
    await client.writeCurve(points);
    const confirmed: number[][] = await client.readCurve();
    if (JSON.stringify(confirmed.map((point) => [...point])) !== JSON.stringify(points)) throw new Error("The keyboard reported a different response curve after the write.");
  } else if (id === "calibrate") {
    if (value === 0) {
      await client.startCalibration();
      calibration = { scope, text: "Started. Press every key all the way down, then Stop." };
    } else if (value === 1) {
      await client.stopCalibration();
      calibration = { scope, text: "Stopped. Check status to see what the keyboard reports." };
    } else if (value === 2) {
      const result = await client.readCalibration();
      const done = result.keys.filter(Boolean).length;
      calibration = { scope, text: `${done} ${done === 1 ? "key" : "keys"} marked, state ${result.state}` };
    }
  } else if (id === "travel") {
    if (!Number.isInteger(value) || (value as number) < 0) return;
    const row = Math.floor((value as number) / 256), col = (value as number) % 256;
    if (row >= state.rows || col >= state.cols) throw new RangeError("That key is outside the keyboard's matrix.");
    const steps: number = await client.readKeyTravel(row, col);
    travelCheck = { scope, text: `Row ${row + 1}, column ${col + 1}: ${round(steps * state.unit)} mm` };
  } else {
    throw new Error(`Unknown Keychron keyboard control ${id}.`);
  }
}
