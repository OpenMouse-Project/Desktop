import { PROFILE_FN } from "@openmouse/protocol/drivers/logitech/onboard-profiles";

const ONBOARD_PROFILES_FEATURE = 0x8100;
const EXTENDED_DPI_FEATURE = 0x2202;
const LEGACY_DPI_FEATURE = 0x2201;

export interface LiveDpi {
  x: number;
  y: number;
}

export type OnboardModeName = "Onboard" | "Host" | "Unknown";

const delay = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

async function profileFeature(client: any): Promise<number> {
  const feature = await client.getFeature(ONBOARD_PROFILES_FEATURE);
  if (!feature?.index) throw new Error("This mouse does not expose onboard-profile controls.");
  return feature.index;
}

export async function readProfileMode(client: any): Promise<OnboardModeName> {
  const feature = await profileFeature(client);
  const reply = await client.request(feature, PROFILE_FN.getMode);
  const value = reply?.[3];
  return value === 1 ? "Onboard" : value === 2 ? "Host" : "Unknown";
}

export async function readActiveDpiIndex(client: any): Promise<number | null> {
  try {
    const feature = await profileFeature(client);
    const reply = await client.request(feature, PROFILE_FN.getCurrentDpiIndex);
    const index = reply?.[3];
    return typeof index === "number" && index >= 0 && index < 16 ? index : null;
  } catch {
    return null;
  }
}

export async function readCurrentProfileSector(client: any): Promise<number | null> {
  try {
    const feature = await profileFeature(client);
    const reply = await client.request(feature, PROFILE_FN.getCurrentProfile);
    const sector = ((reply?.[3] ?? 0) << 8) | (reply?.[4] ?? 0);
    return sector > 0 ? sector : null;
  } catch {
    return null;
  }
}

export async function setActiveDpiIndex(client: any, index: number): Promise<void> {
  const feature = await profileFeature(client);
  await client.request(feature, PROFILE_FN.setCurrentDpiIndex, index & 0xff);
}

export async function readLiveDpi(client: any, separateAxes?: boolean): Promise<LiveDpi> {
  const extended = await client.getFeature(EXTENDED_DPI_FEATURE).catch(() => ({ index: 0 }));
  if (extended?.index) {
    const configuration = await client.readDpiConfiguration(extended.index);
    return { x: configuration.x, y: separateAxes === false ? configuration.x : configuration.y };
  }
  const legacy = await client.getFeature(LEGACY_DPI_FEATURE).catch(() => ({ index: 0 }));
  if (legacy?.index) {
    const reading = await client.readLegacyDpi(legacy.index);
    return { x: reading.dpi, y: reading.dpi };
  }
  const dpi = await client.readCurrentDpi();
  return { x: dpi, y: dpi };
}

function stageMatchesLive(stage: { x: number; y: number }, live: LiveDpi): boolean {
  return stage.x === live.x && stage.y === live.y;
}

export function dpiStageIndicesToEdit(
  stages: Array<{ x: number; y: number }>,
  activeIndex: number | null,
  live: LiveDpi,
  defaultIndex: number | null | undefined,
): number[] {
  if (stages.length === 0) return [];
  const activeValid = activeIndex !== null && activeIndex >= 0 && activeIndex < stages.length;
  if (activeValid && stageMatchesLive(stages[activeIndex], live)) return [activeIndex];
  const matching = stages
    .map((stage, index) => ({ stage, index }))
    .filter(({ stage }) => stageMatchesLive(stage, live))
    .map(({ index }) => index);
  if (matching.length > 0) return matching;
  if (activeValid) return [activeIndex];
  const fallback = typeof defaultIndex === "number" && defaultIndex >= 0 && defaultIndex < stages.length
    ? defaultIndex
    : 0;
  return [fallback];
}

export function stageAfterEdit(
  before: Array<{ x: number; y: number }>,
  defaultBefore: number | null | undefined,
  plan: { stages: Array<{ x: number; y: number }>; defaultIndex: number },
  active: number | null,
): number | null {
  const stored = (index: number | null) => (index !== null && index >= 0 && index < plan.stages.length ? index : null);
  if (plan.stages.length < before.length) {
    const running = active === null ? undefined : before[active];
    if (active === null || !running) return null;
    const same = plan.stages.flatMap((stage, index) => (stage.x === running.x && stage.y === running.y ? [index] : []));
    return stored(same.filter((index) => index <= active).pop() ?? same[0] ?? plan.defaultIndex);
  }
  return stored(defaultBefore != null && plan.defaultIndex !== defaultBefore ? plan.defaultIndex : active);
}

async function waitForCheck(check: () => Promise<boolean>, attempts = 4): Promise<boolean> {
  for (let attempt = 0; attempt < attempts; attempt += 1) {
    if (await check().catch(() => false)) return true;
    if (attempt < attempts - 1) await delay(150);
  }
  return false;
}

export async function reloadProfileAndVerify(
  client: any,
  sector: number,
  options: { activeDpiIndex?: number | null; verify?: () => Promise<boolean> },
): Promise<boolean> {
  const verify = options.verify;
  const active = options.activeDpiIndex ?? null;
  const select = async () => {
    await client.setCurrentProfile(sector);
    if (active !== null) await setActiveDpiIndex(client, active).catch(() => undefined);
  };

  await select();
  if (!verify) return true;
  if (await waitForCheck(verify)) return true;

  const originalMode = await readProfileMode(client).catch(() => "Unknown");
  if (originalMode === "Host") return false;
  try {
    await client.setOnboardMode("Host");
    await client.setOnboardMode("Onboard");
    await select();
    if (await waitForCheck(verify)) return true;
  } catch (error) {
    if (originalMode === "Onboard") await client.setOnboardMode("Onboard").catch(() => undefined);
    throw error;
  }
  return false;
}

export async function runsProfile(client: any, sector: number): Promise<boolean> {
  const mode = await readProfileMode(client).catch(() => "Unknown");
  return mode === "Onboard" && (await readCurrentProfileSector(client)) === sector;
}

export async function reloadIfRunning(client: any, sector: number, activeDpiIndex: number | null): Promise<void> {
  if (!(await runsProfile(client, sector))) return;
  await reloadProfileAndVerify(client, sector, { activeDpiIndex }).catch((error: unknown) => {
    console.warn(`[profiles] profile ${sector} is saved but was not loaded again: ${error instanceof Error ? error.message : String(error)}`);
  });
}
