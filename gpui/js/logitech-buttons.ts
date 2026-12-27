import {
  PROFILE_FN, capabilitiesForFormat, decodeOnboardProfile, dpiStageCapabilitiesForOptions, isBaseV6, isBlankSector, layoutForFormat,
  macroJumpTargets, macroSectorOf, parseDirectory, reportRateCapabilitiesFor, reportRatesForDevice, validateDpiStagePlan,
} from "@openmouse/protocol/drivers/logitech/onboard-profiles";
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
type Stage = { x: number; y: number; lod: number };
type Link = "reportRateWiredHz" | "reportRateWirelessHz";
type Setting = { values: Record<string, unknown>; applied: Applied; stage?: number; missing?: string };

const FIRMWARE = 0x0003;
const ONBOARD_PROFILES = 0x8100;
const LINKS: Link[] = ["reportRateWiredHz", "reportRateWirelessHz"];
const isEdit = (value: any): boolean => ["dpi", "lod", "hz"].some((field) => value[field] !== undefined);
const sameStages = (a: Stage[], b: Stage[]) => a.length === b.length && a.every((s, i) => s.x === b[i].x && s.y === b[i].y && s.lod === b[i].lod);

const usedSlots = (bytes: Uint8Array, formatId: number): number[] => {
  const start = layoutForFormat(formatId).dpi + 2;
  const size = isBaseV6(formatId) ? 5 : 2;
  const speed = (slot: number) => bytes[start + slot * size] | (bytes[start + slot * size + 1] << 8);
  return [0, 1, 2, 3, 4].filter((slot) => speed(slot) !== 0 && speed(slot) !== 0xffff);
};

export function withoutLiftOff(entries: [string, unknown][]): [string, unknown][] {
  return entries.flatMap(([id, value]: [string, any]): [string, unknown][] => {
    if (value?.lod === undefined) return [[id, value]];
    const { lod, ...rest } = value;
    return isEdit(rest) ? [[id, rest]] : [];
  });
}

export function liveSettings(entries: [string, unknown][]): Record<string, unknown> {
  const live: Record<string, unknown> = {};
  for (const [, value] of entries as [string, any][]) {
    if (value?.dpi) Object.assign(live, { dpi: value.dpi.x, dpiY: value.dpi.y });
    if (value?.hz !== undefined) live.pollingRateHz = value.hz;
    if (value?.lod !== undefined) live.liftOffDistance = value.lod;
  }
  return live;
}

export async function unitOf(client: any): Promise<string | null> {
  const { index } = await client.getFeature(FIRMWARE);
  return (await client.readIdentity(index)).unitId;
}

export async function sameMouse(client: any, unit?: string): Promise<void> {
  const answers = unit ? await unitOf(client) : null;
  if (answers && answers !== unit) throw new Error("Another mouse answers here now.");
}

export async function currentStage(client: any): Promise<number | undefined> {
  const { index } = await client.getFeature(ONBOARD_PROFILES);
  return (await client.request(index, PROFILE_FN.getCurrentDpiIndex).catch(() => null))?.[3];
}

export async function runsOnboard(client: any): Promise<{ onboard: boolean; sector: number | null }> {
  const { index } = await client.getFeature(ONBOARD_PROFILES);
  const { deviceMode, activeProfile } = await client.readProfileState(index);
  return { onboard: deviceMode === "Onboard", sector: activeProfile };
}

async function planStages(client: any, formatId: number, now: any, value: any): Promise<Setting> {
  const stages: Stage[] = value.stages;
  const options: number[] = await client.getDpiOptions();
  const capabilities = dpiStageCapabilitiesForOptions(capabilitiesForFormat(formatId).dpiStages, options);
  const defaultIndex = Math.min(value.defaultIndex ?? 0, stages.length - 1);
  const refused = (list: Stage[]) => validateDpiStagePlan({ stages: list, defaultIndex }, capabilities, !isBaseV6(formatId), layoutForFormat(formatId).dpiY !== null)
    ?? (list.every((s) => options.includes(s.x) && options.includes(s.y)) ? null : "The mouse does not offer that DPI.");
  const stored = sameStages(now.dpiStages, stages) && Math.min(now.defaultDpiIndex ?? 0, stages.length - 1) === defaultIndex;
  if (!isEdit(value)) {
    const why = stored ? null : refused(stages);
    if (why) throw new Error(why);
    const stage = value.index < stages.length ? value.index : undefined;
    const shown = stages[stage ?? defaultIndex];
    return { values: stored ? {} : { dpiStages: { stages, defaultIndex } }, applied: { dpi: shown.x, dpiY: shown.y }, stage: stage ?? undefined };
  }
  if (refused(stages)) throw new Error(`The mouse stores ${stages.map((s) => s.x).join(", ")} DPI, which it could not take back after the game.`);
  const slots = usedSlots(now.raw, formatId);
  if (slots.length > 1 && slots.some((slot, i) => slot !== i)) {
    throw new Error("The mouse stores an empty speed stage between the others, which would not come back after the game.");
  }
  const { dpi, lod } = value;
  const snap = (v: number) => snapDpi(options, v);
  const level = lod !== undefined && stages.some((stage) => stage.lod > 0) ? LOD[lod] : undefined;
  const next = stages.map((stage, i) => ({
    ...stage,
    ...(level !== undefined && { lod: level }),
    ...(dpi !== undefined && i === defaultIndex && { x: snap(dpi.x), y: snap(dpi.y) }),
  }));
  const why = refused(next);
  if (why) throw new Error(why);
  const changed = !sameStages(now.dpiStages, next);
  const loads = (dpi !== undefined && (changed || !value.again)) || (changed && slots[0] !== 0);
  return {
    values: changed ? { dpiStages: { stages: next, defaultIndex } } : {},
    applied: { ...(dpi !== undefined && { dpi: next[defaultIndex].x, dpiY: next[defaultIndex].y }), ...(level !== undefined && { liftOffDistance: lod }) },
    stage: loads ? (changed ? defaultIndex : slots[defaultIndex]) : undefined,
    missing: lod !== undefined && level === undefined ? "This profile does not store a lift-off distance." : undefined,
  };
}

async function planRate(client: any, formatId: number, now: any, value: any): Promise<Setting> {
  const rates: number[] = await client.getSupportedPollingRateOptions();
  const wired = client.wiredConnection ? "wired" : "wireless";
  const offers = (link: Link, hz: number) => reportRatesForDevice(
    reportRateCapabilitiesFor(formatId, client.usbTransportId), link === "reportRateWiredHz" ? "wired" : "wireless", rates, wired, !isBaseV6(formatId),
  ).includes(hz);
  const stored: Record<Link, number | null> = { reportRateWiredHz: now.reportRateWired, reportRateWirelessHz: now.reportRateWireless };
  if (!isEdit(value)) {
    const back = LINKS.filter((link) => value[link] != null && value[link] !== stored[link]);
    const missing = back.find((link) => !offers(link, value[link]));
    if (missing) throw new Error(`The mouse does not offer ${value[missing]} Hz.`);
    const shown = value[wired === "wired" ? "reportRateWiredHz" : "reportRateWirelessHz"];
    return { values: Object.fromEntries(back.map((link) => [link, value[link]])), applied: shown != null ? { pollingRateHz: shown } : {} };
  }
  const link = value.link as Link;
  if (value[link] == null || !offers(link, value[link])) throw new Error(`The mouse stores ${value[link] ?? "no"} Hz, which it could not take back after the game.`);
  if (!offers(link, value.hz)) throw new Error(`The mouse does not offer ${value.hz} Hz.`);
  return { values: value.hz === stored[link] ? {} : { [link]: value.hz }, applied: { pollingRateHz: value.hz } };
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

type Outcome = { failed: Map<string, string>; skipped: Map<string, string>; applied: Applied };

async function writeWithSettings(client: any, sector: number, changes: Change[], wanted: [string, any][], out: Outcome): Promise<void> {
  const refuse = (id: string, value: any, error: unknown) => (isEdit(value) ? out.skipped : out.failed).set(id, text(error));
  const { formatId, profile } = await client.openActiveProfile(sector);
  await client.ensureProfileLinkContext(formatId);
  const now = decodeOnboardProfile(profile, formatId, { sector, enabled: true }, true);
  const plans: { id: string; value: any; setting: Setting }[] = [];
  for (const [id, value] of wanted) {
    try {
      plans.push({ id, value, setting: await (value.stages ? planStages : planRate)(client, formatId, now, value) });
    } catch (error) {
      refuse(id, value, error);
    }
  }
  const running = await runsOnboard(client);
  const here = running.onboard && running.sector === sector;
  const before = here ? await currentStage(client) : undefined;
  let done = plans;
  try {
    await writeSector(client, sector, changes, Object.assign({}, ...plans.map(({ setting }) => setting.values)));
  } catch (error) {
    if (!plans.some(({ setting }) => Object.keys(setting.values).length)) throw error;
    await writeSector(client, sector, changes);
    done = [];
    for (const plan of plans) {
      try {
        await writeSector(client, sector, [], plan.setting.values);
        done.push(plan);
      } catch (error) {
        refuse(plan.id, plan.value, error);
      }
    }
  }
  const written = done.some(({ setting }) => Object.keys(setting.values).length);
  const reload = written || done.some(({ value }) => !isEdit(value));
  let live = done;
  if (here && reload) {
    try {
      await client.setCurrentProfile(sector).catch(() => client.setCurrentProfile(sector));
    } catch (error) {
      console.warn(`[profiles] profile ${sector} was not reloaded: ${text(error)}`);
      if (written) {
        for (const { id, value } of done) refuse(id, value, error);
        return;
      }
      live = [];
    }
  }
  for (const { id, setting } of done) if (setting.missing) out.skipped.set(id, setting.missing);
  if (!here) return;
  const picks = done.find(({ setting }) => setting.stage !== undefined);
  const stage = picks?.setting.stage ?? (reload ? before : undefined);
  try {
    if (stage !== undefined && await currentStage(client) !== stage) {
      const { index } = await client.getFeature(ONBOARD_PROFILES);
      const pick = () => client.request(index, PROFILE_FN.setCurrentDpiIndex, stage);
      await pick().catch(pick);
    }
  } catch (error) {
    console.warn(`[profiles] profile ${sector} did not take its speed stage: ${text(error)}`);
    const on = await currentStage(client).catch(() => undefined);
    if (picks && on !== undefined && on !== stage) {
      live = live.filter((plan) => plan !== picks);
      if (isEdit(picks.value)) refuse(picks.id, picks.value, error);
    }
  }
  Object.assign(out.applied, ...live.map(({ setting }) => setting.applied));
}

export async function writeStoredProfile(client: any, entries: [string, unknown][], unit?: string): Promise<Outcome> {
  await sameMouse(client, unit);
  const out: Outcome = { failed: new Map(), skipped: new Map(), applied: {} };
  const sectors = new Map<number | undefined, Change[]>();
  const settings = new Map<number | undefined, [string, any][]>();
  for (const [id, value] of entries) {
    try {
      const setting = isStoredSetting(id);
      const { sector, change } = setting ? { sector: (value as any).sector as number, change: [] } : changeFor(id, value);
      sectors.set(sector, (sectors.get(sector) ?? []).concat(change));
      if (setting) settings.set(sector, [...(settings.get(sector) ?? []), [id, value]]);
    } catch (error) {
      out.failed.set(id, text(error));
    }
  }
  for (const [sector, changes] of sectors) {
    const wanted = settings.get(sector) ?? [];
    try {
      if (wanted.length) await writeWithSettings(client, sector!, changes, wanted, out);
      else await writeSector(client, sector, changes);
    } catch (error) {
      for (const id of [...changes.map((change) => change.id), ...wanted.map(([id]) => id)]) out.failed.set(id, text(error));
    }
  }
  return out;
}
