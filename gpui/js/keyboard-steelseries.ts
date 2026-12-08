import { STEELSERIES_APEX_PRO_2023_SLOTS, STEELSERIES_RELEASE_MODES } from "@openmouse/keyboard-protocol/steelseries";

const PREFIX = "steelseries.kb.";
export const isSteelseriesKeyboardControl = (action: string) => action.startsWith(`control:${PREFIX}`);

export const steelseriesFeatures = (status: any) => (status.profileCount > 0 ? { actuation: true } : null);

const ROWS = [
  ["`", "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "=", "¥"],
  ["Tab", "Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "[", "]", "\\"],
  ["Caps", "A", "S", "D", "F", "G", "H", "J", "K", "L", ";", "'", "ISO #", "Enter"],
  ["Shift", "ISO \\", "Z", "X", "C", "V", "B", "N", "M", ",", ".", "/", "Ro", "Shift"],
  ["Ctrl", "Win", "Alt", "Muhenkan", "Space", "Henkan", "Kana", "Alt", "Win", "Fn", "Ctrl", "Backspace"],
];
const LAYOUT = ROWS.flatMap((labels, row) => labels.map((label, col) => ({ row, col, label })))
  .map((key, index) => ({ ...key, usage: STEELSERIES_APEX_PRO_2023_SLOTS[index]! }));

const MODES = [
  { value: 0, label: "Off" },
  { value: 2, label: "Rapid trigger" },
  { value: 3, label: "Key guard" },
  { value: 4, label: "Mode 4 (raw)" },
];
const FIELDS = [
  { id: "travel", name: "Actuation point", hint: "How far a key goes down before it registers.", min: 0.1, max: 4, step: 0.1 },
  { id: "sensitivity", name: "Rapid trigger sensitivity", hint: "Raw value from 0 to 255; SteelSeries doesn't document how it maps to distance.", min: 0, max: 255, step: 1, unit: "" },
];

const editSlots = new Map<string, number>();
const sentColours = new Map<string, string>();
const liveScopes = new Map<string, boolean>();

export function forgetSteelseriesConnections(active: ReadonlySet<string>) {
  for (const map of [editSlots, sentColours, liveScopes]) {
    for (const scope of map.keys()) if (!active.has(scope)) map.delete(scope);
  }
}
const editSlot = (scope: string, count: number) => Math.min(editSlots.get(scope) ?? 0, Math.max(0, count - 1));

const actuationOf = (key: any) => ({
  ...(key.tenthsMm === null ? {} : { travel: key.tenthsMm / 10 }),
  sensitivity: key.rapidTriggerSensitivity,
  mode: key.releaseMode,
});

function wired(status: any) {
  if (!(status.profileCount > 0)) throw new Error("This keyboard can't save on-board profiles, so its key settings can't be changed here.");
  return status.profileCount as number;
}

async function readKeys(client: any, scope: string) {
  const count = wired(await client.readStatus());
  const profile = await client.readAnalogProfile(editSlot(scope, count));
  const byUsage = new Map(profile.keys.map((key: any) => [key.usage, key]));
  return {
    layer: 0,
    layers: 1,
    width: Math.max(...ROWS.map((row) => row.length)),
    stored: true,
    fields: FIELDS,
    modes: MODES,
    categories: [],
    keys: LAYOUT.filter((key) => byUsage.has(key.usage)).map((key) => ({
      row: key.row, col: key.col, x: key.col, y: key.row, w: 1,
      code: key.usage, label: key.label, standard: key.usage, standardLabel: key.label,
      actuation: actuationOf(byUsage.get(key.usage)),
    })),
  };
}

async function setActuation(client: any, args: any, scope: string) {
  const count = wired(await client.readStatus());
  const keys: [number, number][] = Array.isArray(args.keys) ? args.keys : [];
  const patch: Record<string, number> = args.patch ?? {};
  const usages = keys.map((key) => (Array.isArray(key) ? LAYOUT.find((k) => k.row === key[0] && k.col === key[1])?.usage : undefined));
  const known = new Set(["travel", "sensitivity", "mode"]);
  if (usages.length === 0 || usages.some((usage) => usage === undefined) || Object.keys(patch).length === 0
    || Object.entries(patch).some(([name, value]) => !known.has(name) || !Number.isFinite(value))) {
    throw new RangeError("Those keys or values can't be set.");
  }
  const tenths = patch.travel === undefined ? undefined : Math.round(patch.travel * 10);
  if (tenths !== undefined && (tenths < 1 || tenths > 40)) throw new RangeError("Actuation must be 0.1 to 4.0 mm.");
  if (patch.sensitivity !== undefined && (!Number.isInteger(patch.sensitivity) || patch.sensitivity < 0 || patch.sensitivity > 255)) {
    throw new RangeError("Sensitivity must be a whole number from 0 to 255.");
  }
  if (patch.mode !== undefined && !(STEELSERIES_RELEASE_MODES as readonly number[]).includes(patch.mode)) throw new RangeError("That release mode does not exist.");

  const slot = editSlot(scope, count);
  const targets = usages as number[];
  if (liveScopes.get(scope)) {
    await client.readAnalogProfile(slot);
    if (tenths !== undefined) await client.setActuation(targets, tenths);
    if (patch.mode !== undefined) await client.setReleaseMode(targets, patch.mode);
    if (patch.sensitivity !== undefined) await client.setRapidTriggerSensitivity(targets, patch.sensitivity);
    await client.saveProfile(slot);
  } else {
    await client.updateProfileSlot(slot, {
      usages: targets,
      ...(tenths === undefined ? {} : { tenthsMm: tenths }),
      ...(patch.mode === undefined ? {} : { releaseMode: patch.mode }),
      ...(patch.sensitivity === undefined ? {} : { rapidTriggerSensitivity: patch.sensitivity }),
    });
  }

  const confirmed = await client.readAnalogProfile(slot);
  return keys.map(([row, col], index) => {
    const key = confirmed.keys.find((k: any) => k.usage === targets[index]);
    const kept = key && (tenths === undefined || key.tenthsMm === tenths)
      && (patch.mode === undefined || key.releaseMode === patch.mode)
      && (patch.sensitivity === undefined || key.rapidTriggerSensitivity === patch.sensitivity);
    if (!kept) throw new Error(`Slot ${slot + 1} kept a different value for the ${LAYOUT[STEELSERIES_APEX_PRO_2023_SLOTS.indexOf(targets[index]!)]!.label} key.`);
    return { row, col, actuation: actuationOf(key) };
  });
}

export async function steelseriesOp(client: any, op: string, args: any, scope: string): Promise<unknown> {
  switch (op) {
    case "keys":
      return readKeys(client, scope);
    case "setActuation":
      return setActuation(client, args, scope);
    default:
      throw new Error(`Unknown keyboard operation ${op}`);
  }
}

export async function steelseriesSections(client: any, status: any, scope: string) {
  const sections: any[] = [];
  const count: number = status.profileCount ?? 0;
  if (count > 0) {
    const slot = editSlot(scope, count);
    const profile = await client.readAnalogProfile(slot).catch(() => null);
    const controls: any[] = [{
      id: `${PREFIX}slot`, label: "Save changes to", kind: "choice", current: slot,
      options: Array.from({ length: count }, (_, i) => ({ value: i, label: `Slot ${i + 1}` })),
      description: "Each change to key settings or Rapid Tap is written to this on-board slot straight away. The keyboard doesn't report which slot it is using.",
    }, {
      id: `${PREFIX}live`, label: "Apply live too", kind: "toggle", current: liveScopes.get(scope) ?? false,
      description: "On: changes take effect straight away, and the keyboard runs this slot's whole key table until it switches profile. Off: only the slot is changed, and if it is the slot in use the keyboard may pick the change up only when it next loads it.",
    }];
    if (typeof profile?.rapidTapEnabled === "boolean") {
      controls.push({ id: `${PREFIX}rapidTap`, label: "Rapid Tap", kind: "toggle", current: profile.rapidTapEnabled });
    }
    sections.push({ title: "On-board profile", controls });
  }
  sections.push({ title: "Lighting", controls: [{
    id: `${PREFIX}colour`, label: "Colour for every key", kind: "color", current: sentColours.get(scope) ?? "",
    description: "Sent to every key. The keyboard doesn't report its lighting back, so this shows the last colour sent from here, and it isn't saved to a slot.",
  }] });
  return sections;
}

export async function writeSteelseriesKeyboard(client: any, action: string, value: unknown, scope: string): Promise<void> {
  const id = action.slice(`control:${PREFIX}`.length);
  if (id === "colour") {
    const match = typeof value === "string" ? /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(value) : null;
    if (!match) throw new RangeError("Pick a colour.");
    const [red, green, blue] = match.slice(1).map((part) => parseInt(part, 16));
    await client.setSolidLighting(red, green, blue);
    sentColours.set(scope, (value as string).toLowerCase());
    return;
  }
  const count = wired(await client.readStatus());
  if (id === "slot") {
    if (!Number.isInteger(value) || (value as number) < 0 || (value as number) >= count) throw new RangeError("Pick a slot.");
    editSlots.set(scope, value as number);
  } else if (id === "live") {
    if (typeof value !== "boolean") throw new RangeError("Turn live changes on or off.");
    liveScopes.set(scope, value);
  } else if (id === "rapidTap") {
    if (typeof value !== "boolean") throw new RangeError("Turn Rapid Tap on or off.");
    const slot = editSlot(scope, count);
    if (liveScopes.get(scope)) {
      await client.readAnalogProfile(slot);
      await client.setRapidTap(value);
      await client.saveProfile(slot);
    } else {
      await client.updateProfileSlot(slot, { rapidTapEnabled: value });
    }
    if ((await client.readAnalogProfile(slot)).rapidTapEnabled !== value) throw new Error(`Slot ${slot + 1} kept a different Rapid Tap setting.`);
  } else {
    throw new Error(`Unknown SteelSeries keyboard control ${id}.`);
  }
}
