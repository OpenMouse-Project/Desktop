import { isBlankSector, macroJumpTargets, macroSectorOf, parseDirectory } from "@openmouse/protocol/drivers/logitech/onboard-profiles";
import type { LogitechButtonAction, LogitechButtonBinding } from "@openmouse/protocol/drivers/logitech/onboard-profiles";
import { snapDpi } from "@openmouse/protocol/logitech";
import { bindingFor } from "./lib/logitech-commands";

type Layer = "primary" | "g-shift";
type Change = { id: string; layer: Layer; button: number; binding: LogitechButtonAction | LogitechButtonBinding; raw?: number[] };

const ID = /^logi\.button\.(primary|g-shift)\.(\d+)$/;
const text = (error: unknown) => (error instanceof Error ? error.message : String(error));

const STORED = "logi.stored.";
const HOME_MODE = STORED + "mode";
const LOD: Record<string, number> = { Low: 1, Medium: 2, High: 3 };

export const isStoredButton = (id: string): boolean => ID.test(id);
export const isStoredSetting = (id: string): boolean => id.startsWith(STORED) && id !== HOME_MODE;

export function takeHomeMode(controls: Record<string, unknown> | undefined): boolean {
  const mode = controls?.[HOME_MODE];
  if (controls) delete controls[HOME_MODE];
  return mode === "Onboard";
}

type Applied = { dpi?: number; dpiY?: number; pollingRateHz?: number; liftOffDistance?: string };
type Settings = { ids: string[]; values: Record<string, unknown>; applied: Applied; reload: boolean };

function stagesFor(value: any, options: readonly number[] | undefined): { plan: { stages: any[]; defaultIndex: number }; applied: Applied; changed: boolean } {
  const { stages, dpi, lod } = value;
  const index = Math.min(value.defaultIndex ?? 0, stages.length - 1);
  const snap = (v: number) => (options?.length ? snapDpi(options as number[], v) : Math.round(v));
  const level = lod !== undefined && stages.some((stage: any) => stage.lod > 0) ? LOD[lod] : undefined;
  if (lod !== undefined && level === undefined) console.warn("[profiles] this profile doesn't store a lift-off distance, it stays as it is");
  const next = stages.map((stage: any, i: number) => ({
    ...stage,
    ...(level !== undefined && { lod: level }),
    ...(dpi !== undefined && i === index && { x: snap(dpi.x), y: snap(dpi.y) }),
  }));
  const edited = dpi !== undefined || lod !== undefined;
  const stray = stages.find((stage: any) => options?.length && !(options.includes(stage.x) && options.includes(stage.y)));
  if (edited && stray) throw new Error(`The mouse stores ${stray.x} DPI, which it could not take back after the game.`);
  return {
    plan: { stages: next, defaultIndex: index },
    applied: { dpi: next[index].x, dpiY: next[index].y, ...(level !== undefined && { liftOffDistance: lod }) },
    changed: !edited || JSON.stringify(next) !== JSON.stringify(stages),
  };
}

function changeFor(id: string, value: unknown): { sector?: number; change: Change } {
  const [, layer, button] = ID.exec(id)!;
  const place = { id, layer: layer as Layer, button: Number(button) };
  if (value === null || typeof value !== "object") return { change: { ...place, binding: bindingFor(String(value)) } };
  const { sector, raw, command } = value as { sector: number; raw?: number[]; command?: string };
  if (command !== undefined) return { sector, change: { ...place, binding: bindingFor(command) } };
  if (!raw) throw new Error("There is no stored button to put back.");
  return { sector, change: { ...place, binding: { kind: "stored", raw }, raw } };
}

async function goneMacros(client: any, sector: number | undefined, macros: Set<number>): Promise<Set<number>> {
  const gone = new Set<number>();
  if (macros.size === 0) return gone;
  const { featureIndex, sectorSize } = await client.openActiveProfile(sector);
  const profiles = parseDirectory(await client.readProfileSector(featureIndex, 0, Math.min(sectorSize, 64)));
  for (const macro of macros) {
    const bytes = profiles.some((entry) => entry.sector === macro) ? null : await client.readProfileSector(featureIndex, macro, sectorSize);
    if (!bytes || isBlankSector(bytes) || !macroJumpTargets(bytes)) gone.add(macro);
  }
  return gone;
}

async function writeSector(client: any, sector: number | undefined, changes: Change[], settings: Record<string, unknown> = {}): Promise<void> {
  const macros = new Set(changes.flatMap(({ raw }) => macroSectorOf(raw) ?? []));
  const gone = await goneMacros(client, sector, macros);
  const kept = changes.filter(({ raw }) => !gone.has(macroSectorOf(raw) ?? -1));
  for (const { button } of changes.filter((change) => !kept.includes(change))) {
    console.warn(`[profiles] button ${button} of profile ${sector} keeps its command: its macro is gone from the mouse`);
  }
  if (kept.length === 0 && Object.keys(settings).length === 0) return;
  const buttonAssignments = kept.map(({ layer, button, binding }) => ({ layer, button, binding }));
  await client.writeActiveProfile({ sector, ...settings, ...(kept.length > 0 && { buttonAssignments }) });
}

async function writeWithSettings(client: any, sector: number | undefined, changes: Change[], settings: Settings): Promise<string | undefined> {
  try {
    await writeSector(client, sector, changes, settings.values);
  } catch (error) {
    if (changes.length > 0) await writeSector(client, sector, changes);
    return text(error);
  }
  if (settings.reload) {
    await client.setCurrentProfile(sector).catch((error: unknown) => console.warn(`[profiles] profile ${sector} was not reloaded: ${text(error)}`));
  }
  return undefined;
}

export async function writeStoredProfile(client: any, entries: [string, unknown][], options?: readonly number[]): Promise<{ failed: Map<string, string>; applied: Applied }> {
  const failed = new Map<string, string>();
  const applied: Applied = {};
  const sectors = new Map<number | undefined, Change[]>();
  const settings = new Map<number | undefined, Settings>();
  for (const [id, value] of entries) {
    try {
      if (isStoredSetting(id)) {
        const { sector, ...fields } = value as any;
        const stages = fields.stages ? stagesFor(fields, options) : undefined;
        const own: Settings = settings.get(sector) ?? { ids: [], values: {}, applied: {}, reload: false };
        const rate = fields.reportRateWiredHz ?? fields.reportRateWirelessHz;
        settings.set(sector, {
          ids: [...own.ids, id],
          values: { ...own.values, ...(stages ? { dpiStages: stages.plan } : fields) },
          applied: { ...own.applied, ...(stages ? stages.applied : { pollingRateHz: rate }) },
          reload: own.reload || !stages || stages.changed,
        });
        if (!sectors.has(sector)) sectors.set(sector, []);
        continue;
      }
      const { sector, change } = changeFor(id, value);
      sectors.set(sector, [...(sectors.get(sector) ?? []), change]);
    } catch (error) {
      failed.set(id, text(error));
    }
  }
  for (const [sector, changes] of sectors) {
    const extra = settings.get(sector);
    try {
      const refused = extra ? await writeWithSettings(client, sector, changes, extra) : await writeSector(client, sector, changes);
      if (refused) for (const id of extra!.ids) failed.set(id, refused);
      else Object.assign(applied, extra?.applied);
    } catch (error) {
      for (const id of [...changes.map((change) => change.id), ...(extra?.ids ?? [])]) failed.set(id, text(error));
    }
  }
  return { failed, applied };
}
