import {
  KEYCHRON_WORK_MODE,
  keychronKeycodeContext,
  keychronKeycodeLegend,
  keychronKeyTarget,
  keychronLayoutFor,
} from "@openmouse/keyboard-protocol/keychron";

export const KEYCHRON_FEATURES = { actuation: true };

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
  const { min, max } = travelBounds(state);
  return [
    { id: "travel", name: "Actuation point", hint: "How far a key goes down before it registers.", min, max },
    { id: "rtPress", name: "Rapid trigger: press", hint: "How far back down it registers again.", min, max },
    { id: "rtRelease", name: "Rapid trigger: release", hint: "How far up it lets go.", min, max },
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

async function readKeys(client: any) {
  const state = keychronState(await client.readStatus());
  const profile = await client.readProfile();
  const layout = keychronLayoutFor(client.device.productId);
  const shapes = layout?.keys.length
    ? layout.keys.filter((key) => key.encoder === null)
    : Array.from({ length: state.rows * state.cols }, (_, i) => ({ row: Math.floor(i / state.cols), col: i % state.cols, x: i % state.cols, y: Math.floor(i / state.cols), w: 1, h: 1 }));
  const keymap: number[][] | null = await client.readKeymap(0).catch(() => null);
  const protocol: number | null = keymap ? await client.readViaProtocol().catch(() => null) : null;
  const context = protocol === null ? undefined : keychronKeycodeContext(state.productId, protocol);
  return {
    layer: 0,
    layers: 1,
    width: layout?.width ?? state.cols,
    stored: true,
    fields: fields(state),
    modes: MODES,
    categories: [],
    keys: shapes.map((key) => {
      const code = keymap?.[key.row]?.[key.col] ?? 0;
      const label = keymap ? keychronKeycodeLegend(code, context).label : `${key.row},${key.col}`;
      const slot: Slot | undefined = profile.keys[key.row]?.[key.col];
      return {
        row: key.row, col: key.col, x: key.x, y: key.y, w: key.w, h: key.h,
        code, label, standard: code, standardLabel: label,
        actuation: slot ? pack(slot, state.unit) : null,
      };
    }),
  };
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

export async function keychronOp(client: any, op: string, args: any): Promise<unknown> {
  switch (op) {
    case "keys":
      return readKeys(client);
    case "setActuation":
      return setActuation(client, args);
    default:
      throw new Error(`Unknown keyboard operation ${op}`);
  }
}
