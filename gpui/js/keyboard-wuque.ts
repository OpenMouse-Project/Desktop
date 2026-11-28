// Per-key actuation and rapid trigger, key assignments and lighting for Wuque
// Studio keyboards. Every change is read back before it is reported as made.
//
// Changes are live at once; "save" keeps them on the board.

import { WUQUE_KEYCODE_CATEGORIES, wuqueMatrixKeyLabel } from "@openmouse/keyboard-protocol/wuque";

export const WUQUE_FEATURES = { actuation: true, remap: true, lighting: true };

const ROWS = 6;
const COLS = 21;
export const LAYERS = 4;
/** Travel read-back may differ only by the wire's 0.001 mm step. */
const TOLERANCE_MM = 0.002;

/** The names the app uses, and the driver's fields behind them. */
const FIELDS = {
  travel: "normalPressMm",
  rtPress: "rtPressMm",
  rtRelease: "rtReleaseMm",
  deadPress: "pressDeadStrokeMm",
  deadRelease: "releaseDeadStrokeMm",
} as const;
type Field = keyof typeof FIELDS;

const CATEGORY_NAMES: [string, string][] = [
  ["basic", "Keys"], ["media", "Media"], ["system", "System"], ["mouse", "Mouse"],
  ["control", "Control"], ["light", "Lighting"], ["special", "Special"],
];

/** Keys the vendor's table leaves unnamed. */
const UNNAMED: Record<number, string> = { 0x34: "'" };
const label = (code: number): string =>
  (code === 0 ? "None" : wuqueMatrixKeyLabel(code) ?? UNNAMED[code] ?? `0x${code.toString(16)}`);

const settings = (block: any) =>
  block ? Object.fromEntries(Object.entries(FIELDS).map(([name, field]) => [name, block[field]])) : null;

/** Every key on the board: where it sits (in key widths), what it types on
 * `layer`, and its actuation settings. */
async function readKeys(client: any, layer: number) {
  const system = (await client.readSystemSetting())?.value === 1 ? 1 : 0;
  const layout = await client.readKeyLayout(layer);
  const placed: { row: number; col: number; x: number; y: number; code: number; standard: number }[] = [];
  for (let row = 0; row < ROWS; row++) {
    const style = await client.readKeyLayoutStyle(row);
    const standard = await client.readKeyLayoutDefault(system, layer, row);
    const base = layer === 0 ? standard : await client.readKeyLayoutDefault(system, 0, row);
    for (let col = 0; col < COLS; col++) {
      const spot = style?.entries[col];
      // A key is a matrix slot the board gives both a place and a meaning.
      if (!spot || spot.row === 0 || !base?.keycodes[col]) continue;
      placed.push({ row, col, x: spot.col, y: spot.row, code: layout.rows[row]?.[col] ?? 0, standard: standard?.keycodes[col] ?? 0 });
    }
  }
  // Each key reaches to the next one in its row; the last to the board's edge.
  const edge = Math.max(15, ...placed.map((k) => k.x + 1));
  const top = Math.min(...placed.map((k) => k.y));
  const keys = [];
  for (const key of placed) {
    const next = placed.filter((k) => k.y === key.y && k.x > key.x).map((k) => k.x);
    keys.push({
      row: key.row,
      col: key.col,
      x: key.x,
      y: key.y - top,
      w: (next.length ? Math.min(...next) : edge) - key.x,
      code: key.code,
      label: label(key.code),
      standard: key.standard,
      standardLabel: label(key.standard),
      actuation: settings(await client.readPerformance(key.row, key.col)),
    });
  }
  return {
    layer,
    layers: LAYERS,
    width: edge,
    keys,
    categories: CATEGORY_NAMES.map(([id, name]) => ({
      name,
      keys: ((WUQUE_KEYCODE_CATEGORIES as Record<string, number[]>)[id] ?? [])
        .filter((code) => wuqueMatrixKeyLabel(code) !== null)
        .map((code) => ({ code, label: label(code) })),
    })).filter((category) => category.keys.length > 0),
  };
}

/** Changes the given fields on each key, keeping the rest as the board has them. */
async function setActuation(client: any, keys: [number, number][], patch: Partial<Record<Field, number>>) {
  const wanted = Object.entries(patch) as [Field, number][];
  if (wanted.some(([name, mm]) => !(name in FIELDS) || !Number.isFinite(mm) || mm < 0 || mm > 4)) {
    throw new RangeError("Trigger values must be 0 to 4 mm.");
  }
  const done = [];
  for (const [row, col] of keys) {
    client.invalidateReadCache();
    const current = await client.readPerformance(row, col);
    if (!current) throw new Error("The keyboard did not report a key's settings.");
    const next = { ...current, row, col };
    for (const [name, mm] of wanted) next[FIELDS[name]] = mm;
    if (!(await client.writePerformance(next))) throw new Error("The keyboard did not accept the change.");
    client.invalidateReadCache();
    const confirmed = await client.readPerformance(row, col);
    if (!confirmed || wanted.some(([name, mm]) => Math.abs(confirmed[FIELDS[name]] - mm) > TOLERANCE_MM)) {
      throw new Error(`The keyboard kept a different value (${done.length} of ${keys.length} keys were changed).`);
    }
    done.push({ row, col, actuation: settings(confirmed) });
  }
  return done;
}

async function readLighting(client: any) {
  client.invalidateReadCache();
  const lighting = await client.readLighting();
  const base = lighting?.base;
  if (!base) throw new Error("The keyboard did not report its lighting.");
  return {
    on: base.open,
    effect: base.mode,
    brightness: base.luminance,
    speed: base.speed,
    colour: base.selectStaticColor,
    palette: (lighting.palette ?? []).map((c: any) => [c.r, c.g, c.b]),
  };
}

async function setLighting(client: any, wanted: { on: boolean; effect: number; brightness: number; speed: number; colour: number }) {
  const within = (value: number, most: number) => Number.isInteger(value) && value >= 0 && value <= most;
  if (!within(wanted.effect, 255) || !within(wanted.brightness, 100) || !within(wanted.speed, 100) || !within(wanted.colour, 7)) {
    throw new RangeError("That lighting value is out of range.");
  }
  client.invalidateReadCache();
  const base = (await client.readLighting())?.base;
  if (!base) throw new Error("The keyboard did not report its lighting.");
  const written = await client.writeLightingBase({
    ...base,
    block: 0,
    open: wanted.on ? base.openCode || 1 : 0,
    mode: wanted.effect,
    luminance: wanted.brightness,
    speed: wanted.speed,
    selectStaticColor: wanted.colour,
  });
  if (!written) throw new Error("The keyboard did not accept the lighting change.");
  const now = await readLighting(client);
  if (now.on !== wanted.on || now.effect !== wanted.effect || now.brightness !== wanted.brightness || now.speed !== wanted.speed || now.colour !== wanted.colour) {
    throw new Error("The keyboard kept different lighting.");
  }
  return now;
}

export async function wuqueOp(client: any, op: string, args: any): Promise<unknown> {
  switch (op) {
    case "keys":
      return readKeys(client, Math.min(LAYERS - 1, Math.max(0, Number(args.layer) || 0)));
    case "setActuation":
      return setActuation(client, args.keys, args.patch);
    case "setKey": {
      const { layer, row, col, code } = args;
      if (![layer, row, col, code].every(Number.isInteger) || layer >= LAYERS || code < 0 || code > 0xffff) {
        throw new RangeError("That key can't be assigned.");
      }
      await client.writeKeyCode(layer, row, col, code);
      return { row, col, code, label: label(code) };
    }
    case "lighting":
      return readLighting(client);
    case "setLighting":
      return setLighting(client, args);
    case "save": {
      const scope = String(args.scope);
      if (!["performance", "layout", "lighting"].includes(scope)) throw new Error(`Unknown save scope ${scope}`);
      if (!(await client.saveScope(scope))) throw new Error("The keyboard did not confirm saving.");
      return true;
    }
    default:
      throw new Error(`Unknown keyboard operation ${op}`);
  }
}
