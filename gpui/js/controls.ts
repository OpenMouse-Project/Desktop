// What the device page's Buttons, Lighting and Advanced tabs offer for a
// connected device, and how each control writes. A transliteration of
// src/components/Device{Buttons,Lighting,Advanced}Tab.tsx: the same brand
// gating on the same MouseStatus fields, the same write functions - but as
// plain data, so the Rust side can draw any brand without knowing it.

import { gatherButtons } from "./buttons-tab";
import { magneticPanel, writeMagnetic } from "./magnetic-controls";
import { macroPanel } from "./macros";
import { extraControls, isExtraControl, writeExtra } from "./extra-controls";
import { keychronControls, writeKeychron } from "./keychron-controls";
import { isStageControl, stageSections, writeStage } from "./dpi-stages";
import { isShortcut, parseShortcut } from "./keys";
import { razerWrites } from "./razer-session";
import { RAZER_BUTTON_CONTROLS, RAZER_BUTTON_CONTROL_LABEL, RAZER_BUTTON_MAPPINGS, RAZER_HYPERSHIFT_LAYER, RAZER_LOCKED_BUTTON_CONTROL, RAZER_TOGGLE_CONTROLS, RAZER_TOGGLE_CONTROL_INFO } from "@openmouse/protocol/razer";
import { EGG_BUTTON_NAMES, EGG_BUTTON_MAPPINGS } from "@openmouse/protocol/drivers/endgame/egg-op1-hid";
import { TEEVOLUTION_PERFORMANCE_TIME_LABELS } from "@openmouse/protocol/teevolution";
import * as w from "./native-hid/write";
import { withLogitechClient } from "./native-hid/logitech-actions";
import { callClientMethod } from "./generic-write";
import { bindingFor } from "./lib/logitech-commands";
import type { HidInterfaceInfo } from "./native-hid/tauri-hid-device";
import type { DeviceCapabilities } from "./native-hid/write";

export type Option = { value: string | number | boolean; label: string };
/** Every control kind `render_control` understands; the renderer dispatches on the string. */
export type ControlKind =
  | "choice" | "stepped" | "toggle" | "number" | "info" | "shortcut"
  | "button" | "openFile" | "openImage" | "saveFile" | "text" | "color"
  | "key" | "keyboard" | "toggleKey" | "socd" | "consumer" | "action";

/**
 * One editable row. The per-kind shapes are not modelled separately: the Rust
 * side reads a string kind and the fields it needs, and narrowing this to a
 * discriminated union only produced casts at every producer without catching a
 * real mistake. What matters here is that ids, labels and every field a kind
 * reads are spelled right.
 */
export type Control = {
  id: string;
  label: string;
  description?: string;
  kind: ControlKind;
  current?: string | number | boolean | null;
  options?: Option[];
  min?: number;
  max?: number;
  step?: number;
  decimals?: number;
  unit?: string;
  zeroLabel?: string;
  disabled?: boolean;
};
export type Section = { title: string; controls: Control[] };

/** App preferences the layout depends on, pushed in by the host (`setPrefs`). */
let linkLeftRight: boolean | null = null;
export function setPrefs(prefs: { linkLeftRight?: boolean | null }) {
  linkLeftRight = typeof prefs.linkLeftRight === "boolean" ? prefs.linkLeftRight : null;
}

const opts = (values: readonly (string | number)[]): Option[] => values.map((v) => ({ value: v, label: String(v) }));

const RAZER_TOGGLE_SET = new Set<string>(RAZER_TOGGLE_CONTROLS as readonly string[]);

/** Maps driver-reported Razer key names (`razerKeyLabel`) to the capture names in `keys.ts`. */
const RAZER_TO_CAPTURE_KEY: Record<string, string> = {
  Esc: "Escape",
  Equals: "Equal",
  "[": "BracketLeft",
  "]": "BracketRight",
  "\\": "Backslash",
  ";": "Semicolon",
  "'": "Quote",
  "`": "Backquote",
  ",": "Comma",
  ".": "Period",
  "/": "Slash",
  "Caps Lock": "CapsLock",
  "Print Screen": "PrintScreen",
  "Scroll Lock": "ScrollLock",
  "Page Up": "PageUp",
  "Page Down": "PageDown",
  Right: "ArrowRight",
  Left: "ArrowLeft",
  Down: "ArrowDown",
  Up: "ArrowUp",
  "Num Lock": "NumLock",
  "0x64": "IntlBackslash",
};

function normalizeRazerKeyLabel(raw: string): string {
  const stripped = raw.replace(/^Keyboard: /, "");
  const endsWithNumpadPlus = stripped.endsWith("Numpad +");
  const body = endsWithNumpadPlus ? stripped.slice(0, -"Numpad +".length).replace(/\+$/, "") : stripped;
  const parts = body ? body.split("+") : [];
  const key = endsWithNumpadPlus ? "Numpad +" : (parts.pop() ?? "");
  const mods = parts.map((m) => (m === "Meta" ? "Win" : m));
  const normKey = RAZER_TO_CAPTURE_KEY[key] ?? key;
  return `Keyboard: ${[...mods, normKey].filter(Boolean).join("+")}`;
}

/** Common HID keyboard actions for Razer models with `setKeyboardMapping` (Naga V2 HyperSpeed, Viper Mini). */
const RAZER_KEY_OPTIONS: ReadonlyArray<{ value: string; label: string; keyLabel: string }> = [
  ...["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"].map((ch, i) => ({
    value: `key:0:${0x1e + i}`, label: `Key ${ch}`, keyLabel: ch,
  })),
  { value: "key:0:45", label: "Key -", keyLabel: "Minus" },
  { value: "key:0:46", label: "Key =", keyLabel: "Equals" },
  ...Array.from({ length: 12 }, (_, i) => ({
    value: `key:0:${0x68 + i}`, label: `Key F${13 + i}`, keyLabel: `F${13 + i}`,
  })),
  { value: "key:0:40", label: "Key Enter", keyLabel: "Enter" },
  { value: "key:0:41", label: "Key Escape", keyLabel: "Esc" },
  { value: "key:0:44", label: "Key Space", keyLabel: "Space" },
  { value: "key:0:43", label: "Key Tab", keyLabel: "Tab" },
  { value: "key:1:6", label: "Copy (Ctrl+C)", keyLabel: "Ctrl+C" },
  { value: "key:1:25", label: "Paste (Ctrl+V)", keyLabel: "Ctrl+V" },
  { value: "key:1:27", label: "Cut (Ctrl+X)", keyLabel: "Ctrl+X" },
  { value: "key:1:29", label: "Undo (Ctrl+Z)", keyLabel: "Ctrl+Z" },
];

function razerControlsList(s: any): string[] {
  if (Array.isArray(s.razerButtonControls) && s.razerButtonControls.length > 0) {
    return s.razerButtonControls;
  }
  const mappings = s.razerButtonMappings && typeof s.razerButtonMappings === "object" ? s.razerButtonMappings : {};
  const extra = Object.keys(mappings).filter(
    (k) => !RAZER_TOGGLE_SET.has(k) && !(RAZER_BUTTON_CONTROLS as readonly string[]).includes(k),
  );
  return [...(RAZER_BUTTON_CONTROLS as readonly string[]), ...extra];
}

function razerOptionsList(s: any): string[] {
  return Array.isArray(s.razerButtonOptions) && s.razerButtonOptions.length > 0
    ? s.razerButtonOptions
    : [...(RAZER_BUTTON_MAPPINGS as readonly string[])];
}

function razerChoiceFor(base: readonly string[], current: string | null, supportsKeys: boolean): { options: Option[]; current: string | null } {
  const list: Option[] = opts(base);
  if (supportsKeys) {
    for (const k of RAZER_KEY_OPTIONS) list.push({ value: k.value, label: k.label });
  }
  if (!current) return { options: list, current: null };
  if (base.includes(current)) return { options: list, current };
  if (supportsKeys) {
    const matched = RAZER_KEY_OPTIONS.find((k) => k.keyLabel === current);
    if (matched) return { options: list, current: matched.value };
  }
  const label = normalizeRazerKeyLabel(current);
  return { options: [{ value: current, label: isShortcut(label) ? label : current }, ...list], current };
}

function razerAndEgg(brand: string, s: any, deviceScope: string): Section[] {
  const out: Section[] = [];
  const isRazer = brand === "Razer" && Boolean(s.razerButtonMappings);
  const isEgg = brand === "Endgame Gear" && Boolean(s.eggButtonMappings);

  if (isRazer) {
    const controlList = razerControlsList(s);
    const baseOptions = razerOptionsList(s);
    const supportsKeys = Array.isArray(s.methods) && s.methods.includes("setKeyboardMapping");
    const labels = RAZER_BUTTON_CONTROL_LABEL as Record<string, string>;
    const written = razerWrites(deviceScope);
    const isKey = (value: string | undefined | null): value is string => {
      if (typeof value !== "string" || value.length === 0 || baseOptions.includes(value) || value.startsWith("DPI ")) return false;
      return isShortcut(normalizeRazerKeyLabel(value));
    };
    out.push({
      title: "Razer - Buttons",
      controls: controlList.map((c: string): Control => {
        const label = labels[c] ?? c;
        const rawCurrent: string | null = s.razerButtonMappings?.[c] ?? null;
        if (c === RAZER_LOCKED_BUTTON_CONTROL) {
          return {
            id: `razer.fixed.${c}`,
            label,
            description: "Primary click stays locked on the Standard layer.",
            kind: "info" as const,
            current: rawCurrent ?? label,
          };
        }
        const choice = razerChoiceFor(baseOptions, rawCurrent, supportsKeys);
        return {
          id: `razer.button.${c}`,
          label,
          description: "Choose what this button sends.",
          kind: "choice" as const,
          options: choice.options,
          current: choice.current,
        };
      }),
    });
    const editableControls = controlList.filter((c: string) => c !== RAZER_LOCKED_BUTTON_CONTROL);
    if (supportsKeys && editableControls.length > 0) {
      out.push({
        title: "Razer - Keyboard",
        controls: editableControls.map((c: string): Control => {
          const raw: string | null = s.razerButtonMappings?.[c] ?? null;
          return {
            id: `razer.key.${c}`,
            label: labels[c] ?? c,
            description: "Press this button and it sends the key you capture.",
            kind: "shortcut" as const,
            current: isKey(raw) ? normalizeRazerKeyLabel(raw) : null,
          };
        }),
      });
    }
    const hasHypershift = Boolean(
      s.razerHypershiftWritable
      || Object.keys(written).length > 0
      || (s.razerHypershiftMappings && Object.keys(s.razerHypershiftMappings).length > 0),
    );
    if (hasHypershift && editableControls.length > 0) {
      out.push({
        title: "Razer - Hypershift",
        controls: editableControls.map((c: string): Control => {
          const label = labels[c] ?? c;
          const rawCurrent: string | null = written[c] ?? s.razerHypershiftMappings?.[c] ?? null;
          const choice = razerChoiceFor(baseOptions, rawCurrent, supportsKeys);
          return {
            id: `razer.hypershift.${c}`,
            label,
            description: "Choose what this button sends while Hypershift is held.",
            kind: "choice" as const,
            options: choice.options,
            current: choice.current,
          };
        }),
      });
      if (supportsKeys && s.razerHypershiftWritable === true) {
        out.push({
          title: "Razer - Hypershift keyboard",
          controls: editableControls.map((c: string): Control => {
            const raw: string | null = written[c] ?? s.razerHypershiftMappings?.[c] ?? null;
            return {
              id: `razer.hskey.${c}`,
              label: labels[c] ?? c,
              description: "Press this button while Hypershift is held to send the key you capture.",
              kind: "shortcut" as const,
              current: isKey(raw) ? normalizeRazerKeyLabel(raw) : null,
            };
          }),
        });
      }
    }
  }
  if (isEgg) {
    out.push({
      title: "Endgame Gear - Buttons",
      controls: (EGG_BUTTON_NAMES as readonly string[]).map((name, i) => ({
        id: `egg.button.${i}`,
        label: name,
        kind: "choice" as const,
        options: opts(EGG_BUTTON_MAPPINGS as readonly string[]),
        current: s.eggButtonMappings?.[i] ?? null,
      })),
    });
    if (Array.isArray(s.eggMulticlickFilters) && s.eggMulticlickFilters.length > 0) {
      out.push({
        title: "Endgame Gear - Debounce",
        controls: (EGG_BUTTON_NAMES as readonly string[]).slice(0, s.eggMulticlickFilters.length).map((name, i) => ({
          id: `egg.debounce.${i}`,
          label: name,
          kind: "stepped" as const,
          options: [0, 1, 2, 4, 8, 12, 16].map((v) => ({ value: v, label: v === 0 ? "Off" : `${v} ms` })),
          current: s.eggMulticlickFilters?.[i] ?? 16,
        })),
      });
    }
  }
  return out;
}

/**
 * The shared remapper: a driver that reports `buttonMappings` (display label →
 * action label) with `buttonOptions` and implements `setButtonMapping(label,
 * action)`. Buttons it reports in an encoding it can't name (`fixedButtons`, e.g.
 * macros) are shown but not editable. Razer and Endgame Gear keep their own
 * sections above; they report different fields.
 */
function genericButtons(s: any): Section[] {
  if (!s.buttonMappings || typeof s.buttonMappings !== "object" || !Array.isArray(s.buttonOptions) || s.buttonOptions.length === 0) return [];
  const fixed: string[] = Array.isArray(s.fixedButtons) ? s.fixedButtons : [];
  const controls: Control[] = Object.entries(s.buttonMappings as Record<string, string>).map(([button, action]) =>
    fixed.includes(button)
      ? { id: `gen.fixed/${button}`, label: button, description: "Set up with a macro or custom binding - not editable here.", kind: "info" as const, current: String(action) }
      : { id: `gen.button/${button}`, label: button, kind: "choice" as const, options: opts(s.buttonOptions), current: action },
  );
  return controls.length ? [{ title: "Buttons", controls }] : [];
}

/**
 * Logitech 0x1B04 remapping (MX and office mice): each button can take the action
 * of another control the mouse allows. Virtual controls can't be pressed, so they
 * are left out; buttons the firmware locks are listed with what they do.
 */
function logitechRemap(s: any): Section[] {
  const all: any[] = Array.isArray(s.logitechButtons) ? s.logitechButtons : [];
  // Buttons already exposed via 0x1C00 persistent remapping are edited there so
  // the user doesn't see duplicate rows for the same physical button.
  const persistentCids = new Set<number>(
    Array.isArray(s.logitechPersistentButtons) ? s.logitechPersistentButtons.map((b: any) => Number(b.controlId)) : [],
  );
  const name = (id: number) => all.find((b) => b.controlId === id)?.name ?? `Control 0x${id.toString(16).padStart(4, "0").toUpperCase()}`;
  const controls: Control[] = all.filter((b) => !b.virtual && !persistentCids.has(Number(b.controlId))).map((b) =>
    b.reprogrammable && b.remappableTo.length > 0
      ? { id: `logi.remap.${b.controlId}`, label: b.name, kind: "choice" as const, options: b.remappableTo.map((t: number) => ({ value: t, label: name(t) })), current: b.mappedTo }
      : { id: `logi.fixed.${b.controlId}`, label: b.name, description: "Fixed by the mouse's firmware.", kind: "info" as const, current: b.taskName },
  );
  return controls.length ? [{ title: "Buttons", controls }] : [];
}

function advanced(s: any, brand: string): Section[] {
  const out: Section[] = [];
  const isEgg = typeof s.slamclickFilter === "boolean" || typeof s.motionJitterFilter === "boolean";
  const eggAny = isEgg || (Array.isArray(s.eggCpiStages) && s.eggCpiStages.length > 0);

  if (eggAny) {
    const c: Control[] = [];
    if (typeof s.slamclickFilter === "boolean") c.push({ id: "egg.slamclick", label: "Slamclick filter", kind: "toggle", current: s.slamclickFilter });
    if (typeof s.motionJitterFilter === "boolean") c.push({ id: "egg.jitter", label: "Motion-jitter filter", kind: "toggle", current: s.motionJitterFilter });
    const gx = ["Off", "GX Safe", "GX Speed"];
    if (s.leftSpdtMode != null || s.rightSpdtMode != null) {
      c.push({ id: "egg.spdt.left", label: "GX switch - left button", kind: "choice", options: opts(gx), current: s.leftSpdtMode ?? "Off" });
      if (s.rightSpdtMode != null) c.push({ id: "egg.spdt.right", label: "GX switch - right button", kind: "choice", options: opts(gx), current: s.rightSpdtMode });
    }
    if (Array.isArray(s.eggCpiStages) && s.eggCpiStages.length > 0) {
      c.push({ id: "egg.cpiLevels", label: "CPI levels", kind: "choice", options: opts([1, 2, 3, 4]), current: s.eggCpiLevels ?? 1 });
    }
    if (s.eggPollingDivider != null) {
      const d = s.eggPollingDivider;
      c.push({
        id: "egg.pollingDivider",
        label: "8K polling divider",
        description: `Result: ${Number.isInteger(d) && d > 0 ? `${(8000 / d).toLocaleString(undefined, { maximumFractionDigits: 2 })} Hz` : "-"}`,
        kind: "number",
        min: 1,
        max: 255,
        current: d,
      });
    }
    out.push({ title: "Endgame Gear", controls: c });
  }

  if (s.ninjutsoSystemMode || s.ninjutsoOpticalEngine || s.ninjutsoHyperClick != null || s.ninjutsoSlamClick) {
    const c: Control[] = [];
    if (s.ninjutsoSystemMode) c.push({ id: "nin.systemMode", label: "System mode", kind: "choice", options: opts(s.ninjutsoSystemModes ?? []), current: s.ninjutsoSystemMode });
    if (s.ninjutsoOpticalEngine) c.push({ id: "nin.engine", label: "Optical Engine", kind: "choice", options: opts(["Standard", "Burst"]), current: s.ninjutsoOpticalEngine });
    if (s.ninjutsoHyperClick != null) c.push({ id: "nin.hyperclick", label: "HyperClick", kind: "toggle", current: Boolean(s.ninjutsoHyperClick) });
    if (s.ninjutsoSlamClick) c.push({ id: "nin.slamclick", label: "Slam-Click", kind: "choice", options: opts(["Low", "Medium", "High"]), current: s.ninjutsoSlamClick });
    out.push({ title: "Ninjutso", controls: c });
  }

  if (s.finalmouseDongleLedMode != null) {
    // Only expose TMR-DS (mode 4) when the protocol reports the newer SLX LED
    // fields, avoiding an unsupported-mode error on older @openmouse/protocol.
    const hasSlxLedModes = s.finalmouseIsSlx && (typeof s.finalmouseLedBrightness === "number" || s.finalmouseDongleLedMode === 4);
    const ledOptions = hasSlxLedModes
      ? [{ value: 0, label: "Off" }, { value: 1, label: "Battery indicator" }, { value: 2, label: "Custom color" }, { value: 4, label: "TMR-DS" }]
      : [{ value: 0, label: "Off" }, { value: 1, label: "Battery indicator" }, { value: 2, label: "Solid white" }];
    const fmControls: Control[] = [
      { id: "fm.dongleLed", label: "Dongle LED", kind: "choice", options: ledOptions, current: s.finalmouseDongleLedMode ?? 0 },
      { id: "fm.scrollMode", label: "Tournament scroll", kind: "choice", options: [{ value: 0, label: "Off" }, { value: 1, label: "Scroll up" }, { value: 2, label: "Scroll down" }, { value: 3, label: "Both directions" }], current: s.finalmouseTournamentScrollMode ?? 0 },
      { id: "fm.scrollTimeout", label: "Passthrough window", kind: "choice", options: [{ value: 100, label: "100 ms" }, { value: 500, label: "500 ms" }, { value: 1000, label: "1 second" }, { value: 1500, label: "1.5 seconds" }], current: s.finalmouseTournamentScrollTimeoutMs ?? 100 },
    ];
    if (typeof s.finalmouseLedBrightness === "number") {
      fmControls.push({ id: "slx.ledBrightness", label: "LED brightness", kind: "number", min: 0, max: 255, step: 5, current: s.finalmouseLedBrightness });
    }
    out.push({ title: "Finalmouse", controls: fmControls });
  }

  if (s.sensorMode != null || s.performanceDuration != null || s.dpiLedMode != null) {
    const c: Control[] = [];
    if (s.dpiLedMode != null) {
      const modes: number[] = s.ui?.dpiLighting?.modes ?? [0, 1, 2];
      c.push({ id: "tee.dpiLed", label: "DPI indicator effect", kind: "choice", options: modes.map((m) => ({ value: m, label: m === 0 ? "Off" : m === 1 ? "Steady" : "Breathing" })), current: s.dpiLedMode });
      const bModes: number[] | undefined = s.ui?.dpiLighting?.brightnessModes;
      const bAllowed = s.dpiLedMode !== 0 && (!Array.isArray(bModes) || bModes.includes(s.dpiLedMode));
      if (s.dpiLedBrightness != null && s.ui?.dpiLighting != null && bAllowed) {
        const bRange: number[] = s.ui.dpiLighting.brightness ?? [1, 2, 3, 4, 5];
        c.push({ id: "tee.dpiBrightness", label: "DPI indicator brightness", kind: "number", min: bRange[0] ?? 1, max: bRange[bRange.length - 1] ?? 5, step: 1, current: s.dpiLedBrightness });
      }
      if (s.dpiLedSpeed != null && s.ui?.dpiLighting != null) {
        const spRange: number[] = s.ui.dpiLighting.speed ?? [1, 2, 3, 4, 5];
        c.push({ id: "tee.dpiSpeed", label: "DPI indicator speed", kind: "number", min: spRange[0] ?? 1, max: spRange[spRange.length - 1] ?? 5, step: 1, current: s.dpiLedSpeed });
      }
    }
    if (s.performanceDuration != null) {
      c.push({ id: "tee.duration", label: "Performance duration", kind: "choice", options: (TEEVOLUTION_PERFORMANCE_TIME_LABELS as readonly (readonly [number, string])[]).map(([value, label]) => ({ value, label })), current: s.performanceDuration });
    }
    out.push({ title: s.brand === "Attack Shark" ? "DPI indicator" : "Teevolution", controls: c });
  }

  // The 2.4 GHz dongle / receiver: LED behaviour and, where a driver reports it,
  // the receiver's own state. Finalmouse's dongle LED has its own section above.
  const dongle: Control[] = [];
  if (typeof s.dongleLedEnabled === "boolean") {
    dongle.push({ id: "dongle.led", label: "Dongle LED", description: "The receiver's status light.", kind: "toggle", current: s.dongleLedEnabled });
  }
  if (typeof s.incottReceiverLedMode === "number") {
    dongle.push({
      id: "dongle.incott",
      label: "Receiver LED",
      description: "What the 2.4 GHz receiver's light shows.",
      kind: "choice",
      options: [{ value: 0, label: "Connection & polling rate" }, { value: 1, label: "Battery status" }, { value: 2, label: "Battery warning" }],
      current: s.incottReceiverLedMode,
    });
  }
  // Write-only: null until something has been written, but the control is still real.
  if (s.atkDongleLight !== undefined) {
    dongle.push({
      id: "dongle.atk",
      label: "Dongle light",
      description: "Write-only on this mouse: the value shown is the last one set, not read back from the dongle.",
      kind: "choice",
      options: [{ value: 0, label: "Off" }, { value: 1, label: "Polling rate" }, { value: 2, label: "Battery" }, { value: 3, label: "Low battery" }],
      current: s.atkDongleLight ?? null,
    });
  }
  if (s.atkReceiver && typeof s.atkReceiver === "object") {
    const r = s.atkReceiver;
    dongle.push({ id: "dongle.info.state", label: "Receiver", kind: "info", current: r.online ? "Connected" : "Not connected" });
    if (r.rfId) dongle.push({ id: "dongle.info.rf", label: "Receiver ID", kind: "info", current: String(r.rfId) });
    if (r.pairingSecondsRemaining) dongle.push({ id: "dongle.info.pairing", label: "Pairing", kind: "info", current: `Open for ${r.pairingSecondsRemaining} s` });
  }
  if (dongle.length) out.push({ title: "Dongle", controls: dongle });

  // A driver that reports a profile count gets a selector with exactly that many
  // (and its own profile names); Pulsar Pro, which doesn't, keeps its fixed 1-6.
  const hasProfileCount = typeof s.profileCount === "number" && s.profileCount > 1;
  if (hasProfileCount && typeof s.activeProfile === "number") {
    const names: string[] = Array.isArray(s.profileNames) ? s.profileNames : [];
    out.push({
      title: "Profiles",
      controls: [{
        id: "gen.profile",
        label: "Active profile",
        description: "Switches the mouse's stored profile.",
        kind: "choice",
        options: Array.from({ length: s.profileCount }, (_, i) => ({ value: i + 1, label: names[i] || `Profile ${i + 1}` })),
        current: s.activeProfile,
      }],
    });
  }
  if (s.wheelAcceleration != null) {
    out.push({ title: "Scroll wheel", controls: [{ id: "pulsar.wheel", label: "Wheel acceleration", kind: "toggle", current: Boolean(s.wheelAcceleration) }] });
  }
  // Pulsar's own fixed 1-6 profile selector. Only for Pulsar: other brands (Logitech
  // reports its running onboard profile as `activeProfile` too) must not get it.
  if (brand === "Pulsar" && !hasProfileCount && typeof s.activeProfile === "number" && s.activeProfile > 0) {
    out.push({ title: "Pulsar Pro", controls: [{ id: "pulsar.profile", label: "Active profile", kind: "choice", options: opts([1, 2, 3, 4, 5, 6]), current: s.activeProfile }] });
  }
  return out;
}

/** Brand-specific extras that were reported by drivers but had no control yet. */
export function extras(s: any): Section[] {
  const out: Section[] = [];

  if (s.wlmouse && typeof s.wlmouse === "object") {
    const wl = s.wlmouse;
    const sensorControls: Control[] = [];
    if (wl.lodMode != null) {
      sensorControls.push({
        id: "wl.lodMode",
        label: "Lift-off precision",
        kind: "choice",
        options: [{ value: "standard", label: "Standard" }, { value: "precise", label: "Precise" }],
        current: wl.lodMode,
      });
    }
    if (wl.sensorPosition) {
      sensorControls.push({
        id: "wl.sensorX",
        label: "Sensor position X",
        kind: "number",
        min: -5,
        max: 5,
        step: 1,
        current: wl.sensorPosition.x,
      });
      sensorControls.push({
        id: "wl.sensorY",
        label: "Sensor position Y",
        kind: "number",
        min: -5,
        max: 5,
        step: 1,
        current: wl.sensorPosition.y,
      });
      sensorControls.push({
        id: "wl.sensorReset",
        label: "Sensor position",
        kind: "button",
        options: [{ value: true, label: "Restore (0, 0)" }],
        current: null,
      });
    }
    if (wl.bhopWheel) {
      sensorControls.push({
        id: "wl.bhop",
        label: "BHop wheel",
        kind: "toggle",
        current: Boolean(wl.bhopWheel.enabled),
      });
      if (wl.bhopWheel.enabled) {
        sensorControls.push({
          id: "wl.bhopDir",
          label: "BHop filter direction",
          kind: "choice",
          options: [
            { value: "both", label: "Both" },
            { value: "up", label: "Up" },
            { value: "down", label: "Down" },
          ],
          current: wl.bhopWheel.direction,
        });
      }
      sensorControls.push({
        id: "wl.bhopWindow",
        label: "BHop filter window",
        kind: "number",
        min: 0,
        max: 750,
        step: 10,
        unit: "ms",
        current: wl.bhopWheel.windowMs,
      });
    }
    if (sensorControls.length) out.push({ title: "WLMouse · Sensor & scroll", controls: sensorControls });

    if (wl.dynamicDpi) {
      const pts: Array<{ speed: number; ratio: number }> = Array.isArray(wl.dynamicDpi.points) && wl.dynamicDpi.points.length
        ? wl.dynamicDpi.points
        : [{ speed: 0, ratio: 1 }, { speed: 20, ratio: 2.62 }, { speed: 40, ratio: 4.8 }];
      const curveControls: Control[] = [
        {
          id: "wl.curve/enabled",
          label: "Dynamic DPI",
          kind: "toggle",
          current: Boolean(wl.dynamicDpi.enabled),
        },
      ];
      pts.forEach((pt, idx) => {
        curveControls.push(
          { id: `wl.curve.${idx}.speed`, label: `Point ${idx + 1} speed`, kind: "number", min: 0, max: 250, step: 1, current: pt.speed },
          { id: `wl.curve.${idx}.gain`, label: `Point ${idx + 1} ratio`, kind: "number", min: 0.1, max: 8, step: 0.01, current: pt.ratio },
        );
      });
      out.push({ title: "WLMouse · Dynamic DPI", controls: curveControls });
    }

    if (wl.dongleScreen) {
      const lcd = wl.dongleScreen;
      out.push({
        title: "WLMouse · Dongle screen",
        controls: [
          {
            id: "wl.lcdEnabled",
            label: "Screen effect",
            kind: "toggle",
            current: Boolean(lcd.enabled),
          },
          {
            id: "wl.lcdDefaultScreen",
            label: "Default screen",
            kind: "choice",
            options: [
              { value: "mouse-stats", label: "Mouse stats" },
              { value: "usb-monitor", label: "USB monitor" },
              { value: "media", label: "Media" },
            ],
            current: lcd.defaultScreen,
          },
          {
            id: "wl.lcdDoubleTap",
            label: "Double-tap link",
            description: "Double-tap the receiver touchscreen to open the configurator.",
            kind: "toggle",
            current: Boolean(lcd.doubleTapEnabled),
          },
          {
            id: "wl.lcdUpload",
            label: "Custom visuals",
            description: "Pick 1 Main + up to 5 Random images or GIFs (320×170, max 13 MB).",
            kind: "openImage",
            options: [{ value: true, label: "Upload images / GIFs" }],
            current: null,
          },
          {
            id: "wl.lcdDelete",
            label: "Reset visuals",
            description: "Deletes uploaded images and restores the default dongle visuals.",
            kind: "button",
            options: [{ value: true, label: "Delete custom images" }],
            current: null,
          },
        ],
      });
    }
  }

  if (s.finalmouseIsSlx === true) {
    const mode = [{ value: 0, label: "Mechanical" }, { value: 1, label: "TMR analog" }];
    const rel = [{ value: 0, label: "Normal" }, { value: 1, label: "Early" }, { value: 2, label: "Late" }];
    // Edit both switches as one, or each on its own. Starts linked when they already match.
    const keys = ["ClickMode", "ClickRelease", "ClickIntent", "TmrThr", "TmrHyst"];
    if (s.slxLinked === undefined) s.slxLinked = linkLeftRight !== false && keys.every((k) => s[`finalmouse${k}L`] === s[`finalmouse${k}R`]);
    const linked: boolean = s.slxLinked;
    out.push({ title: "Starlight X", controls: [{ id: "slx.link", label: "Link left & right", description: "Change both buttons together.", kind: "toggle", current: linked }] });
    for (const side of linked ? (["L"] as const) : (["L", "R"] as const)) {
      const c: Control[] = [];
      const name = linked ? "Both buttons" : side === "L" ? "Left button" : "Right button";
      const m = s[`finalmouseClickMode${side}`];
      if (m != null) c.push({ id: `slx.mode${side}`, label: "Switch", kind: "choice", options: mode, current: m });
      const r = s[`finalmouseClickRelease${side}`];
      if (r != null) c.push({ id: `slx.rel${side}`, label: "Release point", kind: "choice", options: rel, current: r });
      // Analog tuning only means something while the switch is in TMR mode.
      if (m === 1) {
        const intent = s[`finalmouseClickIntent${side}`];
        if (intent != null) c.push({ id: `slx.intent${side}`, label: "Intent Trigger", description: "Distinguishes a deliberate press from a resting finger.", kind: "toggle", current: intent === 0 });
        const thr = s[`finalmouseTmrThr${side}`];
        if (thr != null) c.push({ id: `slx.thr${side}`, label: "Actuation point", kind: "number", min: 0.01, max: 0.4, step: 0.01, decimals: 2, unit: "mm", current: thr / 100 });
        const rt = s[`finalmouseTmrHyst${side}`];
        if (rt != null) c.push({ id: `slx.rt${side}`, label: "Rapid trigger", kind: "number", min: 150, max: 250, step: 5, unit: "µm", current: rt });
        const msp = s[`finalmouseTmrMsp${side}`];
        if (msp != null && !linked) c.push({ id: `slx.info.msp${side}`, label: "Calibration reference", kind: "info", current: `${msp} µm` });
      }
      if (c.length) out.push({ title: `Starlight X · ${name}`, controls: c });
    }
    if (s.finalmousePawLodMm != null) out.push({ title: "Starlight X · Lift-off", controls: [{ id: "slx.lod", label: "PAW lift-off", kind: "number", min: 0.7, max: 1.7, step: 0.1, decimals: 1, unit: "mm", current: s.finalmousePawLodMm }] });
    if (typeof s.finalmouseProfileCount === "number" && s.finalmouseProfileCount > 1 && typeof s.finalmouseProfileActive === "number") {
      const names = s.finalmouseProfileNames ?? {};
      const mask = Number(s.finalmouseProfileEnabledMask ?? -1);
      const options = Array.from({ length: s.finalmouseProfileCount }, (_, i) => ({ value: i, label: names[i] || `Profile ${i + 1}` })).filter((o) => mask === -1 || (mask >> Number(o.value)) & 1 || o.value === s.finalmouseProfileActive);
      out.push({ title: "Profiles", controls: [{ id: "slx.profile", label: "Active profile", kind: "choice", options, current: s.finalmouseProfileActive }] });
    }
  }

  const atk: Control[] = [];
  if (s.atkSensorMode != null) {
    const modeOptions = s.atkCatalogFeatures?.noAthleticsMax
      ? [{ value: 0, label: "Basic" }, { value: 1, label: "Shard" }]
      : [{ value: 0, label: "Basic" }, { value: 1, label: "Shard" }, { value: 2, label: "Shard MAX" }];
    atk.push({ id: "atk.sensorMode", label: "Sensor mode", kind: "choice", options: modeOptions, current: s.atkSensorMode });
  }
  if (s.atkAntiMistouchMs != null) atk.push({ id: "atk.antiMistouch", label: "Anti-mistouch", description: "Ignored-click window in ms; 0 is off.", kind: "number", min: 0, max: 2550, step: 10, current: s.atkAntiMistouchMs });
  if (typeof s.atkProfileCount === "number" && s.atkProfileCount > 1 && typeof s.activeProfile === "number") {
    atk.push({ id: "atk.profile", label: "Active profile", kind: "choice", options: Array.from({ length: s.atkProfileCount }, (_, i) => ({ value: i + 1, label: `Profile ${i + 1}` })), current: s.activeProfile });
  }
  if (Array.isArray(s.atkButtonMappings)) {
    const buttons = s.atkCatalogFeatures?.noBottomButton
      ? s.atkButtonMappings.filter((b: any) => b.id !== "bottom")
      : s.atkButtonMappings;
    for (const b of buttons) atk.push({ id: `atk.info.${b.id}`, label: `${b.name} button`, kind: "info", current: String(b.action) });
  }
  if (atk.length) out.push({ title: "ATK", controls: atk });

  if (s.incottFireKeyTimes != null) {
    out.push({
      title: "Fire key",
      controls: [
        { id: "incott.fireTimes", label: "Clicks per press", kind: "choice", options: opts([1, 2, 3]), current: s.incottFireKeyTimes },
        { id: "incott.fireInterval", label: "Interval", description: "Milliseconds between clicks.", kind: "number", min: 0, max: 255, step: 5, current: s.incottFireKeyIntervalMs ?? 0 },
      ],
    });
  }

  if (s.eggSupportsGlassMode && s.eggGlassMode != null) {
    out.push({ title: "Endgame Gear", controls: [{ id: "egg.glass", label: "Glass mode", description: "Tracking tuned for glass surfaces.", kind: "toggle", current: Boolean(s.eggGlassMode) }] });
  }

  if (s.asusOmni && typeof s.asusOmni === "object") {
    const o = s.asusOmni;
    const c: Control[] = [];
    if (o.firmware) c.push({ id: "omni.info.fw", label: "Receiver firmware", kind: "info", current: String(o.firmware) });
    for (const [i, d] of (o.devices ?? []).entries()) c.push({ id: `omni.info.dev${i}`, label: d.name || `Device ${i + 1}`, kind: "info", current: String(d.kind ?? "") });
    c.push({ id: "omni.pair", label: "Pairing", description: "Open the receiver for a new device.", kind: "choice", options: [{ value: 1, label: "Start pairing" }, { value: 0, label: "Stop" }], current: null });
    out.push({ title: "Omni receiver", controls: c });
  }

  const lf = s.lunafury;
  if (lf && typeof lf === "object") {
    const c: Control[] = [];
    if (lf.lightningMode != null) c.push({ id: "lf.lightning", label: "Lightning trigger", kind: "choice", options: opts([0, 1, 2]), current: lf.lightningMode });
    for (const b of ["left", "right", "middle"]) {
      const v = lf[`${b}DebounceMs`];
      if (v != null) c.push({ id: `lf.debounce.${b}`, label: `${b[0].toUpperCase()}${b.slice(1)} button latency`, description: "Milliseconds.", kind: "number", min: 0, max: 20, step: 1, current: v });
    }
    if (lf.wheelGuard) {
      c.push({ id: "lf.guard", label: "Wheel guard", kind: "toggle", current: Boolean(lf.wheelGuard.enabled) });
      c.push({ id: "lf.guardMs", label: "Wheel guard window", description: "Milliseconds.", kind: "number", min: 0, max: 500, step: 10, current: lf.wheelGuard.windowMs ?? 0 });
    }
    if (lf.bottomButtonMode != null) c.push({ id: "lf.bottom", label: "Bottom button", kind: "choice", options: opts([1, 2]), current: lf.bottomButtonMode });
    if (lf.receiverLightMode != null) c.push({ id: "lf.receiverLight", label: "Receiver light", kind: "choice", options: opts([0, 2, 6, 11]), current: lf.receiverLightMode });
    if (lf.buttonPollingRateHz != null) c.push({ id: "lf.buttonRate", label: "Button polling rate", kind: "choice", options: opts([...(lf.supportedButtonPollingRates ?? [lf.buttonPollingRateHz])]), current: lf.buttonPollingRateHz });
    if (lf.separateDpiAxes != null) c.push({ id: "lf.separateAxes", label: "Separate DPI axes", kind: "toggle", current: Boolean(lf.separateDpiAxes) });
    if (c.length) out.push({ title: "LunaFury", controls: c });
  }
  const deviceInfo: Control[] = [];
  if (typeof s.spareBattery === "number") deviceInfo.push({ id: "info.spareBattery", label: "Spare battery", kind: "info", current: `${s.spareBattery}%` });
  if (typeof s.deepSleepMinutes === "number") deviceInfo.push({ id: "info.deepSleep", label: "Deep sleep", kind: "info", current: s.deepSleepMinutes === 0 ? "Off" : `${s.deepSleepMinutes} min` });
  if (typeof s.pollingRateWirelessHz === "number") deviceInfo.push({ id: "info.pollWireless", label: "Wireless polling rate", kind: "info", current: `${s.pollingRateWirelessHz} Hz` });
  if (typeof s.pollingRateWiredHz === "number") deviceInfo.push({ id: "info.pollWired", label: "Wired polling rate", kind: "info", current: `${s.pollingRateWiredHz} Hz` });
  if (typeof s.wheelRatchetEngaged === "boolean") deviceInfo.push({ id: "info.wheelRatchet", label: "Wheel mode", kind: "info", current: s.wheelRatchetEngaged ? "Ratchet" : "Free-spin" });
  if (s.fullChargeEffect != null) deviceInfo.push({ id: "info.fullCharge", label: "Full charge LED effect", kind: "info", current: String(s.fullChargeEffect) });
  if (deviceInfo.length) out.push({ title: "Device info", controls: deviceInfo });
  return out;
}

/** Logitech PRO X 3 Superstrike: hall-effect (HITS) tuning per primary button. */
function hits(s: any, brand: string): Section[] {
  const t = s.analogButtonTuning;
  if (brand !== "Logitech" || !t || !Array.isArray(t.buttons) || t.buttons.length === 0) return [];
  const same = (k: string) => t.buttons.every((b: any) => b[k] === t.buttons[0][k]);
  if (s.hitsLinked === undefined) s.hitsLinked = t.buttons.length > 1 && linkLeftRight !== false && ["actuation", "rapidTrigger", "haptics", "rapidTriggerEnabled"].every(same);
  const linked: boolean = s.hitsLinked && t.buttons.length > 1;
  const out: Section[] = [];
  if (t.buttons.length > 1) {
    out.push({ title: "Hall-effect buttons", controls: [{ id: "hits.link", label: "Link left & right", description: "Change both buttons together.", kind: "toggle", current: linked }] });
  }
  const names = ["Left button", "Right button"];
  for (const i of linked ? [0] : t.buttons.keys()) {
    const b = t.buttons[i];
    const c: Control[] = [
      { id: `hits.act.${i}`, label: "Actuation point", description: "Higher means a deeper press.", kind: "number", min: 1, max: t.maxActuation, step: 1, current: b.actuation },
      // One slider: 0 is off, 1 and up is the sensitivity.
      { id: `hits.rt.${i}`, label: "Rapid trigger", description: "How far the button must lift to reset. Off at 0.", kind: "number", min: 0, max: t.maxRapidTrigger, step: 1, zeroLabel: "Off", current: b.rapidTriggerEnabled ? b.rapidTrigger : 0 },
    ];
    if (t.maxHaptics > 0) c.push({ id: `hits.hap.${i}`, label: "Click haptics", description: "Strength of this button's click feedback.", kind: "number", min: 0, max: t.maxHaptics, step: 1, current: b.haptics });
    out.push({ title: linked ? "Hall-effect · Both buttons" : `Hall-effect · ${names[i] ?? `Button ${i + 1}`}`, controls: c });
  }
  return out;
}

/**
 * Settings a driver reports under a shared status field and sets with a method of
 * the same name (`wheelMode` / `setWheelMode`, and so on). Each is offered when the
 * device reports the field, and written through whichever driver answered it.
 * Grouped by what a person would call them; all apply immediately.
 */
type GenericSpec = {
  field: string;
  method: string;
  section: string;
  label: string;
  description?: string;
  /** toggle / choice (with `options`) / number (with `min`/`max`/`step`). */
  kind: "toggle" | "choice" | "number";
  options?: readonly (string | number)[];
  min?: number;
  max?: number;
  step?: number;
  /** Extra condition beyond the field being reported. */
  when?: (status: any) => boolean;
};

const GENERIC: GenericSpec[] = [
  // Scroll wheel (Logitech, Ajazz, Motospeed, K'snake)
  { field: "wheelMode", method: "setWheelMode", section: "Scroll wheel", label: "Wheel mode", description: "Free-spinning or ratcheted, as the button behind the wheel toggles.", kind: "choice", options: ["Freespin", "Ratchet"] },
  { field: "smartShiftThreshold", method: "setSmartShiftThreshold", section: "Scroll wheel", label: "SmartShift sensitivity", description: "How gentle a flick releases the ratchet. 255 turns SmartShift off.", kind: "number", min: 1, max: 255, step: 5 },
  { field: "hiResScroll", method: "setHiResScroll", section: "Scroll wheel", label: "High-resolution scrolling", kind: "toggle" },
  { field: "invertScroll", method: "setInvertScroll", section: "Scroll wheel", label: "Invert scroll direction", kind: "toggle", when: (s) => s.supportsInvertScroll !== false },
  { field: "thumbWheelInverted", method: "setThumbWheelInverted", section: "Scroll wheel", label: "Invert thumb wheel", kind: "toggle", when: (s) => s.supportsThumbWheelInvert !== false },
  { field: "scrollDirection", method: "setScrollDirection", section: "Scroll wheel", label: "Scroll direction", kind: "choice", options: ["Forward", "Reverse"] },
  // Switches and haptics
  { field: "lightforceSwitchMode", method: "setLightforceSwitchMode", section: "Switches", label: "Lightforce switches", description: "Hybrid uses an optical and a mechanical stage; Optical is purely optical.", kind: "choice", options: ["Hybrid", "Optical"] },
  { field: "hapticEnabled", method: "setHapticEnabled", section: "Haptics", label: "Haptic feedback", kind: "toggle" },
  { field: "hapticIntensity", method: "setHapticIntensity", section: "Haptics", label: "Haptic strength", kind: "number", min: 0, max: 100, step: 5 },
  { field: "hapticBatterySaving", method: "setHapticBatterySaving", section: "Haptics", label: "Haptics battery saving", kind: "toggle" },
  // Sensor modes
  { field: "hyperMode", method: "setHyperMode", section: "Sensor", label: "Hyper mode", description: "Runs the sensor at its highest performance setting.", kind: "toggle" },
  { field: "sensorScanningMode", method: "setSensorScanningMode", section: "Sensor", label: "Sensor scanning", description: "HIGH is the default frame rate; ACCEL pins the sensor to high performance at a battery cost.", kind: "choice", options: ["HIGH", "ACCEL"] },
  { field: "dynamicSensitivityEnabled", method: "setDynamicSensitivityEnabled", section: "Sensor", label: "DPI acceleration", description: "Needs mouse firmware 57 or later.", kind: "toggle" },
  { field: "dynamicSensitivityMode", method: "setDynamicSensitivityMode", section: "Sensor", label: "Acceleration curve", kind: "choice", options: ["classic", "natural", "jump", "custom"] },
  { field: "buttonCombination", method: "setButtonCombination", section: "Sensor", label: "Button combinations", description: "Lets button chords change mouse settings without the driver.", kind: "toggle" },
  { field: "dpiLedSleepTimeout", method: "setDpiLedSleepTimeout", section: "Sensor", label: "DPI light sleep", description: "Seconds before the DPI indicator turns off, separate from mouse sleep.", kind: "number", min: 0, max: 600, step: 5 },
];

const titleCase = (value: string) => value.charAt(0).toUpperCase() + value.slice(1);

function genericFeatures(status: any): Section[] {
  const sections = new Map<string, Control[]>();
  for (const spec of GENERIC) {
    const value = status[spec.field];
    if (value === undefined || value === null) continue;
    if (spec.when && !spec.when(status)) continue;
    const id = `gen.set/${spec.field}/${spec.method}`;
    const label = status.brand === "Attack Shark"
      ? (spec.field === "turboMode" ? "20K FPS Scan Rate" : spec.field === "longRangeMode" ? "Long Distance Mode" : spec.label)
      : spec.label;
    let control: Control | null = null;
    if (spec.kind === "toggle" && typeof value === "boolean") {
      control = { id, label, description: spec.description, kind: "toggle", current: value };
    } else if (spec.kind === "choice" && spec.options) {
      control = {
        id, label, description: spec.description, kind: "choice",
        options: spec.options.map((o) => ({ value: o, label: typeof o === "string" ? titleCase(o) : String(o) })),
        current: value,
      };
    } else if (spec.kind === "number" && typeof value === "number") {
      control = { id, label, description: spec.description, kind: "number", min: spec.min ?? 0, max: spec.max ?? 100, step: spec.step, current: value };
    }
    if (control) sections.set(spec.section, [...(sections.get(spec.section) ?? []), control]);
  }
  return [...sections.entries()].map(([title, controls]) => ({ title, controls }));
}

/** Read-only facts a device reports about itself: identity, link and Easy-Switch state. */
function deviceInfo(status: any): Section[] {
  const c: Control[] = [];
  const info = (id: string, label: string, current: string | number | null | undefined, unit = "") => {
    if (current !== undefined && current !== null && current !== "") c.push({ id: `info.${id}`, label, kind: "info", current: `${current}${unit}` });
  };
  info("unit", "Unit ID", status.unitId);
  info("model", "Model ID", status.modelId);
  if (status.transportIds && typeof status.transportIds === "object") {
    info("transports", "Transports", Object.entries(status.transportIds as Record<string, string>).map(([k, v]) => `${k} ${v}`).join(" · "));
  }
  info("connection", "Connection", status.connectionDetail);
  info("signal", "Signal strength", status.signalStrength, "%");
  info("voltage", "Battery voltage", status.batteryVoltageMv, " mV");
  info("name", "Device name", status.friendlyName);
  if (typeof status.hostCount === "number" && status.hostCount > 0) {
    const paired = Array.isArray(status.hostSlotsPaired) ? status.hostSlotsPaired.filter(Boolean).length : null;
    const slot = typeof status.currentHost === "number" ? `slot ${status.currentHost + 1} of ${status.hostCount}` : `${status.hostCount} slots`;
    info("hosts", "Easy-Switch", paired === null ? slot : `${slot} · ${paired} paired`);
  }
  info("nape", "Layer", typeof status.napeLayer === "number" && status.napeLayerCount ? `${status.napeLayer} of ${status.napeLayerCount}` : null);
  return c.length ? [{ title: "Device info", controls: c }] : [];
}

/** "Never", "45 s", "5 min", "2 hr" for a sleep timeout in seconds. */
function sleepLabel(seconds: number): string {
  if (seconds === 0) return "Never";
  if (seconds >= 3600) return `${Math.round(seconds / 3600)} hr`;
  if (seconds >= 60) return `${Math.round(seconds / 60)} min`;
  return `${seconds} s`;
}

/** A driver's option list with the device's own current value kept in it, so a
 *  mouse sitting on something off-list still shows the truth. */
function withCurrent(steps: readonly number[], current: number | null | undefined): number[] {
  return current != null && !steps.includes(current) ? [...steps, current].sort((a, b) => a - b) : [...steps];
}

/**
 * The Performance tab's controls beyond DPI / polling / lift-off / surface (those
 * have dedicated UI): sleep, the sensor-processing switches, on-device DPI stages,
 * debounce, low-power threshold, USB speed and primary button. Every control is
 * gated exactly as src/components/DevicePerformanceTab.tsx gates it - a status
 * field the driver reports, minus whatever the driver's own `ui` hints hide - and
 * all of them apply immediately, as they do there.
 */
/** Brands whose drivers implement `setAngleTuning` (the others only report the angle). */
const ANGLE_TUNING_WRITERS = new Set(["MCHOSE", "Pulsar", "WLMouse"]);

function canWriteAngleTuning(brand: string, status: any): boolean {
  if (status.ui?.angleTuningWritable === false) return false;
  return ANGLE_TUNING_WRITERS.has(brand) || status.mockAngleTuningWritable === true
    // Anything else whose driver has the setter, as the web app decides.
    || (status.methods ?? []).includes("setAngleTuning");
}

function lightingSectionsFor(brand: string, status: any): Section[] {
  const sections: Section[] = [];
  if (status.dpiLedMode != null && (brand === "Attack Shark" || status.ui?.dpiLighting != null)) {
    const modes: number[] = status.ui?.dpiLighting?.modes ?? [0, 1, 2];
    const c: Control[] = [{
      id: "tee.dpiLed",
      label: "DPI indicator effect",
      kind: "choice",
      options: modes.map((m) => ({ value: m, label: m === 0 ? "Off" : m === 1 ? "Steady" : "Breathing" })),
      current: status.dpiLedMode,
    }];
    const bModes: number[] | undefined = status.ui?.dpiLighting?.brightnessModes;
    const bAllowed = status.dpiLedMode !== 0 && (!Array.isArray(bModes) || bModes.includes(status.dpiLedMode));
    if (status.dpiLedBrightness != null && status.ui?.dpiLighting != null && bAllowed) {
      const bRange: number[] = status.ui.dpiLighting.brightness ?? [1, 2, 3, 4, 5];
      c.push({ id: "tee.dpiBrightness", label: "DPI indicator brightness", kind: "number", min: bRange[0] ?? 1, max: bRange[bRange.length - 1] ?? 5, step: 1, current: status.dpiLedBrightness });
    }
    if (status.dpiLedSpeed != null && status.ui?.dpiLighting != null && status.dpiLedMode !== 0) {
      const spRange: number[] = status.ui.dpiLighting.speed ?? [1, 2, 3, 4, 5];
      c.push({ id: "tee.dpiSpeed", label: "DPI indicator speed", kind: "number", min: spRange[0] ?? 1, max: spRange[spRange.length - 1] ?? 5, step: 1, current: status.dpiLedSpeed });
    }
    sections.push({ title: "DPI indicator", controls: c });
  }
  if (Array.isArray(status.receiverLedModes)) {
    const receiverLedOptions = [
      { value: 0, label: "Always off" },
      { value: 1, label: "Connection quality" },
      { value: 2, label: "Mouse battery level" },
      { value: 3, label: "Report rate" },
    ];
    const receiverControls: Control[] = ([1, 2, 3] as const).map((slot) => {
      const wireIndex = slot === 1 ? 2 : slot === 2 ? 1 : 0;
      return {
        id: `dongle.receiverLed.${slot}`,
        label: `LED ${slot}`,
        description: slot === 1 ? "Left-to-right on the receiver: LED 1 → LED 2 → LED 3." : undefined,
        kind: "choice",
        options: receiverLedOptions,
        current: status.receiverLedModes[wireIndex] ?? 0,
      };
    });
    sections.push({ title: "Dongle LED", controls: receiverControls });
  }
  return sections;
}

function powerSectionsFor(status: any, caps: DeviceCapabilities): Section[] {
  const ui = status.ui ?? {};
  const hasSleep = typeof status.sleepTimeout === "number" && !ui.hideSleepCard && caps.sleepTimeouts !== null;
  if (!hasSleep) return [];
  return [{
    title: "Power",
    controls: [{
      id: "perf.sleep",
      label: "Sleep timeout",
      description: "How long the mouse stays awake when idle before sleeping.",
      kind: "choice",
      options: withCurrent(caps.sleepTimeouts ?? [], status.sleepTimeout).map((v) => ({ value: v, label: sleepLabel(v) })),
      current: status.sleepTimeout,
    }],
  }];
}

function performanceExtras(brand: string, status: any, caps: DeviceCapabilities): Section[] {
  const ui = status.ui ?? {};
  const out: Section[] = [];
  const sensor: Control[] = [];
  const c: Control[] = [];

  const toggles: { key: string; label: string; description: string; hidden: boolean }[] = [
    { key: "motionSync", label: "Motion sync", description: "Synchronizes X/Y sensor sampling for smoother diagonals.", hidden: !!ui.hideMotionSync },
    { key: "angleSnapping", label: "Angle snapping", description: "Rounds movement to straight lines and diagonals for a steadier cursor.", hidden: !!ui.hideAngleSnapping },
    { key: "rippleControl", label: "Ripple control", description: "Filters sensor ripple at high polling rates for more stable tracking.", hidden: !!ui.hideRippleControl || status.eggSmoothingTuning != null },
    {
      key: "performanceMode",
      label: brand === "Attack Shark" ? "Hunting Shark Competitive Mode" : "Performance / hyper mode",
      description: "Runs the sensor at its full performance setting.",
      hidden: false,
    },
  ];
  if (!ui.hideProcessingCard) {
    for (const t of toggles) {
      if (!t.hidden && typeof status[t.key] === "boolean") {
        sensor.push({ id: `perf.${t.key}`, label: t.label, description: t.description, kind: "toggle", current: status[t.key] });
      }
    }
  }

  // Rotates the sensor's idea of "straight", in whole degrees; the driver checks
  // its own limits when written. Only some drivers that report it can write it.
  if (typeof status.angleTuning === "number" && canWriteAngleTuning(brand, status)) {
    sensor.push({
      id: "perf.angleTuning",
      label: "Angle tuning",
      description: "Rotates the sensor to correct for how you hold the mouse. 0° is off.",
      kind: "number",
      min: -30,
      max: 30,
      step: 1,
      unit: "°",
      current: status.angleTuning,
    });
  }

  if (typeof status.debounceMs === "number") {
    const rawValues = caps.debounceOptions ?? (caps.debounceMaxMs !== null ? Array.from({ length: caps.debounceMaxMs + 1 }, (_, ms) => ms) : null);
    const values = rawValues && status.atkCatalogFeatures?.noZeroKeyDebounce
      ? rawValues.filter((ms) => ms !== 0)
      : rawValues;
    if (values && values.length) {
      c.push({
        id: "perf.debounce",
        label: "Debounce",
        description: `Filters out physical switch bounce (${values[0]}-${values[values.length - 1]} ms). Higher is steadier, slightly more click lag.`,
        kind: "stepped",
        options: values.map((ms) => ({ value: ms, label: `${ms} ms` })),
        current: status.debounceMs,
      });
    }
  }

  if (typeof status.lowBatteryWarning === "number") {
    c.push({
      id: "perf.lowPower",
      label: "Low power mode",
      description: "Slows the mouse down to save battery below this level.",
      kind: "choice",
      options: withCurrent(caps.lowPowerThresholds ?? [5, 10, 15, 20, 25, 30], status.lowBatteryWarning).map((p) => ({ value: p, label: `${p}%` })),
      current: status.lowBatteryWarning,
    });
  }

  if (Array.isArray(status.powerModes) && status.powerModes.length > 0 && typeof status.powerMode === "string") {
    c.push({
      id: "gen.powerMode",
      label: "Power mode",
      description: "Trades battery life against performance.",
      kind: "choice",
      options: opts(status.powerModes),
      current: status.powerMode,
    });
  }

  if (status.usbSpeed != null) {
    c.push({
      id: "perf.usbSpeed",
      label: "USB speed",
      description: "Full pins polling to 1000 Hz; High enables faster rates.",
      kind: "choice",
      options: opts(["Full", "High"]),
      current: status.usbSpeed,
    });
  }

  if (typeof status.turboMode === "boolean") {
    sensor.push({
      id: "gen.set/turboMode/setTurboMode",
      label: brand === "Attack Shark" ? "20K FPS Scan Rate" : "Turbo mode",
      description: "Pins the sensor to its highest frame rate.",
      kind: "toggle",
      current: status.turboMode,
    });
  }

  if (typeof status.longRangeMode === "boolean") {
    sensor.push({
      id: "gen.set/longRangeMode/setLongRangeMode",
      label: brand === "Attack Shark" ? "Long Distance Mode" : "Long-range mode",
      description: "Trades battery for link range on receivers that offer it.",
      kind: "toggle",
      current: status.longRangeMode,
    });
  }

  if (status.primaryButton != null) {
    c.push({
      id: "perf.primaryButton",
      label: "Primary button",
      description: "Which button acts as the primary click.",
      kind: "choice",
      options: opts(["Left", "Right"]),
      current: status.primaryButton,
    });
  }

  // Starlight X has no selectable polling rate; say why instead of leaving a gap.
  if (status.finalmouseIsSlx === true) {
    out.push({
      title: "Polling rate",
      controls: [{
        id: "slx.info.perfectPolling",
        label: "Perfect Polling",
        description: "This mouse runs a fixed-rate pipeline that keeps reports perfectly timed, so the polling rate is managed for you and can't be changed.",
        kind: "info",
        current: "Always on",
      }],
    });
  }
  if (sensor.length) out.push({ title: "Sensor & tracking", controls: sensor });
  if (c.length) out.push({ title: "More settings", controls: c });
  return out;
}

export function describeControls(brand: string, status: any, caps: DeviceCapabilities, deviceKey = "") {
  const more = extraControls(status);
  const keychron = keychronControls(status);
  // A remapper replaces the read-only list of the same buttons.
  const remappable = new Set(more.buttons.flatMap((s) => s.controls).map((c) => c.id.replace("x.atkButton.", "atk.info.")));
  const unlisted = (sections: Section[]) => sections
    .map((section) => ({ ...section, controls: section.controls.filter((c) => !remappable.has(c.id)) }))
    .filter((section) => section.controls.length > 0);
  const mergeSections = (sections: Section[]): Section[] => {
    const byTitle = new Map<string, Control[]>();
    for (const section of sections) {
      byTitle.set(section.title, [...(byTitle.get(section.title) ?? []), ...section.controls]);
    }
    return [...byTitle.entries()].map(([title, controls]) => ({ title, controls }));
  };
  const lightingSections = lightingSectionsFor(brand, status);
  const movedLightingIds = new Set(lightingSections.flatMap((s) => s.controls.map((c) => c.id)));
  const withoutMovedLighting = (sections: Section[]) => sections
    .map((s) => ({ ...s, controls: s.controls.filter((c) => !movedLightingIds.has(c.id)) }))
    .filter((s) => s.controls.length > 0);
  const tabs = gatherButtons({
    buttons: [...razerAndEgg(brand, status, deviceKey), ...genericButtons(status), ...logitechRemap(status), ...more.buttons],
    advanced: [...withoutMovedLighting(unlisted(advanced(status, brand))), ...powerSectionsFor(status, caps), ...hits(status, brand), ...unlisted(extras(status)), ...genericFeatures(status),
      ...keychron.advanced, ...more.advanced, ...deviceInfo(status)],
    performance: mergeSections([...stageSections(status), ...performanceExtras(brand, status, caps), ...keychron.performance, ...more.performance]),
  });
  const t = status.analogButtonTuning;
  const hitsTravel = brand === "Logitech" && t?.buttons?.length && t.maxActuation > 0
    ? { triggers: [0, 1].map((i) => (t.buttons[i] ? (t.buttons[i].actuation / t.maxActuation) * 100 : null)) }
    : null;
  const lightingZones = (status.lightingZones ?? []).filter((zone: any) => brand !== "Razer" || zone.hardwareZoneId == null);
  return { ...tabs, lighting: status.lighting ?? null, lightingZones, lightingSections, receiver: keychron.receiver, magnetic: magneticPanel(status), macros: macroPanel(status), hitsTravel };
}

/** Writes HITS tuning live for the affected buttons, then saves both into the running profile. */
async function writeHits(info: HidInterfaceInfo, status: any, id: string, value: any) {
  const t = status.analogButtonTuning;
  const [, field, idx] = id.split(".");
  if (field === "link") {
    status.hitsLinked = Boolean(value);
    if (!status.hitsLinked) return;
    // Linking makes the right button match the left one.
    for (let i = 1; i < t.buttons.length; i += 1) t.buttons[i] = { ...t.buttons[0] };
    return applyHits(info, t, t.buttons.keys());
  }
  const i = Number(idx);
  const touched = status.hitsLinked ? [...t.buttons.keys()] : [i];
  for (const n of touched) {
    const b = t.buttons[n];
    if (field === "act") b.actuation = Number(value);
    else if (field === "hap") b.haptics = Number(value);
    else if (field === "rt") {
      // 0 switches rapid trigger off but keeps the stored sensitivity.
      b.rapidTriggerEnabled = Number(value) > 0;
      if (Number(value) > 0) b.rapidTrigger = Number(value);
    } else throw new Error(`Unknown control ${id}`);
  }
  return applyHits(info, t, touched);
}

async function applyHits(info: HidInterfaceInfo, t: any, buttons: Iterable<number>) {
  if (info.key.startsWith("mock:")) return;
  const touched = [...buttons];
  await withLogitechClient(info, "set hall-effect buttons", async (client: any) => {
    for (const n of touched) await client.setAnalogButtonTuning(n, t.buttons[n]);
    // The live write is lost on a power cycle; keep the stored profile in step.
    await client.persistAnalogButtonTuning(t.buttons.map((b: any, button: number) => ({ button, ...b })));
  });
}

/** Writes one control by id (the dispatch for everything `describeControls` emits). */
export async function writeControl(info: HidInterfaceInfo, status: any, id: string, value: any): Promise<unknown> {
  if (isStageControl(id)) return writeStage(info, status, id, value);
  if (id.startsWith("hits.")) return writeHits(info, status, id, value);
  if (id.startsWith("mag.") && !id.startsWith("mag.info.")) return writeMagnetic(info, status, id, value);
  if (info.key.startsWith("mock:")) return value;
  if (isExtraControl(id)) return writeExtra(info, status, id, value);
  if (id.startsWith("keychron.")) return writeKeychron(info, status, id, value);
  // Some drivers name a shared setting differently.
  const has = (method: string) => (status.methods ?? []).includes(method);
  if (id === "perf.lowPower" && !has("setLowPowerThreshold") && has("setLowBatteryWarning")) {
    return callClientMethod(info, "setLowBatteryWarning", Number(value));
  }
  if (id === "perf.dpiStage" && !has("setActiveDpiStage") && has("setNinjutsoActiveDpiStage")) {
    return callClientMethod(info, "setNinjutsoActiveDpiStage", Number(value));
  }
  if (id === "tee.dpiLed" && !has("setDpiLighting")) {
    if (has("setDpiLed")) return callClientMethod(info, "setDpiLed", Number(value), status.dpiLedBrightness ?? 0, status.dpiLedSpeed ?? 0);
    if (has("setDpiIndicatorMode")) return callClientMethod(info, "setDpiIndicatorMode", Number(value));
  }
  // The shared remapper: the button's display label is the part after the slash.
  if (id.startsWith("gen.button/")) return w.setButtonMapping(info, id.slice("gen.button/".length), value);
  // Table-driven generic setting: `gen.set/<field>/<method>`.
  if (id.startsWith("gen.set/")) return callClientMethod(info, id.split("/")[2], value);
  const [family, kind, rest] = id.split(".");
  // `logi.remap.<controlId>`: point a button at another control over 0x1B04.
  // The library checks the target is allowed and reads the result back.
  if (family === "logi" && kind === "remap") {
    if (info.key.startsWith("mock:")) return;
    // The mouse's read-back replaces what the Buttons tab shows.
    const buttons = await withLogitechClient(info, "remap button", (client: any) => client.setButtonMapping(Number(rest), Number(value)));
    if (Array.isArray(buttons)) status.logitechButtons = buttons;
    return buttons;
  }
  // Logitech button remap: `logi.button.<layer>.<n>` edits the running onboard
  // profile. The library checks the profile's CRC and format first, skips the
  // flash write when nothing changed, reads the sector back, and restores the
  // old one if that fails.
  if (family === "logi" && kind === "button") {
    const [, , layer, n] = id.split(".");
    if (info.key.startsWith("mock:")) return;
    if (value !== null && typeof value === "object") {
      const { sector, raw, command } = value as { sector: number; raw?: number[]; command?: string };
      const place = { layer: layer === "g-shift" ? "g-shift" : "primary", button: Number(n) };
      if (command !== undefined) {
        return withLogitechClient(info, "set button", (client: any) =>
          client.writeActiveProfile({ sector, buttonAssignments: [{ ...place, binding: bindingFor(command) }] }),
        );
      }
      const target = { ...place, sector, raw };
      const back = await withLogitechClient(info, "restore button", (client: any) => client.restoreButton(target));
      if (!back) console.warn(`[profiles] button ${n} of profile ${sector} keeps its command: its macro is gone from the mouse`);
      return true;
    }
    return withLogitechClient(info, "set button", (client: any) =>
      client.writeActiveProfile({
        buttonAssignments: [{ layer: layer === "g-shift" ? "g-shift" : "primary", button: Number(n), binding: bindingFor(String(value)) }],
      }),
    );
  }
  switch (id) {
    case "slx.link": {
      status.slxLinked = Boolean(value);
      if (status.slxLinked) {
        // Linking makes the right button match the left one.
        const l = (k: string) => status[`finalmouse${k}L`];
        const intent = l("ClickIntent");
        await callClientMethod(
          info,
          "setClickMode",
          l("ClickMode"),
          l("ClickMode"),
          l("ClickRelease"),
          l("ClickRelease"),
          ...(intent != null ? [intent, intent] : []),
        );
        if (l("TmrThr") != null) await callClientMethod(info, "setTmrActuation", l("TmrThr") / 100, l("TmrThr") / 100, l("TmrHyst"), l("TmrHyst"));
        for (const k of ["ClickMode", "ClickRelease", "ClickIntent", "TmrThr", "TmrHyst"]) status[`finalmouse${k}R`] = status[`finalmouse${k}L`];
      }
      return;
    }
    case "slx.modeL": case "slx.modeR": case "slx.relL": case "slx.relR": case "slx.intentL": case "slx.intentR": {
      const m = { L: status.finalmouseClickModeL ?? 0, R: status.finalmouseClickModeR ?? 0 };
      const r = { L: status.finalmouseClickReleaseL ?? 0, R: status.finalmouseClickReleaseR ?? 0 };
      const hasIntent = status.finalmouseClickIntentL != null && status.finalmouseClickIntentR != null;
      const i = { L: status.finalmouseClickIntentL ?? 0, R: status.finalmouseClickIntentR ?? 0 };
      const side = id.endsWith("L") ? "L" : "R";
      const isIntent = id.startsWith("slx.intent");
      const nextVal = isIntent ? (value ? 0 : 1) : Number(value);
      const target = id.startsWith("slx.mode") ? m : isIntent ? i : r;
      target[side] = nextVal;
      if (status.slxLinked) target.L = target.R = nextVal;
      await callClientMethod(info, "setClickMode", m.L, m.R, r.L, r.R, ...(isIntent || hasIntent ? [i.L, i.R] : []));
      status.finalmouseClickModeL = m.L; status.finalmouseClickModeR = m.R;
      status.finalmouseClickReleaseL = r.L; status.finalmouseClickReleaseR = r.R;
      if (isIntent || hasIntent) { status.finalmouseClickIntentL = i.L; status.finalmouseClickIntentR = i.R; }
      return;
    }
    case "slx.thrL": case "slx.thrR": case "slx.rtL": case "slx.rtR": {
      const t = { L: (status.finalmouseTmrThrL ?? 20) / 100, R: (status.finalmouseTmrThrR ?? 20) / 100 };
      const h = { L: status.finalmouseTmrHystL ?? 150, R: status.finalmouseTmrHystR ?? 150 };
      const side = id.endsWith("L") ? "L" : "R";
      const target = id.startsWith("slx.thr") ? t : h;
      target[side] = id.startsWith("slx.thr") ? Math.round(Number(value) * 100) / 100 : Number(value);
      if (status.slxLinked) target.L = target.R = target[side];
      await callClientMethod(info, "setTmrActuation", t.L, t.R, h.L, h.R);
      status.finalmouseTmrThrL = Math.round(t.L * 100); status.finalmouseTmrThrR = Math.round(t.R * 100);
      status.finalmouseTmrHystL = h.L; status.finalmouseTmrHystR = h.R;
      return;
    }
    case "slx.lod": await callClientMethod(info, "setPawLodMm", Math.round(Number(value) * 10) / 10); status.finalmousePawLodMm = Number(value); return;
    case "slx.profile": await callClientMethod(info, "setActiveProfile", Number(value)); status.finalmouseProfileActive = Number(value); return;
    case "slx.ledBrightness": await callClientMethod(info, "setLedBrightness", Number(value)); status.finalmouseLedBrightness = Number(value); return;
    case "atk.sensorMode": await callClientMethod(info, "setAtkSensorMode", Number(value)); status.atkSensorMode = Number(value); return;
    case "atk.antiMistouch": await callClientMethod(info, "setAntiMistouchMs", Number(value)); status.atkAntiMistouchMs = Number(value); return;
    case "atk.profile": await callClientMethod(info, "setR1ActiveProfile", Number(value)); status.activeProfile = Number(value); return;
    case "incott.fireTimes": case "incott.fireInterval": {
      const times = id === "incott.fireTimes" ? Number(value) : status.incottFireKeyTimes ?? 1;
      const ms = id === "incott.fireInterval" ? Number(value) : status.incottFireKeyIntervalMs ?? 0;
      await callClientMethod(info, "setFireKey", times, ms);
      status.incottFireKeyTimes = times; status.incottFireKeyIntervalMs = ms;
      return;
    }
    case "egg.glass": await callClientMethod(info, "setGlassMode", Boolean(value)); status.eggGlassMode = Boolean(value); return;
    case "omni.pair": return callClientMethod(info, "setOmniPairingMode", Number(value) === 1);
    case "lf.lightning": return callClientMethod(info, "setLunaFuryLightningMode", Number(value));
    case "lf.bottom": return callClientMethod(info, "setLunaFuryBottomButtonMode", Number(value));
    case "lf.receiverLight": return callClientMethod(info, "setLunaFuryReceiverLightMode", Number(value));
    case "lf.buttonRate": return callClientMethod(info, "setLunaFuryButtonPollingRate", Number(value));
    case "lf.separateAxes": return callClientMethod(info, "setLunaFurySeparateDpiAxes", Boolean(value));
    case "lf.guard": case "lf.guardMs": {
      const g = status.lunafury?.wheelGuard ?? { enabled: false, windowMs: 0 };
      const next = id === "lf.guard" ? { ...g, enabled: Boolean(value) } : { ...g, windowMs: Number(value) };
      await callClientMethod(info, "setLunaFuryWheelGuard", next);
      status.lunafury.wheelGuard = next;
      return;
    }
    case "dongle.led": return callClientMethod(info, "setDongleLed", Boolean(value));
    case "dongle.incott": return callClientMethod(info, "setReceiverLed", Number(value));
    case "dongle.atk": return callClientMethod(info, "setDongleLight", Number(value));
    case "dongle.receiverLed.1":
    case "dongle.receiverLed.2":
    case "dongle.receiverLed.3": {
      const slot = Number(id.split(".").pop());
      const wireIndex = slot === 1 ? 2 : slot === 2 ? 1 : 0;
      const modes = Array.isArray(status.receiverLedModes) ? status.receiverLedModes : [0, 0, 0];
      const next: [number, number, number] = [modes[0] ?? 0, modes[1] ?? 0, modes[2] ?? 0];
      next[wireIndex] = Number(value);
      await callClientMethod(info, "setReceiverLedModes", next);
      status.receiverLedModes = next;
      return;
    }
    case "wl.lodMode": {
      const mode = value === "precise" ? "precise" : "standard";
      const currentMm = status.wlmouse?.lodMm ?? 1;
      const mm = mode === "standard" && ![0.7, 1, 2].includes(currentMm) ? 1 : currentMm;
      await callClientMethod(info, "setLiftOffHeight", mm, mode);
      if (status.wlmouse) { status.wlmouse.lodMode = mode; status.wlmouse.lodMm = mm; }
      return;
    }
    case "wl.separateAxes":
      await callClientMethod(info, "setSeparateDpiAxes", Boolean(value));
      status.supportsSeparateDpiAxes = Boolean(value);
      return;
    case "wl.sensorReset":
      await callClientMethod(info, "setSensorPosition", 0, 0);
      if (status.wlmouse) status.wlmouse.sensorPosition = { x: 0, y: 0 };
      return;
    case "wl.sensorX": case "wl.sensorY": {
      const cur = status.wlmouse?.sensorPosition ?? { x: 0, y: 0 };
      const x = id === "wl.sensorX" ? Math.round(Number(value)) : cur.x;
      const y = id === "wl.sensorY" ? Math.round(Number(value)) : cur.y;
      await callClientMethod(info, "setSensorPosition", x, y);
      if (status.wlmouse) status.wlmouse.sensorPosition = { x, y };
      return;
    }
    case "wl.bhop": case "wl.bhopDir": case "wl.bhopWindow": {
      const cur = status.wlmouse?.bhopWheel ?? { enabled: false, direction: "both", windowMs: 200 };
      const next = {
        enabled: id === "wl.bhop" ? Boolean(value) : cur.enabled,
        direction: id === "wl.bhopDir" ? String(value) : cur.direction,
        windowMs: id === "wl.bhopWindow" ? Math.round(Number(value)) : cur.windowMs,
      };
      await callClientMethod(info, "setBhopWheel", next);
      if (status.wlmouse) status.wlmouse.bhopWheel = next;
      return;
    }
    case "wl.dynDpi": case "wl.curve/enabled": {
      const cur = status.wlmouse?.dynamicDpi ?? { enabled: false, points: [{ speed: 0, ratio: 1 }, { speed: 20, ratio: 2.62 }, { speed: 40, ratio: 4.8 }] };
      const next = { ...cur, enabled: Boolean(value) };
      await callClientMethod(info, "setDynamicDpi", next);
      if (status.wlmouse) status.wlmouse.dynamicDpi = next;
      return;
    }
    case "wl.curve": {
      const cur = status.wlmouse?.dynamicDpi ?? { enabled: true, points: [{ speed: 0, ratio: 1 }, { speed: 20, ratio: 2.62 }, { speed: 40, ratio: 4.8 }] };
      const points = Array.isArray(value)
        ? value.map((pair: any) => ({ speed: Math.round(Number(pair[0])), ratio: Number(pair[1]) }))
        : cur.points;
      const next = { ...cur, points };
      await callClientMethod(info, "setDynamicDpi", next);
      if (status.wlmouse) status.wlmouse.dynamicDpi = next;
      return;
    }
    case "wl.lcdEnabled":
      await callClientMethod(info, "setDongleScreenEnabled", Boolean(value));
      if (status.wlmouse?.dongleScreen) status.wlmouse.dongleScreen.enabled = Boolean(value);
      return;
    case "wl.lcdDefaultScreen":
      await callClientMethod(info, "setDongleDefaultScreen", String(value));
      if (status.wlmouse?.dongleScreen) status.wlmouse.dongleScreen.defaultScreen = String(value);
      return;
    case "wl.lcdDoubleTap":
      await callClientMethod(info, "setDongleDoubleTap", Boolean(value));
      if (status.wlmouse?.dongleScreen) status.wlmouse.dongleScreen.doubleTapEnabled = Boolean(value);
      return;
    case "wl.lcdUpload": {
      const items = Array.isArray(value) ? value : [];
      if (!items.length) return;
      const images = items.map((item: any) => ({
        width: Number(item.width) || 320,
        height: Number(item.height) || 170,
        format: item.format === "gif" ? "gif" : "rgb565",
        data: decodeBase64(String(item.base64 ?? "")),
      }));
      await callClientMethod(info, "uploadDongleImages", images);
      return;
    }
    case "wl.lcdDelete":
      await callClientMethod(info, "deleteDongleImages");
      return;
    case "gen.profile": return w.setProfile(info, Number(value));
    case "gen.powerMode": return callClientMethod(info, "setPowerMode", value);
    case "perf.sleep": return w.setSleepTimeout(info, Number(value));
    case "perf.motionSync": return w.setMotionSync(info, Boolean(value));
    case "perf.angleSnapping": return w.setAngleSnapping(info, Boolean(value));
    case "perf.angleTuning": await callClientMethod(info, "setAngleTuning", Math.round(Number(value))); status.angleTuning = Math.round(Number(value)); return;
    case "perf.rippleControl": return w.setRippleControl(info, Boolean(value));
    case "perf.performanceMode": return w.setPerformanceMode(info, Boolean(value));
    case "perf.dpiStage": return w.setActiveDpiStage(info, Number(value));
    case "perf.debounce": return w.setDebounceTime(info, Number(value));
    case "perf.lowPower": return w.setLowPowerThreshold(info, Number(value));
    case "perf.usbSpeed": return w.setUsbSpeed(info, value);
    case "perf.primaryButton": return w.setPrimaryButton(info, value);
    case "egg.slamclick": return w.setSlamclickFilter(info, value);
    case "egg.jitter": return w.setMotionJitterFilter(info, value);
    case "egg.spdt.left": return w.setSpdtMode(info, "left", value);
    case "egg.spdt.right": return w.setSpdtMode(info, "right", value);
    case "egg.cpiLevels": return w.setCpiLevels(info, Number(value));
    case "egg.pollingDivider": return w.setCustomPollingDivider(info, Number(value));
    case "nin.systemMode": return w.setNinjutsoSystemMode(info, value);
    case "nin.engine": return w.setNinjutsoOpticalEngine(info, value);
    case "nin.hyperclick": return w.setNinjutsoHyperClick(info, Boolean(value));
    case "nin.slamclick": return w.setNinjutsoSlamClick(info, value);
    case "fm.dongleLed": return w.setDongleLedMode(info, Number(value));
    case "fm.scrollMode": return w.setTournamentScrollMode(info, Number(value));
    case "fm.scrollTimeout": return w.setTournamentScrollTimeout(info, Number(value));
    case "perf.turboMode": {
      const next = Boolean(value);
      await callClientMethod(info, "setTurboMode", next);
      status.turboMode = next;
      return;
    }
    case "perf.longRangeMode": {
      const next = Boolean(value);
      await callClientMethod(info, "setLongRangeMode", next);
      status.longRangeMode = next;
      return;
    }
    case "tee.dpiLed": {
      const mode = Number(value);
      await w.setDpiLighting(info, mode, status.dpiLedBrightness ?? 5, status.dpiLedSpeed ?? 3);
      status.dpiLedMode = mode;
      return;
    }
    case "tee.dpiBrightness": {
      const brightness = Number(value);
      await w.setDpiLighting(info, status.dpiLedMode ?? 0, brightness, status.dpiLedSpeed ?? 3);
      status.dpiLedBrightness = brightness;
      return;
    }
    case "tee.dpiSpeed": {
      const speed = Number(value);
      await w.setDpiLighting(info, status.dpiLedMode ?? 0, status.dpiLedBrightness ?? 5, speed);
      status.dpiLedSpeed = speed;
      return;
    }
    case "tee.duration": return w.setPerformanceDuration(info, Number(value));
    case "pulsar.wheel": return w.setWheelAcceleration(info, Boolean(value));
    case "pulsar.profile": return w.setProfile(info, Number(value));
  }
  if (id.startsWith("lf.debounce.")) return callClientMethod(info, "setLunaFuryButtonDebounce", id.split(".")[2], Number(value));
  if (family === "razer" && kind === "fixed") return;
  if (family === "razer" && (kind === "key" || kind === "hskey")) {
    const isHypershift = kind === "hskey";
    const layer = isHypershift ? RAZER_HYPERSHIFT_LAYER : undefined;
    const { modifiers, usage } = parseShortcut(String(value));
    const label = await w.setKeyboardMapping(info, rest, { mods: modifiers, usage }, layer);
    if (isHypershift) {
      status.razerHypershiftMappings = { ...(status.razerHypershiftMappings ?? {}), [rest]: label };
    } else if (status.razerButtonMappings) {
      status.razerButtonMappings[rest] = label;
    }
    return label;
  }
  if (family === "razer" && (kind === "button" || kind === "hypershift")) {
    const next = String(value);
    const isHypershift = kind === "hypershift";
    const layer = isHypershift ? RAZER_HYPERSHIFT_LAYER : undefined;
    if (next.startsWith("key:")) {
      const [, modsStr, usageStr] = next.split(":");
      const label = await w.setKeyboardMapping(info, rest, { mods: Number(modsStr), usage: Number(usageStr) }, layer);
      if (isHypershift) {
        status.razerHypershiftMappings = { ...(status.razerHypershiftMappings ?? {}), [rest]: label };
      } else if (status.razerButtonMappings) {
        status.razerButtonMappings[rest] = label;
      }
      return label;
    }
    const allowed = razerOptionsList(status);
    if (!allowed.includes(next)) {
      const current = isHypershift ? status.razerHypershiftMappings?.[rest] : status.razerButtonMappings?.[rest];
      if (current === next) return;
      throw new Error(`"${next}" cannot be re-applied from this list.`);
    }
    const res = await w.setButtonMapping(info, rest as any, next, layer);
    if (isHypershift) {
      status.razerHypershiftMappings = { ...(status.razerHypershiftMappings ?? {}), [rest]: next };
    } else if (status.razerButtonMappings) {
      status.razerButtonMappings[rest] = next;
    }
    return res;
  }
  if (family === "egg" && kind === "button") return w.setButtonMapping(info, Number(rest), value);
  if (family === "egg" && kind === "debounce") return w.setMulticlickFilter(info, Number(rest), Number(value));
  throw new Error(`Unknown control ${id}`);
}

/** The lighting write DeviceLightingTab.applyAll does, from the edited fields. */
/** `zone` names one of `status.lightingZones`, or "*" for every zone that has the effect, single LEDs only if no other zone has it. */
export async function writeLighting(
  info: HidInterfaceInfo,
  status: any,
  edit: { zone?: string | null; mode: string; color?: string | null; color2?: string | null; speed?: number | null; brightness?: number | null },
) {
  const zones: any[] = status.lightingZones?.length ? status.lightingZones : status.lighting ? [status.lighting] : [];
  if (!zones.length) throw new Error("This device has no lighting controls.");
  if (edit.zone === "*") {
    const offers = zones.filter((z) => z.modes.includes(edit.mode));
    const whole = offers.filter((z) => z.hardwareZoneId == null);
    let last: any = null;
    for (const zone of whole.length ? whole : offers) last = await writeZoneLighting(info, zone, edit);
    if (!last) throw new Error(`No lighting zone offers ${edit.mode}.`);
    return { ...last, zone: "*", brightness: edit.brightness };
  }
  return writeZoneLighting(info, zones.find((z) => z.zone === edit.zone) ?? status.lighting ?? zones[0], edit);
}

export const profileLighting = (info: HidInterfaceInfo, lighting: any) =>
  info.vendorId === 0x1b1c && lighting.mode === "Off" ? { ...lighting, brightness: null } : lighting;

async function writeZoneLighting(
  info: HidInterfaceInfo,
  l: any,
  edit: { mode: string; color?: string | null; color2?: string | null; speed?: number | null; brightness?: number | null },
) {
  if (info.vendorId === 0x1532 && l.hardwareZoneId != null) throw new Error("Single LEDs of Razer mice are not supported yet.");
  const showColor = l.colorModes.includes(edit.mode);
  const showDual = l.dualColorModes.includes(edit.mode);
  const showSpeed = l.reactiveModes.includes(edit.mode);
  const brightness = edit.brightness ?? (l.mode === "Off" && l.brightness === 0 ? null : l.brightness);
  const goesOff = info.vendorId === 0x1b1c && edit.mode === "Off" && (l.mode !== "Off" || brightness === l.brightness);
  const payload = {
    zone: l.zone,
    ...(l.group ? { group: l.group } : {}),
    ...(l.hardwareZoneId != null ? { hardwareZoneId: l.hardwareZoneId } : {}),
    modes: l.modes,
    mode: edit.mode,
    color: showColor ? edit.color ?? l.color ?? "#ff0000" : null,
    color2: showDual ? edit.color2 ?? l.color2 ?? "#0000ff" : null,
    colorModes: l.colorModes,
    dualColorModes: l.dualColorModes,
    reactiveModes: l.reactiveModes,
    speeds: l.speeds,
    speed: showSpeed ? edit.speed ?? l.speed ?? 1 : null,
    ...(brightness != null && !goesOff ? { brightness } : {}),
    ...(l.brightnessLevels?.length ? { brightnessLevels: l.brightnessLevels } : {}),
    writeOnly: l.writeOnly,
  };
  const applied: any = (await w.setLighting(info, payload as any)) ?? payload;
  l.mode = edit.mode;
  l.brightness = applied.brightness ?? brightness;
  return applied;
}

const B64_LOOKUP = (() => {
  const table = new Uint8Array(128).fill(255);
  const chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  for (let i = 0; i < chars.length; i += 1) table[chars.charCodeAt(i)] = i;
  return table;
})();

function decodeBase64(input: string): Uint8Array {
  const clean = input.replace(/[^A-Za-z0-9+/]/g, "");
  const out = new Uint8Array(Math.floor((clean.length * 3) / 4));
  let pos = 0;
  for (let i = 0; i + 3 < clean.length; i += 4) {
    const a = B64_LOOKUP[clean.charCodeAt(i)]!;
    const b = B64_LOOKUP[clean.charCodeAt(i + 1)]!;
    const c = B64_LOOKUP[clean.charCodeAt(i + 2)]!;
    const d = B64_LOOKUP[clean.charCodeAt(i + 3)]!;
    out[pos++] = (a << 2) | (b >> 4);
    out[pos++] = ((b & 15) << 4) | (c >> 2);
    out[pos++] = ((c & 3) << 6) | d;
  }
  const rem = clean.length & 3;
  if (rem === 2) {
    const a = B64_LOOKUP[clean.charCodeAt(clean.length - 2)]!;
    const b = B64_LOOKUP[clean.charCodeAt(clean.length - 1)]!;
    out[pos++] = (a << 2) | (b >> 4);
  } else if (rem === 3) {
    const a = B64_LOOKUP[clean.charCodeAt(clean.length - 3)]!;
    const b = B64_LOOKUP[clean.charCodeAt(clean.length - 2)]!;
    const c = B64_LOOKUP[clean.charCodeAt(clean.length - 1)]!;
    out[pos++] = (a << 2) | (b >> 4);
    out[pos++] = ((b & 15) << 4) | (c >> 2);
  }
  return out.subarray(0, pos);
}
