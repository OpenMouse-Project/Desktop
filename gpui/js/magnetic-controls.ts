// Magnetic primary buttons (Keychron, G-Wolves, Lamzu). The app draws them as
// one panel with a "both buttons" or "independent" switch, so they are handed
// over as one description rather than as separate controls.
//
// Writes are `mag.<field>.<button>`, where the button is 0 (left), 1 (right) or
// `both`.

import { callClientMethod } from "./generic-write";
import type { HidInterfaceInfo } from "./native-hid/tauri-hid-device";

type Range = { min: number; max: number };

export function magneticPanel(status: any) {
  const m = status.magneticButtons;
  if (!m || !Array.isArray(m.buttons) || m.buttons.length === 0) return null;
  const range = (r: any): Range | null => (r ? { min: r.min, max: r.max } : null);
  return {
    brand: String(status.brand ?? ""),
    buttons: m.buttons.map((b: any) => ({
      switchType: b.switchType ?? null,
      triggerPoint: b.triggerPoint ?? null,
      releasePoint: b.releasePoint ?? null,
      rapidTrigger: b.rapidTrigger ?? null,
      rapidTriggerEnabled: Boolean(b.rapidTriggerEnabled ?? (b.rapidTrigger != null && b.rapidTrigger > 0)),
    })),
    trigger: range(m.triggerPointRange),
    release: range(m.releasePointRange),
    rapid: range(m.rapidTriggerRange),
    rapidUnit: m.rapidTriggerUnit === "ms" ? "ms" : null,
    canChooseSwitch: Boolean(m.canChooseSwitchType),
    calibrationNeeded: m.calibration === "needed",
    liveDepth: Boolean(m.liveDepth),
  };
}

/** The highest rapid trigger a button allows. Keychron's shares its 12 levels with the actuation point. */
const rapidMax = (status: any, button: any, range: Range): number =>
  status.brand === "Keychron" ? Math.min(range.max, 12 - (button.triggerPoint ?? 12)) : range.max;

export async function writeMagnetic(info: HidInterfaceInfo, status: any, id: string, value: any): Promise<void> {
  const [, field, raw] = id.split(".");
  const m = status.magneticButtons;
  if (!m?.buttons?.length) throw new Error("This mouse's button settings aren't loaded yet.");
  const targets: number[] = raw === "both" ? m.buttons.map((_: unknown, i: number) => i) : [Number(raw)];
  if (targets.some((i) => !m.buttons[i])) throw new Error(`Unknown magnetic control ${id}`);

  if (field === "switch") {
    // One command carries every button's switch.
    const types = m.buttons.map((b: any, i: number) => (targets.includes(i) ? String(value) : b.switchType));
    await callClientMethod(info, "setMagneticSwitchTypes", types);
    for (const i of targets) m.buttons[i].switchType = String(value);
    return;
  }
  for (const i of targets) {
    const b = m.buttons[i];
    const side = i as 0 | 1;
    if (field === "trigger") {
      await callClientMethod(info, "setMagneticTriggerPoint", side, Math.round(Number(value)));
      b.triggerPoint = Math.round(Number(value));
    } else if (field === "release") {
      // Null means the release follows the actuation point.
      const point = value === null ? null : Math.round(Number(value));
      await callClientMethod(info, "setMagneticReleasePoint", side, point);
      b.releasePoint = point;
    } else if (field === "rtOn" || field === "rt") {
      const range: Range = m.rapidTriggerRange ?? { min: 1, max: 1 };
      const on = field === "rt" ? true : Boolean(value);
      const wanted = field === "rt" ? Math.round(Number(value)) : b.rapidTrigger ?? range.min;
      const level = Math.max(range.min, Math.min(wanted, Math.max(range.min, rapidMax(status, b, range))));
      await callClientMethod(info, "setMagneticRapidTrigger", side, on, level);
      b.rapidTriggerEnabled = on;
      b.rapidTrigger = level;
    } else {
      throw new Error(`Unknown magnetic control ${id}`);
    }
  }
}
