// SteelSeries mice cannot report most of their settings, and their drivers
// differ in argument shapes. Everything here is a command of its own, so
// sending one leaves the others alone. Each control shows what was last set
// from this app.
//
// Whole-table writes (button and wheel maps, DPI stage lists) are deliberately
// absent: without a way to read the table, one change would reset the rest.

import { callClientMethod } from "./generic-write";
import { SWATCHES, rgbOf } from "./extra-controls";
import type { Control, Section } from "./controls";
import type { HidInterfaceInfo } from "./native-hid/tauri-hid-device";

type Option = { value: any; label: string };
interface Setting {
  id: string;
  method: string;
  section: "Lighting" | "Power" | "Sensor";
  label: string;
  options: () => Option[];
  args: (value: any) => unknown[];
}

const words = (values: readonly string[]): Option[] =>
  values.map((value) => ({ value, label: value.charAt(0).toUpperCase() + value.slice(1).replaceAll("-", " ") }));
const swatches = (): Option[] => SWATCHES.map(([value, label]) => ({ value, label }));
const minutes = (values: number[]): Option[] => values.map((value) => ({ value, label: value === 0 ? "Never" : `${value} min` }));
const seconds = (values: number[]): Option[] =>
  values.map((value) => ({ value, label: value === 0 ? "Never" : value < 60 ? `${value} s` : `${value / 60} min` }));
const percent = (values: number[]): Option[] => values.map((value) => ({ value, label: `${value}%` }));

const sleep = (least = 0): Setting => ({
  id: "sleep", method: "setSleepTimer", section: "Power", label: "Sleep after",
  options: () => minutes([least, 1, 3, 5, 10, 15, 20].filter((v, i, all) => all.indexOf(v) === i)), args: (v) => [Number(v)],
});
const dim: Setting = {
  id: "dim", method: "setDimTimer", section: "Power", label: "Dim lights after",
  options: () => seconds([0, 15, 30, 60, 300, 600, 1200]), args: (v) => [Number(v)],
};
const bootLighting = (modes: string[]): Setting => ({
  id: "boot", method: "setDefaultLighting", section: "Lighting", label: "Lighting when switched on",
  options: () => words(modes), args: (v) => [v],
});
const FOUR_MODES = ["off", "reactive", "rainbow", "reactive-rainbow"];
const reactive: Setting = {
  id: "reactive", method: "setReactiveColor", section: "Lighting", label: "Flash on click",
  options: () => [{ value: "off", label: "Off" }, ...swatches()], args: (v) => [v === "off" ? null : rgbOf(v)],
};
const brightness: Setting = {
  id: "brightness", method: "setLedBrightness", section: "Lighting", label: "Brightness",
  options: () => percent([0, 25, 50, 75, 100]), args: (v) => [Number(v)],
};
/** Zones 1–3, taking either `(zone, r, g, b)` or `(zone, colour)`. */
const zones = (shape: "numbers" | "object"): Setting[] => [1, 2, 3].map((zone) => ({
  id: `zone${zone}`, method: "setZoneColor", section: "Lighting", label: `Zone ${zone} colour`,
  options: swatches,
  args: (v) => { const c = rgbOf(v); return shape === "object" ? [zone, c] : [zone, c.r, c.g, c.b]; },
}));
const rainbow = (zonesTaken: boolean): Setting => ({
  id: "rainbow", method: "setRainbowEffect", section: "Lighting", label: "Rainbow effect",
  options: () => zonesTaken
    ? words(["all", "bottom", "middle", "top", "bottom-middle", "middle-top", "bottom-top"])
    : [{ value: "on", label: "Start" }],
  args: (v) => (zonesTaken ? [v] : []),
});
const oneColour = (method: "setColor" | "setLedColor" | "setZoneColor"): Setting => ({
  id: "colour", method, section: "Lighting", label: "Colour",
  options: swatches, args: (v) => { const c = rgbOf(v); return [c.r, c.g, c.b]; },
});
const effect = (modes: string[]): Setting => ({
  id: "effect", method: "setLightEffect", section: "Lighting", label: "Effect", options: () => words(modes), args: (v) => [v],
});
const ledPair = (): Setting[] => (["logo", "wheel"] as const).map((led) => ({
  id: `colour-${led}`, method: "setLedColor", section: "Lighting", label: `${led === "logo" ? "Logo" : "Wheel"} colour`,
  options: swatches, args: (v) => { const c = rgbOf(v); return [led, c.r, c.g, c.b]; },
}));
const preset2 = (values: number[]): Setting => ({
  id: "preset2", method: "setDpiPreset2", section: "Sensor", label: "Second DPI preset",
  options: () => values.map((value) => ({ value, label: String(value) })), args: (v) => [Number(v)],
});
const secondPreset = preset2([400, 800, 1200, 1600, 2400, 3200]);
const button6: Setting = {
  id: "button6", method: "setButton6Mode", section: "Sensor", label: "DPI button",
  options: () => [{ value: "dpi", label: "Changes DPI" }, { value: "os", label: "Sent to the computer" }], args: (v) => [v],
};

const aeroxWired = [...zones("numbers"), reactive, brightness, rainbow(true), bootLighting(FOUR_MODES)];
const aeroxWireless = [...zones("numbers"), reactive, rainbow(false), bootLighting(FOUR_MODES), sleep(), dim];

/** By driver class name. */
const DRIVERS: Record<string, Setting[]> = {
  SteelSeriesAerox3HidClient: aeroxWired,
  SteelSeriesAerox5HidClient: aeroxWired,
  SteelSeriesAerox3WirelessHidClient: [...zones("object"), reactive, bootLighting(FOUR_MODES), sleep(), dim],
  SteelSeriesAerox5WirelessHidClient: aeroxWireless,
  SteelSeriesAerox9WirelessHidClient: aeroxWireless,
  SteelSeriesPrimeMiniHidClient: [oneColour("setZoneColor")],
  SteelSeriesPrimeMiniWirelessHidClient: [oneColour("setColor"), bootLighting(["off", "rainbow"]), sleep(), dim],
  SteelSeriesPrimePlusHidClient: [
    oneColour("setColor"),
    { ...brightness, options: () => [0, 64, 128, 192, 256].map((value) => ({ value, label: `${Math.round(value / 2.56)}%` })) },
  ],
  SteelSeriesRival100HidClient: [oneColour("setLedColor"), effect(["steady", "breath"]), preset2([500, 1000, 1500, 2000, 4000]), button6],
  SteelSeriesRival110HidClient: [oneColour("setLedColor"), effect(["steady", "breath"]), secondPreset, button6],
  SteelSeriesRival300HidClient: [
    ...(["logo", "wheel"] as const).flatMap((led): Setting[] => [
      ...ledPair().filter((s) => s.id.endsWith(led)),
      {
        id: `effect-${led}`, method: "setLedEffect", section: "Lighting", label: `${led === "logo" ? "Logo" : "Wheel"} effect`,
        options: () => words(["steady", "breath"]), args: (v) => [led, v],
      },
    ]),
    secondPreset,
  ],
  SteelSeriesRival310HidClient: ledPair(),
  SteelSeriesSensei310HidClient: ledPair(),
  SteelSeriesSenseiTenHidClient: (["logo", "wheel"] as const).map((led) => ({
    id: `colour-${led}`, method: "setLedColor", section: "Lighting", label: `${led === "logo" ? "Logo" : "Wheel"} colour`,
    options: swatches, args: (v) => [led, [{ pos: 0, ...rgbOf(v) }]],
  })),
  SteelSeriesRival600HidClient: [secondPreset],
  SteelSeriesRival650HidClient: [
    { id: "liftMm", method: "setLiftOffDistanceMm", section: "Sensor", label: "Lift-off distance", options: () => [1, 2, 3, 4, 5, 6, 7, 8].map((value) => ({ value, label: `${value} mm` })), args: (v) => [Number(v)] },
    sleep(1),
  ],
  SteelSeriesSenseiRawHidClient: [
    { ...brightness, options: () => words(["off", "low", "medium", "high"]), args: (v) => [v] },
    { ...effect(["steady", "breath", "trigger"]), method: "setLedEffect" },
    // Steps of 90.
    preset2([450, 810, 1170, 1620, 2430, 3240]),
  ],
};

export function steelseriesControls(s: any, written: Record<string, unknown>): Section[] {
  const settings = DRIVERS[s.driverName] ?? [];
  const methods = new Set<string>(s.methods ?? []);
  const sections: Section[] = [];
  for (const setting of settings) {
    if (!methods.has(setting.method)) continue;
    const id = `x.ss.${setting.id}`;
    const control: Control = {
      id, label: setting.label, kind: "choice", options: setting.options(),
      description: "Shows the last value set here.", current: (written[id] as any) ?? null,
    };
    const title = `SteelSeries — ${setting.section}`;
    const section = sections.find((x) => x.title === title);
    if (section) section.controls.push(control);
    else sections.push({ title, controls: [control] });
  }
  return sections;
}

export async function writeSteelseries(info: HidInterfaceInfo, s: any, id: string, value: unknown): Promise<void> {
  const setting = (DRIVERS[s.driverName] ?? []).find((x) => `x.ss.${x.id}` === id);
  if (!setting) throw new Error(`Unknown control ${id}`);
  await callClientMethod(info, setting.method, ...setting.args(value));
}
