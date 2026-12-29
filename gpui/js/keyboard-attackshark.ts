import type { AttackSharkKeymapEntry } from "@openmouse/keyboard-protocol/attackshark";
import { MCHOSE_MEDIA_NAMES } from "@openmouse/keyboard-protocol/mchose";
import { viaBasicKeycode } from "@openmouse/keyboard-protocol/via";

export const attacksharkFeatures = (status: any) => (status.attackshark ? { actuation: true } : null);

const ROWS = 6;
const COLUMNS = 15;
const GRID_TOLERANCE = 1e-3;

const KIND = { key: 0, media: 3, function: 10 };
const FN_KEY = 1;
const KIND_LABELS: Record<number, string> = { 1: "Mouse", 8: "Profile", 9: "Macro", 13: "Light" };

const usageLabel = (usage: number) => viaBasicKeycode(usage)?.label ?? `0x${usage.toString(16)}`;

function keyLabel({ kind, modifier, usage, extra }: AttackSharkKeymapEntry): string {
  if (kind === KIND.key) return [modifier, usage, extra].filter(Boolean).map(usageLabel).join("+");
  if (kind === KIND.media) return MCHOSE_MEDIA_NAMES[usage | (extra << 8)] ?? "Media";
  if (kind === KIND.function && modifier === FN_KEY) return "Fn";
  return KIND_LABELS[kind] ?? "Special";
}

const osLayer = () => (navigator.userAgent.includes("Mac") ? 1 : 0);

function fieldsFor({ countsPerMm, minCount, maxCount }: any) {
  const range = { min: minCount / countsPerMm, max: maxCount / countsPerMm, step: 1 / countsPerMm };
  return [
    { id: "travel", name: "Actuation point", hint: "How far a key goes down before it registers.", ...range },
    { id: "release", name: "Release point", hint: "Where a key lets go on its way back up.", ...range },
  ];
}

async function readBoard(client: any, { attackshark: settings }: any) {
  if (!settings) throw new Error("This app can't change that on this keyboard yet.");
  const firstRow = settings.model === "x68he" ? 1 : 0;
  const keymap: AttackSharkKeymapEntry[] = await client.readKeymap(osLayer());
  const keys = keymap
    .map((entry, slot) => ({ entry, slot, row: slot % ROWS, col: Math.floor(slot / ROWS) }))
    .filter(({ entry, row, col }) => row >= firstRow && col < COLUMNS && (entry.kind || entry.modifier || entry.usage || entry.extra));
  return { settings, firstRow, keys };
}

const actuationOf = (slot: number, travel: number[], release: number[], countsPerMm: number) => ({
  travel: travel[slot]! / countsPerMm,
  release: release[slot]! / countsPerMm,
});

async function readKeys(client: any, status: any) {
  const { settings, firstRow, keys } = await readBoard(client, status);
  const travel: number[] = await client.readActuationTravel();
  const release: number[] = await client.readReleaseTravel();
  return {
    layer: 0,
    layers: 1,
    width: COLUMNS,
    stored: true,
    fields: fieldsFor(settings),
    modes: [],
    categories: [],
    keys: keys.map(({ entry, slot, row, col }) => {
      const label = keyLabel(entry);
      return {
        row, col, x: col, y: row - firstRow, w: 1,
        code: entry.usage, label, standard: entry.usage, standardLabel: label,
        actuation: actuationOf(slot, travel, release, settings.countsPerMm),
      };
    }),
  };
}

async function setActuation(client: any, args: any, status: any) {
  const { settings, keys } = await readBoard(client, status);
  const fields = fieldsFor(settings);
  const chosen: unknown[] = Array.isArray(args.keys) ? args.keys : [];
  const patch: Record<string, number> = args.patch ?? {};
  const targets = chosen.map((key) => (Array.isArray(key) ? keys.find((k) => k.row === key[0] && k.col === key[1]) : undefined));
  if (targets.length === 0 || targets.includes(undefined) || Object.keys(patch).length === 0
    || Object.entries(patch).some(([name, value]) => !fields.some((field) => field.id === name) || !Number.isFinite(value))) {
    throw new RangeError("Those keys or values can't be set.");
  }
  const { countsPerMm, minCount, maxCount } = settings;
  const changes: Record<string, { slot: number; count: number }[]> = {};
  for (const { id, name, min, max, step } of fields) {
    if (patch[id] === undefined) continue;
    const exact = patch[id] * countsPerMm;
    const count = Math.round(exact);
    if (count < minCount || count > maxCount || Math.abs(exact - count) > GRID_TOLERANCE) {
      throw new RangeError(`${name} must be ${min} to ${max} mm in ${step} mm steps.`);
    }
    changes[id] = targets.map((key) => ({ slot: key!.slot, count }));
  }
  const travel: number[] = changes.travel ? await client.writeActuationSlots(changes.travel) : await client.readActuationTravel();
  const release: number[] = changes.release ? await client.writeReleaseSlots(changes.release) : await client.readReleaseTravel();
  return targets.map((key) => ({ row: key!.row, col: key!.col, actuation: actuationOf(key!.slot, travel, release, countsPerMm) }));
}

export async function attacksharkOp(client: any, op: string, args: any, status: any): Promise<unknown> {
  switch (op) {
    case "keys":
      return readKeys(client, status);
    case "setActuation":
      return setActuation(client, args, status);
    default:
      throw new Error(`Unknown keyboard operation ${op}`);
  }
}
