// Controls for the driver settings that only a brand or two have. Each one is
// offered only when the driver that answered has the setter, and (where the
// mouse reports it) the current value.
//
// Ids start `x.` (or `perf.x.` for the Performance tab, which a running game
// profile locks). Settings a mouse cannot report show what was last set from
// this app, and nothing until then.

import { isMoreControl, moreControls, writeMore } from "./more-controls";
import { ATK_R1_BUTTONS, ATK_R1_BUTTON_ACTIONS } from "@openmouse/protocol/atk";
import { EGG_CPI_DOWNSHIFT_OPTIONS, EGG_SMOOTHING_TUNING_OPTIONS } from "@openmouse/protocol/endgame-gear-op1";
import { RAZER_TOGGLE_CONTROL_INFO } from "@openmouse/protocol/razer";
import { callClientMethod } from "./generic-write";
import { napeSections, writeNape } from "./nape-controls";
import { steelseriesControls, writeSteelseries } from "./steelseries-controls";
import type { Control, Section } from "./controls";
import type { HidInterfaceInfo } from "./native-hid/tauri-hid-device";

export type Extras = { performance: Section[]; buttons: Section[]; advanced: Section[] };

type Value = string | number | boolean;
const choices = (values: readonly Value[], label: (v: any) => string = String) =>
  values.map((v) => ({ value: v as any, label: label(v) }));
const range = (from: number, to: number, step = 1) =>
  Array.from({ length: Math.floor((to - from) / step) + 1 }, (_, i) => from + i * step);

export const SWATCHES: [string, string][] = [
  ["#ff0000", "Red"], ["#ff8000", "Orange"], ["#ffff00", "Yellow"], ["#00ff00", "Green"],
  ["#00ffff", "Cyan"], ["#0000ff", "Blue"], ["#8000ff", "Purple"], ["#ffffff", "White"],
];
export const rgbOf = (hex: string) => ({
  r: parseInt(hex.slice(1, 3), 16), g: parseInt(hex.slice(3, 5), 16), b: parseInt(hex.slice(5, 7), 16),
});

/** The height a lift-off code stands for. */
function millimetres(scale: any, code: number): number {
  const listed = scale.millimetresByCode?.[code - scale.min];
  if (listed != null) return listed;
  const share = scale.max === scale.min ? 0 : (code - scale.min) / (scale.max - scale.min);
  return scale.minMillimetres + share * (scale.maxMillimetres - scale.minMillimetres);
}

interface Spec {
  id: string;
  method: string;
  tab: keyof Extras;
  section: string;
  /** The control, or null when this mouse has nothing to show. */
  control: (s: any, written: any) => Omit<Control, "id"> | null;
  /** Sends the value and updates the status to match. */
  write: (info: HidInterfaceInfo, s: any, value: any) => Promise<unknown>;
}

/** A switch bound to one boolean the status reports. */
function toggle(id: string, method: string, tab: keyof Extras, section: string, field: string, label: string, description?: string): Spec {
  return {
    id, method, tab, section,
    control: (s) => (typeof s[field] === "boolean" ? { label, description, kind: "toggle", current: s[field] } as any : null),
    write: async (info, s, value) => {
      await callClientMethod(info, method, Boolean(value));
      s[field] = Boolean(value);
    },
  };
}

const SPECS: Spec[] = [
  {
    // Continuous lift-off height (Finalmouse, Hitscan, ATK, Keychron, Lamzu).
    id: "perf.x.liftScale", method: "setLiftOffScale", tab: "performance", section: "Lift-off height",
    control: (s) => {
      const scale = s.liftOffScale;
      // Starlight X has its own control for the same height.
      if (!scale || s.finalmousePawLodMm != null) return null;
      return {
        label: "Height", description: "How far you can lift the mouse before tracking stops.", kind: "stepped",
        options: choices(range(scale.min, scale.max), (c) => `${millimetres(scale, c).toFixed(1)} mm`),
        current: scale.value,
      } as any;
    },
    write: async (info, s, value) => {
      await callClientMethod(info, "setLiftOffScale", Number(value));
      s.liftOffScale = { ...s.liftOffScale, value: Number(value), millimetres: millimetres(s.liftOffScale, Number(value)) };
    },
  },
  {
    id: "perf.x.sensorMode", method: "setSensorMode", tab: "performance", section: "Sensor mode",
    control: (s) => (s.sensorMode != null && s.sensorModeEditable !== false
      ? { label: "Sensor mode", description: "Trades battery life against tracking performance.", kind: "choice", options: choices(["Eco", "High", "Ultra"]), current: s.sensorMode } as any
      : null),
    write: async (info, s, value) => { await callClientMethod(info, "setSensorMode", value); s.sensorMode = value; },
  },
  ...(["liftOff", "landing"] as const).map((part): Spec => ({
    id: `perf.x.razer.${part}`, method: "setLiftOff", tab: "performance", section: "Asymmetric lift-off",
    control: (s) => {
      const a = s.asymmetricLiftOff;
      if (!a) return null;
      const bounds = part === "liftOff" ? a.liftOffRange : a.landingRange;
      return {
        label: part === "liftOff" ? "Lift-off level" : "Landing level",
        description: part === "liftOff" ? "Height at which tracking stops." : "Height at which it resumes; never above the lift-off level.",
        kind: "number", min: bounds.min, max: bounds.max, step: 1, current: a[part],
      } as any;
    },
    write: async (info, s, value) => {
      const next = { ...s.asymmetricLiftOff, [part]: Number(value) };
      next.landing = Math.min(next.landing, next.liftOff);
      await callClientMethod(info, "setLiftOff", next.liftOff, next.landing);
      s.asymmetricLiftOff = { ...next, enabled: true };
    },
  })),

  // ── Logitech Options / Options+ ─────────────────────────────────────────
  {
    id: "perf.x.lg.pointerSpeed", method: "setPointerSpeed", tab: "performance", section: "Pointer speed",
    control: (s) => (typeof s.logitechPointerSpeed === "number"
      ? {
        label: "Pointer speed",
        description: "Sensitivity scaling on Logitech mice without adjustable DPI (256 is 100%).",
        kind: "number", min: 46, max: 511, step: 1, current: s.logitechPointerSpeed,
      } as any
      : null),
    write: async (info, s, value) => {
      const speed = Math.round(Number(value));
      await callClientMethod(info, "setPointerSpeed", speed);
      s.logitechPointerSpeed = speed;
    },
  },

  // ── Razer HyperScroll wheel ─────────────────────────────────────────────
  {
    id: "x.razer.scrollMode", method: "setScrollMode", tab: "buttons", section: "Scroll wheel",
    control: (s) => (typeof s.razerScrollMode === "string"
      ? {
        label: "HyperScroll mode",
        description: "Switch between notched tactile scrolling and free-spinning.",
        kind: "choice",
        options: [
          { value: "tactile", label: "Tactile" },
          { value: "freespin", label: "Free-spin" },
          { value: "precisionTactile", label: "Precision tactile" },
        ],
        current: s.razerScrollMode,
      } as any
      : null),
    write: async (info, s, value) => {
      const mode = String(value);
      await callClientMethod(info, "setScrollMode", mode);
      s.razerScrollMode = mode;
    },
  },
  toggle("x.razer.scrollAccel", "setScrollAcceleration", "buttons", "Scroll wheel", "razerScrollAcceleration", "Scroll acceleration", "Increases scroll speed when you flick the wheel quickly."),
  toggle("x.razer.scrollSmartReel", "setScrollSmartReel", "buttons", "Scroll wheel", "razerScrollSmartReel", "Smart-Reel", "Automatically switches to free-spin when scrolling fast."),

  // ── Endgame Gear ────────────────────────────────────────────────────────
  {
    id: "perf.x.egg.lod", method: "setEggLodIndex", tab: "performance", section: "Endgame Gear sensor",
    control: (s) => (Array.isArray(s.eggLodOptions) && s.eggLodIndex != null
      ? { label: "Lift-off distance", kind: "choice", options: s.eggLodOptions.map((label: string, value: number) => ({ value, label })), current: s.eggLodIndex } as any
      : null),
    write: async (info, s, value) => { await callClientMethod(info, "setEggLodIndex", Number(value)); s.eggLodIndex = Number(value); },
  },
  {
    id: "perf.x.egg.angle", method: "setSensorAngleTuning", tab: "performance", section: "Endgame Gear sensor",
    control: (s) => (typeof s.eggAngleTuning === "number"
      ? { label: "Angle tuning", description: "Rotates the sensor to correct for how you hold the mouse. 0 is off.", kind: "number", min: -127, max: 127, step: 1, current: s.eggAngleTuning } as any
      : null),
    write: async (info, s, value) => {
      await callClientMethod(info, "setSensorAngleTuning", Math.round(Number(value)));
      s.eggAngleTuning = Math.round(Number(value));
    },
  },
  toggle("perf.x.egg.maxFps", "setForceMaxSensorFps", "performance", "Endgame Gear sensor", "eggForceMaxFps", "Force maximum sensor frame rate"),
  {
    id: "perf.x.egg.cpiDownshift", method: "setCpiDownshift", tab: "performance", section: "Endgame Gear sensor",
    control: (s) => (typeof s.eggCpiDownshift === "string"
      ? { label: "CPI downshift tuning", kind: "choice", options: choices(EGG_CPI_DOWNSHIFT_OPTIONS), current: s.eggCpiDownshift } as any
      : null),
    write: async (info, s, value) => {
      const mode = String(value);
      await callClientMethod(info, "setCpiDownshift", mode);
      s.eggCpiDownshift = mode;
    },
  },
  {
    id: "perf.x.egg.smoothingTuning", method: "setSmoothingTuning", tab: "performance", section: "Endgame Gear sensor",
    control: (s) => (typeof s.eggSmoothingTuning === "string"
      ? { label: "Smoothing tuning", kind: "choice", options: choices(EGG_SMOOTHING_TUNING_OPTIONS), current: s.eggSmoothingTuning } as any
      : null),
    write: async (info, s, value) => {
      const mode = String(value);
      await callClientMethod(info, "setSmoothingTuning", mode);
      s.eggSmoothingTuning = mode;
    },
  },
  toggle("x.egg.ledLiftOff", "setLedLiftOffDisabled", "advanced", "Endgame Gear", "eggLedLiftOffDisabled", "Turn the light off when lifted"),
  toggle("x.egg.leftHanded", "setLeftHanded", "buttons", "Handedness", "eggLeftHanded", "Left-handed", "Swaps the primary buttons."),
  toggle("x.ot.slamClick", "setSlamClickFilter", "advanced", "Endgame Gear", "otSlamClickFilter", "Slam-click filter"),
  toggle("perf.x.ot.responsive", "setMotionSyncResponsive", "performance", "Motion sync tuning", "otMotionSyncResponsive", "Responsive motion sync"),
  toggle("perf.x.ot.smooth", "setMotionSyncSmooth", "performance", "Motion sync tuning", "otMotionSyncSmooth", "Smooth motion sync"),

  // ── Sensor (shared) ─────────────────────────────────────────────────────
  toggle("perf.x.hit.separate", "setSeparateDpiAxes", "performance", "Sensor", "supportsSeparateDpiAxes", "Separate X and Y DPI"),

  // ── Hitscan ─────────────────────────────────────────────────────────────
  toggle("perf.x.hit.competitive", "setTrackingMode", "performance", "Hitscan sensor", "hitscanCompetitiveMode", "Competitive mode"),
  toggle("x.hit.scroll", "setScrollHighPerformance", "advanced", "Hitscan", "hitscanTournamentScroll", "High-performance scroll wheel"),
  ...(["left", "right"] as const).map((side): Spec => ({
    id: `x.hit.spdt.${side}`, method: "setSpdt", tab: "advanced", section: "Hitscan switches",
    control: (s) => (s.hitscanSpdt
      ? { label: `SPDT on the ${side} button`, kind: "toggle", current: s.hitscanSpdt[side] } as any
      : null),
    write: async (info, s, value) => {
      const next = { ...s.hitscanSpdt, [side]: Boolean(value) };
      await callClientMethod(info, "setSpdt", next.left, next.right);
      s.hitscanSpdt = next;
    },
  })),
  ...([["beforePress", "Before a press"], ["afterPress", "After a press"], ["beforeRelease", "Before a release"], ["afterRelease", "After a release"]] as const)
    .map(([field, label]): Spec => ({
      id: `x.hit.time.${field}`, method: "setClickTimings", tab: "advanced", section: "Click timings (ms)",
      control: (s) => (s.hitscanClickTimings
        ? { label, kind: "number", min: 0, max: 30, step: 1, unit: "ms", current: s.hitscanClickTimings[field] } as any
        : null),
      write: async (info, s, value) => {
        const next = { ...s.hitscanClickTimings, [field]: Number(value) };
        await callClientMethod(info, "setClickTimings", next);
        s.hitscanClickTimings = next;
      },
    })),

  // ── WALLHACK ────────────────────────────────────────────────────────────
  toggle("x.wall.speed", "setDynamicSensitivitySpeedReporting", "advanced", "Acceleration curve", "dynamicSensitivitySpeedReporting", "Report speed"),
  ...range(0, 4).flatMap((i) => (["speed", "gain"] as const).map((field): Spec => ({
    id: `x.wall.curve.${i}.${field}`, method: "setCustomCurve", tab: "advanced", section: "Acceleration curve",
    control: (s) => {
      const point = s.dynamicSensitivityCurves?.custom?.[i];
      if (!point || s.dynamicSensitivityMode !== "custom") return null;
      return {
        label: `Point ${i + 1} ${field}`, kind: "number", current: point[field],
        ...(field === "speed" ? { min: 0, max: 280, step: 1 } : { min: 0.1, max: 6, step: 0.01, decimals: 2 }),
      } as any;
    },
    write: async (info, s, value) => {
      const points = s.dynamicSensitivityCurves.custom.map((p: any) => ({ ...p }));
      points[i][field] = field === "gain" ? Math.round(Number(value) * 100) / 100 : Math.round(Number(value));
      if (points.some((p: any, n: number) => n > 0 && p.speed <= points[n - 1].speed)) {
        throw new Error("Each point's speed must be higher than the one before it.");
      }
      await callClientMethod(info, "setCustomCurve", points);
      s.dynamicSensitivityCurves.custom = points;
    },
  }))),

  // ── Pulsar, Redragon, Attack Shark ──────────────────────────────────────
  ...([1, 2] as const).map((n): Spec => ({
    id: `x.pulsar.remoteLed.${n}`, method: "setRemoteLedMode", tab: "advanced", section: "Receiver lights",
    control: (s) => (s[`remoteLedMode${n}`] != null
      ? { label: `Light ${n} mode`, kind: "choice", options: choices(range(0, 4), (m) => `Mode ${m}`), current: s[`remoteLedMode${n}`] } as any
      : null),
    write: async (info, s, value) => {
      await callClientMethod(info, "setRemoteLedMode", n - 1, Number(value));
      s[`remoteLedMode${n}`] = Number(value);
    },
  })),
  ...([["dpiLedBrightness", "DPI light brightness", 255], ["dpiLedSpeed", "DPI light speed", 20]] as const)
    .map(([field, label, max]): Spec => ({
      id: `x.pulsar.${field}`, method: "setDpiLed", tab: "advanced", section: "DPI light",
      control: (s) => (s[field] != null ? { label, kind: "number", min: 0, max, step: 1, current: s[field] } as any : null),
      write: async (info, s, value) => {
        const next = { dpiLedMode: s.dpiLedMode ?? 0, dpiLedBrightness: s.dpiLedBrightness ?? 0, dpiLedSpeed: s.dpiLedSpeed ?? 0, [field]: Number(value) };
        await callClientMethod(info, "setDpiLed", next.dpiLedMode, next.dpiLedBrightness, next.dpiLedSpeed);
        Object.assign(s, next);
      },
    })),
  {
    id: "x.shark.deepSleep", method: "setDeepSleepTimeout", tab: "advanced", section: "Power",
    control: (_s, written) => ({
      label: "Deep sleep", description: "Idle time before the mouse powers right down. Shows the last value set here.", kind: "choice",
      options: choices([5, 10, 15, 30, 60], (m) => `${m} min`), current: written["x.shark.deepSleep"] ?? null,
    }) as any,
    write: (info, _s, value) => callClientMethod(info, "setDeepSleepTimeout", Number(value)),
  },

  // ── Finalmouse Starlight X ──────────────────────────────────────────────
  ...range(0, 7).map((i): Spec => ({
    id: `x.fm.profile.${i}`, method: "setProfileEnabled", tab: "advanced", section: "Profiles in use",
    control: (s) => {
      const mask = s.finalmouseProfileEnabledMask;
      if (!s.finalmouseIsSlx || mask == null || i >= (s.finalmouseProfileCount ?? 0)) return null;
      // The running profile cannot be switched off.
      if (i === s.finalmouseProfileActive) return null;
      return { label: s.finalmouseProfileNames?.[i] || `Profile ${i + 1}`, kind: "toggle", current: Boolean((mask >> i) & 1) } as any;
    },
    write: async (info, s, value) => {
      await callClientMethod(info, "setProfileEnabled", i, Boolean(value));
      const mask = s.finalmouseProfileEnabledMask;
      s.finalmouseProfileEnabledMask = value ? mask | (1 << i) : mask & ~(1 << i);
    },
  })),
  ...(["L", "R"] as const).map((side): Spec => ({
    id: `x.fm.msp.${side}`, method: "setTmrMsp", tab: "advanced", section: "Starlight X calibration",
    control: (s) => (s.finalmouseIsSlx && s.finalmouseTmrMspL != null && s.finalmouseTmrMspR != null
      ? {
        label: `${side === "L" ? "Left" : "Right"} reference point`, description: "The most sensitive point, in µm.",
        kind: "number", min: 0, max: 2000, step: 5, unit: "µm", current: s[`finalmouseTmrMsp${side}`],
      } as any
      : null),
    write: async (info, s, value) => {
      const next = { L: s.finalmouseTmrMspL, R: s.finalmouseTmrMspR, [side]: Math.round(Number(value)) };
      await callClientMethod(info, "setTmrMsp", next.L, next.R);
      s.finalmouseTmrMspL = next.L;
      s.finalmouseTmrMspR = next.R;
    },
  })),
  {
    id: "x.fm.brightness", method: "setLedBrightness", tab: "advanced", section: "Starlight X light",
    control: (s, written) => (s.finalmouseIsSlx
      ? { label: "Brightness", description: "Shows the last value set here.", kind: "choice", options: choices([0, 64, 128, 192, 255], (v) => `${Math.round(v / 2.55)}%`), current: written["x.fm.brightness"] ?? null } as any
      : null),
    write: (info, _s, value) => callClientMethod(info, "setLedBrightness", Number(value)),
  },
  {
    id: "x.fm.indicator", method: "setIndicatorColor", tab: "advanced", section: "Starlight X light",
    control: (s, written) => (s.finalmouseIsSlx
      ? { label: "Indicator colour", description: "Shows the last value set here.", kind: "choice", options: SWATCHES.map(([value, label]) => ({ value, label })), current: written["x.fm.indicator"] ?? null } as any
      : null),
    write: (info, _s, value) => {
      const { r, g, b } = rgbOf(String(value));
      return callClientMethod(info, "setIndicatorColor", r, g, b);
    },
  },

  // ── Factory and button resets ───────────────────────────────────────────
  ...([
    ["factoryReset", "Reset all settings"], ["resetFirmware", "Reset all settings"], ["resetDevice", "Reset all settings"],
    ["resetButtonMappings", "Reset button assignments"], ["resetButtonMap", "Reset button assignments"],
  ] as const).map(([method, label]): Spec => ({
    id: `x.reset.${method}`, method, tab: "advanced", section: "Reset",
    control: () => ({ label, kind: "choice", options: [{ value: "reset", label: "Reset" }], current: null }) as any,
    write: (info) => callClientMethod(info, method),
  })),

  // ── VAXEE ───────────────────────────────────────────────────────────────
  {
    id: "perf.x.vaxee.trajectory", method: "setTrackingTrajectory", tab: "performance", section: "VAXEE sensor",
    control: (s) => (typeof s.trackingTrajectory === "string"
      ? { label: "Tracking trajectory", description: "Smooth for fluid movement, Stable for steadier lines.", kind: "choice", options: choices(["Smooth", "Stable"]), current: s.trackingTrajectory } as any
      : null),
    write: async (info, s, value) => {
      const next = String(value);
      await callClientMethod(info, "setTrackingTrajectory", next);
      s.trackingTrajectory = next;
    },
  },

  // ── Pulsar eS ───────────────────────────────────────────────────────────
  {
    id: "perf.x.pulsarEs.angleTune", method: "setAngleTune", tab: "performance", section: "Pulsar eS",
    control: (s) => (typeof s.angleTuning === "number"
      ? { label: "Angle tune", description: "Rotates the sensor to match your grip angle. 0 is off.", kind: "number", min: -30, max: 30, step: 1, unit: "°", current: s.angleTuning } as any
      : null),
    write: async (info, s, value) => {
      const deg = Math.round(Number(value));
      await callClientMethod(info, "setAngleTune", deg);
      s.angleTuning = deg;
    },
  },
  {
    id: "x.pulsarEs.mouseLed", method: "setMouseLed", tab: "advanced", section: "Pulsar eS",
    control: (_s, written) => ({ label: "Mouse LED", description: "Enables or disables the indicator LED on the mouse.", kind: "toggle", current: Boolean(written["x.pulsarEs.mouseLed"] ?? true) } as any),
    write: async (info, _s, value) => { await callClientMethod(info, "setMouseLed", Boolean(value), 10); },
  },
  {
    id: "x.pulsarEs.donglePair", method: "triggerDonglePairing", tab: "advanced", section: "Dongle",
    control: () => ({ label: "Pair dongle", description: "Starts wireless receiver pairing mode.", kind: "choice", options: [{ value: "pair", label: "Start pairing" }], current: null } as any),
    write: async (info) => { await callClientMethod(info, "triggerDonglePairing"); },
  },
  {
    id: "x.pulsarEs.factoryReset", method: "resetFactoryDefault", tab: "advanced", section: "Reset",
    control: () => ({ label: "Factory reset", description: "Restores the mouse to factory defaults.", kind: "choice", options: [{ value: "reset", label: "Reset mouse" }], current: null } as any),
    write: async (info) => { await callClientMethod(info, "resetFactoryDefault"); },
  },

  // ── Pulsar Pro remote LEDs ──────────────────────────────────────────────
  ...([0, 1] as const).map((ch): Spec => ({
    id: `x.pulsarPro.remoteLed${ch + 1}`, method: "setRemoteLedMode", tab: "advanced", section: "Pulsar Pro",
    control: (s) => {
      const field = ch === 0 ? "remoteLedMode1" : "remoteLedMode2";
      return typeof s[field] === "number"
        ? {
          label: `Remote LED ${ch + 1}`,
          kind: "choice",
          options: [0, 1, 2, 3, 4].map((v) => ({ value: v, label: v === 0 ? "Off" : `Mode ${v}` })),
          current: s[field],
        } as any
        : null;
    },
    write: async (info, s, value) => {
      const mode = Number(value);
      await callClientMethod(info, "setRemoteLedMode", ch, mode);
      s[ch === 0 ? "remoteLedMode1" : "remoteLedMode2"] = mode;
    },
  })),

  // ── Bloody ──────────────────────────────────────────────────────────────
  {
    id: "x.bloody.backlight", method: "setBacklight", tab: "advanced", section: "Bloody",
    control: (_s, written) => ({
      label: "Backlight brightness",
      description: "Write-only backlight level on Bloody mice.",
      kind: "choice",
      options: [{ value: 0, label: "Off" }, { value: 1, label: "Low" }, { value: 2, label: "Medium" }, { value: 3, label: "High" }],
      current: written["x.bloody.backlight"] ?? null,
    } as any),
    write: async (info, _s, value) => { await callClientMethod(info, "setBacklight", Number(value)); },
  },

  // ── ASUS ROG ────────────────────────────────────────────────────────────
  {
    id: "x.asus.calibrateSurface", method: "calibrateSurface", tab: "performance", section: "ASUS ROG sensor",
    control: (s) => (s.brand === "ASUS"
      ? { label: "Surface calibration", description: "Calibrates the sensor to your mousepad.", kind: "choice", options: [{ value: "run", label: "Calibrate" }], current: null } as any
      : null),
    write: async (info) => { await callClientMethod(info, "calibrateSurface"); },
  },
  {
    id: "x.asus.lightingSync", method: "setLightingSync", tab: "advanced", section: "ASUS ROG",
    control: (s, written) => (s.brand === "ASUS"
      ? { label: "Lighting sync", description: "Synchronizes lighting zones across the mouse.", kind: "toggle", current: Boolean(written["x.asus.lightingSync"] ?? false) } as any
      : null),
    write: async (info, _s, value) => { await callClientMethod(info, "setLightingSync", Boolean(value)); },
  },

  // ── WLmouse extras ──────────────────────────────────────────────────────
  {
    id: "x.wl.dynamicDpiPreview", method: "setDynamicDpiPreview", tab: "performance", section: "WLmouse",
    control: (s, written) => (s.wlmouse
      ? { label: "Dynamic DPI preview", description: "Live preview while testing dynamic DPI.", kind: "toggle", current: Boolean(written["x.wl.dynamicDpiPreview"] ?? false) } as any
      : null),
    write: async (info, _s, value) => { await callClientMethod(info, "setDynamicDpiPreview", Boolean(value)); },
  },
  {
    id: "x.wl.resetProfile", method: "resetProfile", tab: "advanced", section: "Reset",
    control: (s) => (s.wlmouse
      ? { label: "Reset current profile", description: "Restores the active onboard profile to factory defaults.", kind: "choice", options: [{ value: "reset", label: "Reset profile" }], current: null } as any
      : null),
    write: async (info) => { await callClientMethod(info, "resetProfile"); },
  },

  // ── Wallhack ────────────────────────────────────────────────────────────
  {
    id: "x.wall.clearPairing", method: "clearPairing", tab: "advanced", section: "Dongle",
    control: () => ({ label: "Clear receiver pairing", description: "Removes the stored wireless pairing.", kind: "choice", options: [{ value: "clear", label: "Clear pairing" }], current: null } as any),
    write: async (info) => { await callClientMethod(info, "clearPairing"); },
  },

  // ── Magnetic switch calibration (G-Wolves / Lamzu) ──────────────────────
  {
    id: "x.mag.calibrate", method: "calibrateMagneticButtons", tab: "buttons", section: "Magnetic switches",
    control: () => ({ label: "Calibrate magnetic switches", description: "Runs the hardware travel calibration routine.", kind: "choice", options: [{ value: "run", label: "Calibrate" }], current: null } as any),
    write: async (info) => { await callClientMethod(info, "calibrateMagneticButtons", () => {}); },
  },

  // ── Glorious (classic) ──────────────────────────────────────────────────
  ...(["effect", "colour"] as const).map((part): Spec => ({
    id: `x.glorious.${part}`, method: "setRgb", tab: "advanced", section: "Lighting",
    control: (_s, written) => ({
      label: part === "effect" ? "Effect" : "Colour", description: "Shows the last value set here.", kind: "choice",
      options: part === "effect"
        ? [["glorious", "Glorious"], ["off", "Off"], ["cycle", "Cycle"], ["pulse", "Pulse"], ["solid", "Solid colour"], ["pulseOne", "Pulse (solid)"], ["tail", "Tail"], ["rave", "Rave"], ["wave", "Wave"]].map(([value, label]) => ({ value, label }))
        : SWATCHES.map(([value, label]) => ({ value, label })),
      current: written[`x.glorious.${part}`] ?? null,
    }) as any,
    // Effect and colour travel together; the other keeps its last value.
    write: (info, s, value) => callClientMethod(info, "setRgb", {
      effect: part === "effect" ? value : s.written?.["x.glorious.effect"] ?? "solid",
      colors: [part === "colour" ? value : s.written?.["x.glorious.colour"] ?? "#ff0000"],
      rate: 50,
    }),
  })),
];

/** Razer's scroll and sensitivity-button toggles. */
function razerToggles(s: any, has: (m: string) => boolean): Section[] {
  if (!has("setToggleControl") || !s.razerButtonMappings) return [];
  const controls = Object.entries(RAZER_TOGGLE_CONTROL_INFO as Record<string, { label: string; enabledLabel: string }>)
    .filter(([control]) => s.razerButtonMappings[control] != null)
    .map(([control, info]): Control => ({
      id: `x.razerToggle.${control}`, label: info.label, kind: "choice",
      options: choices([...new Set([info.enabledLabel, "Disabled"])]),
      current: s.razerButtonMappings[control],
    }));
  return controls.length ? [{ title: "Razer - Scroll & toggles", controls }] : [];
}

/** ASUS ROG button remapping (write-only Gear Link 51 21). */
function asusButtonSections(s: any, has: (m: string) => boolean, written: Record<string, unknown>): Section[] {
  if (!has("setButtonBinding") || !s.asusButtons || !Array.isArray(s.asusButtons.buttons)) return [];
  const fixed = new Set<string>(s.asusButtons.fixedButtons ?? []);
  const options = [
    ...(s.asusButtons.mouseActions ?? []).map((a: string) => ({ value: `mouse:${a}`, label: a })),
    ...(s.asusButtons.multimediaActions ?? []).map((a: string) => ({ value: `multimedia:${a}`, label: `Media: ${a}` })),
    { value: "disabled", label: "Disabled" },
  ];
  const controls: Control[] = s.asusButtons.buttons.map((btn: string): Control =>
    fixed.has(btn)
      ? { id: `x.asusBtn.fixed.${btn}`, label: btn, description: "Primary click stays locked.", kind: "info", current: "Left click" }
      : { id: `x.asusBtn.${btn}`, label: btn, description: "Write-only: shows the last binding set from OpenMouse.", kind: "choice", options, current: (written[`x.asusBtn.${btn}`] as any) ?? null },
  );
  if (has("resetButtonBindings")) {
    controls.push({ id: "x.asusBtn.reset", label: "Reset button bindings", kind: "choice", options: [{ value: "reset", label: "Reset all" }], current: null });
  }
  return controls.length ? [{ title: "ASUS ROG - Buttons", controls }] : [];
}

/** SteelSeries Rival 650 verified button remapping. */
const RIVAL650_BUTTON_OPTIONS = [
  { value: "mouse:1", label: "Left Click" },
  { value: "mouse:2", label: "Right Click" },
  { value: "mouse:3", label: "Middle Click" },
  { value: "mouse:4", label: "Back (Button 4)" },
  { value: "mouse:5", label: "Forward (Button 5)" },
  { value: "dpiSwitch", label: "DPI Switch" },
  { value: "multimedia:233", label: "Volume Up" },
  { value: "multimedia:234", label: "Volume Down" },
  { value: "multimedia:226", label: "Mute" },
  { value: "multimedia:205", label: "Play / Pause" },
  { value: "multimedia:181", label: "Next Track" },
  { value: "multimedia:182", label: "Previous Track" },
  { value: "disabled", label: "Disabled" },
];

function encodeRival650Binding(b: any): string {
  if (!b || typeof b !== "object") return "disabled";
  if (b.type === "disabled" || b.type === "dpiSwitch") return b.type;
  if (b.type === "mouse") return `mouse:${b.button}`;
  if (b.type === "multimedia") return `multimedia:${b.code}`;
  return "custom";
}

function decodeRival650Binding(val: string): any {
  if (val === "disabled") return { type: "disabled" };
  if (val === "dpiSwitch") return { type: "dpiSwitch" };
  const [kind, n] = val.split(":");
  if (kind === "mouse") return { type: "mouse", button: Number(n) };
  if (kind === "multimedia") return { type: "multimedia", code: Number(n) };
  throw new Error(`Unsupported Rival 650 binding ${val}`);
}

function rival650Buttons(s: any, has: (m: string) => boolean): Section[] {
  if (!has("setVerifiedButtonsMapping") || !s.rival650ButtonMappings || typeof s.rival650ButtonMappings !== "object") return [];
  const controls: Control[] = Object.entries(s.rival650ButtonMappings).map(([key, binding]): Control => {
    const current = encodeRival650Binding(binding);
    const options = RIVAL650_BUTTON_OPTIONS.some((o) => o.value === current)
      ? RIVAL650_BUTTON_OPTIONS
      : [{ value: current, label: "Custom" }, ...RIVAL650_BUTTON_OPTIONS];
    return { id: `x.r650Btn.${key}`, label: key, kind: "choice", options, current };
  });
  return controls.length ? [{ title: "SteelSeries Rival 650 - Buttons", controls }] : [];
}

/** ATK R1 button remapping. */
function atkButtons(s: any, has: (m: string) => boolean): Section[] {
  if (!has("setR1ButtonAssignment") || !Array.isArray(s.atkButtonMappings)) return [];
  const options = (ATK_R1_BUTTON_ACTIONS as readonly { id: string; label: string }[]).map((a) => ({ value: a.id, label: a.label }));
  const controls = s.atkButtonMappings.map((b: any): Control => ({
    id: `x.atkButton.${b.id}`, label: `${b.name} button`, kind: "choice", options,
    current: options.find((o) => o.label === b.action)?.value ?? null,
  }));
  return [{ title: "ATK - Buttons", controls }];
}

/** Every extra control this device has. `status.methods` lists its driver's setters. */
export function extraControls(s: any): Extras {
  const methods = new Set<string>(s.methods ?? []);
  const has = (m: string) => methods.has(m);
  const written = s.written ?? {};
  const out: Extras = { performance: [], buttons: [], advanced: [] };
  const add = (tab: keyof Extras, title: string, control: Control) => {
    const section = out[tab].find((x) => x.title === title);
    if (section) section.controls.push(control);
    else out[tab].push({ title, controls: [control] });
  };
  for (const spec of SPECS) {
    if (!has(spec.method)) continue;
    const control = spec.control(s, written);
    if (control) add(spec.tab, spec.section, { ...control, id: spec.id } as Control);
  }
  out.buttons.push(...razerToggles(s, has), ...atkButtons(s, has), ...asusButtonSections(s, has, written), ...rival650Buttons(s, has));
  out.advanced.push(...steelseriesControls(s, written));
  const more = moreControls(s, written);
  out.performance.push(...more.performance);
  out.buttons.push(...more.buttons);
  out.advanced.push(...more.advanced);
  if (has("readLayerKeymap") || has("setLayer")) out.advanced.push(...napeSections(s));
  // Resets go last, away from the everyday settings.
  const reset = out.advanced.findIndex((x) => x.title === "Reset");
  if (reset >= 0) out.advanced.push(...out.advanced.splice(reset, 1));
  return out;
}

export const isExtraControl = (id: string) => /^(perf\.)?x\./.test(id);

export async function writeExtra(info: HidInterfaceInfo, s: any, id: string, value: any): Promise<void> {
  if (id === "x.wall.curve") {
    const points = (value as [number, number][]).map(([speed, gain]) => ({ speed, gain: Math.round(gain * 100) / 100 }));
    await callClientMethod(info, "setCustomCurve", points);
    s.dynamicSensitivityCurves.custom = points;
  } else if (id.startsWith("x.razerToggle.")) {
    const control = id.slice("x.razerToggle.".length);
    await callClientMethod(info, "setToggleControl", control, String(value));
    s.razerButtonMappings[control] = String(value);
  } else if (id.startsWith("x.asusBtn.fixed.")) {
    return;
  } else if (id === "x.asusBtn.reset") {
    await callClientMethod(info, "resetButtonBindings");
  } else if (id.startsWith("x.asusBtn.")) {
    const button = id.slice("x.asusBtn.".length);
    const raw = String(value);
    const action = raw === "disabled"
      ? { kind: "disabled" }
      : raw.startsWith("mouse:")
        ? { kind: "mouse", action: raw.slice("mouse:".length) }
        : { kind: "multimedia", action: raw.slice("multimedia:".length) };
    await callClientMethod(info, "setButtonBinding", button, action);
  } else if (id.startsWith("x.r650Btn.")) {
    const button = id.slice("x.r650Btn.".length);
    const raw = String(value);
    if (raw === "custom") return;
    const next = { ...(s.rival650ButtonMappings ?? {}), [button]: decodeRival650Binding(raw) };
    await callClientMethod(info, "setVerifiedButtonsMapping", next);
    s.rival650ButtonMappings = next;
  } else if (id.startsWith("x.atkButton.")) {
    const button = id.slice("x.atkButton.".length);
    const index = (ATK_R1_BUTTONS as readonly { id: string }[]).findIndex((b) => b.id === button);
    await callClientMethod(info, "setR1ButtonAssignment", index, String(value));
    const label = (ATK_R1_BUTTON_ACTIONS as readonly { id: string; label: string }[]).find((a) => a.id === value)?.label;
    for (const mapping of s.atkButtonMappings) if (mapping.id === button) mapping.action = label;
  } else if (id.startsWith("x.nape.")) {
    await writeNape(info, s, id, value);
  } else if (isMoreControl(id)) {
    await writeMore(info, s, id, value);
  } else if (id.startsWith("x.ss.")) {
    await writeSteelseries(info, s, id, value);
  } else {
    const spec = SPECS.find((x) => x.id === id);
    if (!spec) throw new Error(`Unknown control ${id}`);
    await spec.write(info, s, value);
  }
  // Remembered for settings the mouse cannot report.
  if (s.written) s.written[id] = value;
}
