// Editing a mouse's on-device DPI stages: each stage's value (and Y, where the
// mouse keeps the axes apart), how many stages there are, their indicator
// colours, and which one is active. What is offered depends on what the driver
// that answered can write; the rules follow the web app's DPI card.

import { snapDpi } from "@openmouse/protocol/logitech";
import { candidatesForDevice, createCandidateClient } from "./native-hid/brands";
import type { HidInterfaceInfo } from "./native-hid/tauri-hid-device";
import { callClientMethod } from "./generic-write";
import type { Control, Section } from "./controls";

export interface StageSupport {
  value: boolean;
  /** The setter that writes one stage's X and Y apart, if there is one. */
  axes: "setDpiStageAxes" | "setLunaFuryDpiStageAxes" | "setDpiStageAxis" | null;
  count: boolean;
  color: boolean;
  active: boolean;
  /** Endgame Gear's CPI levels, which carry their own X and Y. */
  cpi: boolean;
}

export const NO_STAGE_SUPPORT: StageSupport = { value: false, axes: null, count: false, color: false, active: false, cpi: false };

export const ALL_STAGE_SUPPORT: StageSupport = { value: true, axes: "setDpiStageAxes", count: true, color: true, active: true, cpi: false };

/** The driver named `driver` (the one that answered), unopened. */
function clientOf(info: HidInterfaceInfo, driver: string): any {
  for (const candidate of candidatesForDevice(info)) {
    try {
      // Constructing a client only stores the device; nothing is opened.
      const client = createCandidateClient(info, candidate) as any;
      if (client && (client.constructor.name || candidate.brand) === driver) return client;
    } catch {
      continue;
    }
  }
  return null;
}

/** What that driver can write. */
export function stageSupport(info: HidInterfaceInfo, driver: string): StageSupport {
  const client = clientOf(info, driver);
  return client ? supportOf((method) => typeof client[method] === "function") : NO_STAGE_SUPPORT;
}

/** The names of that driver's setters, which decide what else is offered. */
export function driverSetters(info: HidInterfaceInfo, driver: string): string[] {
  const names = new Set<string>();
  for (let o = clientOf(info, driver); o && o !== Object.prototype; o = Object.getPrototypeOf(o)) {
    for (const name of Object.getOwnPropertyNames(o)) {
      if (/^(set|reset|factoryReset|readLayer|calibrate|clearPairing)/.test(name)) names.add(name);
    }
  }
  return [...names];
}

export function supportOf(has: (method: string) => boolean): StageSupport {
  // A driver with `setDpiStages` cannot read its table back: it holds the
  // defaults until told otherwise. Each write here opens a fresh driver, so
  // changing one stage would put every other one back to its default.
  const writeOnlyTable = has("setDpiStages");
  const axes = (["setDpiStageAxes", "setLunaFuryDpiStageAxes", "setDpiStageAxis"] as const).find(has) ?? null;
  return {
    value: !writeOnlyTable && has("setDpiStageValue"),
    axes: writeOnlyTable ? null : axes,
    count: !writeOnlyTable && has("setDpiStageCount"),
    color: !writeOnlyTable && has("setDpiStageColor"),
    active: has("setActiveDpiStage"),
    cpi: has("setCpiStage"),
  };
}

/** Eight chips fit on one row. */
const COLOURS: [string, string][] = [
  ["#ff0000", "Red"], ["#ff8000", "Orange"], ["#ffff00", "Yellow"], ["#00ff00", "Green"],
  ["#00ffff", "Cyan"], ["#0000ff", "Blue"], ["#8000ff", "Purple"], ["#ffffff", "White"],
];

export interface DpiLimits { min: number; max: number; step: number }

/** The mouse's own limits where it states them, else the app's for this device. */
function limitsOf(status: any, fallback: DpiLimits): DpiLimits {
  const editor = status.ui?.dpiStageEditor;
  return {
    min: editor?.minDpi ?? fallback.min,
    max: editor?.maxDpi ?? fallback.max,
    step: editor?.stepDpi ?? fallback.step,
  };
}

const numbers = (list: unknown): list is number[] => Array.isArray(list) && list.length > 0 && list.every((n) => typeof n === "number");

/** The Performance tab's stage sections. Reads `status.stageSupport` and `status.dpiLimits`. */
export function stageSections(status: any): Section[] {
  const support: StageSupport = status.stageSupport ?? NO_STAGE_SUPPORT;
  const limits = limitsOf(status, status.dpiLimits ?? { min: 50, max: 30000, step: 50 });
  const slider = (id: string, label: string, current: number): Control =>
    ({ id, label, kind: "number", ...limits, unit: "DPI", current });
  const out: Section[] = [];

  if (numbers(status.dpiStages)) {
    const stages = status.dpiStages;
    const stagesY: number[] | null = support.axes && numbers(status.dpiStagesY) ? status.dpiStagesY : null;
    const controls: Control[] = [];
    const editor = status.ui?.dpiStageEditor;
    if (support.count && editor?.countEditable === true && editor.maxStages > 1) {
      controls.push({
        id: "perf.stageCount",
        label: "Number of stages",
        kind: "choice",
        options: Array.from({ length: editor.maxStages }, (_, i) => ({ value: i + 1, label: String(i + 1) })),
        current: stages.length,
      });
    }
    if (stages.length > 1) {
      controls.push({
        id: "perf.dpiStage",
        label: "Active stage",
        description: "On-device sensitivity stages; pick the active one.",
        kind: "choice",
        options: stages.map((_, i) => ({ value: i, label: `Stage ${i + 1}` })),
        current: status.activeDpiStage ?? null,
      });
    }
    stages.forEach((dpi, i) => {
      const name = `Stage ${i + 1}`;
      if (!support.value) {
        controls.push({ id: `perf.info.stage${i}`, label: name, kind: "info", current: `${dpi} DPI` });
        return;
      }
      controls.push(slider(`perf.stage.x.${i}`, stagesY ? `${name} · X` : name, dpi));
      if (stagesY && stagesY[i] != null) controls.push(slider(`perf.stage.y.${i}`, `${name} · Y`, stagesY[i]));
      const colour = status.dpiStageColors?.[i];
      if (support.color && typeof colour === "string") {
        controls.push({
          id: `perf.stageColor.${i}`,
          label: `${name} colour`,
          kind: "choice",
          options: COLOURS.map(([value, label]) => ({ value, label })),
          current: colour.toLowerCase(),
        });
      }
    });
    // A lone stage nothing can change is only the DPI already shown above.
    if (controls.some((c) => c.kind !== "info") || stages.length > 1) out.push({ title: "DPI stages", controls });
  }

  if (support.cpi && Array.isArray(status.eggCpiStages)) {
    const levels = status.eggCpiStages.slice(0, status.eggCpiLevels ?? status.eggCpiStages.length);
    out.push({
      title: "CPI levels",
      controls: levels.flatMap((level: { x: number; y: number }, i: number): Control[] => [
        slider(`perf.cpi.x.${i}`, `Level ${i + 1} · X`, level.x),
        slider(`perf.cpi.y.${i}`, `Level ${i + 1} · Y`, level.y),
      ]),
    });
  }
  return out;
}

export const isStageControl = (id: string) => /^perf\.(stage|stageColor|stageCount|cpi)(\.|$)/.test(id);

/** Writes one stage control and updates `status` to match. */
export async function writeStage(info: HidInterfaceInfo, status: any, id: string, value: unknown): Promise<unknown> {
  const support: StageSupport = status.stageSupport ?? NO_STAGE_SUPPORT;
  const limits = limitsOf(status, status.dpiLimits ?? { min: 50, max: 30000, step: 50 });
  const options: number[] | undefined = status.dpiOptions;
  const dpi = () => options?.length
    ? snapDpi(options, Number(value))
    : Math.min(limits.max, Math.max(limits.min, Math.round(Number(value) / limits.step) * limits.step));
  const [, kind, ...rest] = id.split(".");
  const index = Number(rest[rest.length - 1] ?? 0);

  if (kind === "stageCount") {
    const count = Number(value);
    await callClientMethod(info, "setDpiStageCount", count);
    const grow = <T>(list: T[]): T[] =>
      Array.from({ length: count }, (_, i) => list[i] ?? list[list.length - 1]!);
    for (const field of ["dpiStages", "dpiStagesY", "dpiStageColors"]) {
      if (Array.isArray(status[field])) status[field] = grow(status[field]);
    }
    if (status.activeDpiStage >= count) status.activeDpiStage = count - 1;
    return;
  }
  if (kind === "stageColor") {
    await callClientMethod(info, "setDpiStageColor", index, String(value));
    status.dpiStageColors[index] = String(value);
    return;
  }
  if (kind === "cpi") {
    const level = { ...status.eggCpiStages[index], [rest[0]!]: dpi() };
    await callClientMethod(info, "setCpiStage", index, level.x, level.y);
    status.eggCpiStages[index] = level;
    return level[rest[0]!];
  }
  const axis = rest[0] as "x" | "y" | "both";
  const next = dpi();
  const hasY = Boolean(support.axes) && numbers(status.dpiStagesY);
  if (!hasY) {
    if (axis === "y") return next;
    await callClientMethod(info, "setDpiStageValue", index, next);
  } else if (axis === "both") {
    if (support.axes === "setDpiStageAxis") {
      await callClientMethod(info, "setDpiStageAxis", index, next, "x");
      await callClientMethod(info, "setDpiStageAxis", index, next, "y");
    } else {
      await callClientMethod(info, support.axes!, index, next, next);
    }
    status.dpiStagesY[index] = next;
  } else if (support.axes === "setDpiStageAxis") {
    await callClientMethod(info, "setDpiStageAxis", index, next, axis);
  } else {
    // These take both: the axis not being changed keeps its value.
    const x = axis === "x" ? next : status.dpiStages[index];
    const y = axis === "y" ? next : status.dpiStagesY[index];
    await callClientMethod(info, support.axes!, index, x, y);
  }
  if (axis !== "y") status.dpiStages[index] = next;
  else if (hasY) status.dpiStagesY[index] = next;
  return next;
}
