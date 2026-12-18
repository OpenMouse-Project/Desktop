// On-board macros. The app edits one list of presses and releases; this turns
// it into what each brand's driver takes, and back where a macro can be read.
//
// LEOBOG is absent: its driver refuses uploads, as the slot to write to has not
// been worked out. None of these have been tried on the hardware concerned.

import { ATK_R1_BUTTONS, ATK_R1_MACRO_MOUSE_BUTTON, ATK_R1_MACRO_START_TYPES } from "@openmouse/protocol/atk";
import { XIAOMI_BUTTON_NAMES, XIAOMI_KEY_COMBOS } from "@openmouse/protocol/xiaomi";
import { callClientMethod } from "./generic-write";
import { hidUsage } from "./keys";
import { withLogitechClient } from "./native-hid/logitech-actions";
import type { HidInterfaceInfo } from "./native-hid/tauri-hid-device";

/** One press or release, and how long to wait with it. */
export interface MacroStep {
  /** A key name from the app's capture, `Ctrl` and the like, or `Mouse Left`. */
  key: string;
  down: boolean;
  delay: number;
}

interface Choice { value: number; label: string }

export interface MacroPanel {
  /** The slots a macro can be stored in; none where it belongs to a button. */
  slots: Choice[];
  /** The buttons a macro can be put on; none where that is a separate step. */
  buttons: Choice[];
  maxSteps: number;
  modifiers: boolean;
  mouse: boolean;
  readable: boolean;
  /** Said before saving, when saving does more than the one macro. */
  warning: string | null;
  note: string;
  takeover?: boolean;
  gameButtons?: Choice[];
  inline?: boolean;
}

type Chord = { key: number; modifiers: number; delayMs: number; holdMs: number; gapMs: number };

const MODIFIER_BITS: Record<string, number> = { Ctrl: 0x01, Shift: 0x02, Alt: 0x04, Win: 0x08 };
export const PAUSE = "Wait";
const OVERLAP = "This macro holds a key across another key, which the mouse can't store.";

export function stepsToChords(steps: MacroStep[]): Chord[] {
  const chords: Chord[] = [];
  let modifiers = 0;
  let pressed: { key: string; holdMs: number } | null = null;
  let waiting = 0;
  for (const step of steps) {
    if (step.key === PAUSE) {
      if (pressed) pressed.holdMs += step.delay;
      else waiting += step.delay;
      continue;
    }
    if (step.key.startsWith("Mouse ")) throw new Error("The mouse can't store mouse clicks in a macro.");
    const bit = MODIFIER_BITS[step.key];
    if (bit !== undefined) {
      if (pressed) throw new Error(OVERLAP);
      modifiers = step.down ? modifiers | bit : modifiers & ~bit;
      waiting += step.delay;
    } else if (step.down) {
      if (pressed) throw new Error(OVERLAP);
      pressed = { key: step.key, holdMs: step.delay };
    } else {
      if (pressed?.key !== step.key) throw new Error(OVERLAP);
      chords.push({ key: hidUsage(step.key), modifiers, delayMs: waiting, holdMs: pressed.holdMs, gapMs: step.delay });
      pressed = null;
      waiting = 0;
    }
  }
  if (pressed) throw new Error(OVERLAP);
  const last = chords.at(-1);
  if (last) last.gapMs += waiting;
  return chords;
}

const HOST_SIDE_BUTTONS: Choice[] = [{ value: 0x08, label: "Back" }, { value: 0x10, label: "Forward" }];

function logitechPanel(status: any): MacroPanel {
  const controls: any[] = Array.isArray(status.logitechButtons) ? status.logitechButtons : [];
  const divertable = controls
    .filter((c) => (c.flags & 0x20) !== 0 && !c.virtual)
    .map((c): Choice => ({ value: c.controlId, label: c.name }));
  const gameButtons = divertable.length ? divertable : status.onboardProfileFormat?.supported === true ? HOST_SIDE_BUTTONS : [];
  const base = { slots: [], modifiers: true, mouse: false, readable: true, warning: null, gameButtons, inline: true };
  const onboard = status.logitechMacroSupport as { sectorSize: number; buttonCount: number } | undefined;
  if (onboard) {
    return {
      ...base, readable: false, takeover: false, note: "Stored on the mouse.",
      buttons: numbered(onboard.buttonCount, "Button").slice(2),
      maxSteps: Math.floor((onboard.sectorSize - 4) / 12) * 2,
    };
  }
  const buttons = gameButtons;
  if (!buttons.length) return { ...base, readable: false, buttons: [], maxSteps: 0, note: "This mouse can't run macros." };
  return { ...base, buttons, maxSteps: 64, takeover: true, note: "Plays while OpenMouse is running." };
}

async function logitechMacroOp(info: HidInterfaceInfo, status: any, op: string, args: any): Promise<unknown> {
  const panel = logitechPanel(status);
  if (panel.takeover || !panel.buttons.length) throw new Error("OpenMouse keeps this mouse's macros itself.");
  if (op === "read") return [];
  if (op !== "save") throw new Error(`Unknown macro operation ${op}`);
  const entry = onboardMacroEntry(args, panel.maxSteps);
  if (!panel.buttons.some((b) => b.value === entry.button)) throw new Error("That button can't hold a macro.");
  await withLogitechClient(info, "writeActiveProfile", (client: any) => client.writeActiveProfile({ sector: args.sector, buttonMacros: [entry] }));
  return true;
}

const KINDS = ["once", "hold", "toggle", "sequence"] as const;

export function onboardMacroEntry(args: any, maxSteps: number) {
  const kind: (typeof KINDS)[number] = KINDS.includes(args.kind) ? args.kind : "once";
  const steps = (args.steps ?? []) as MacroStep[];
  const release = kind === "sequence" ? ((args.release ?? []) as MacroStep[]) : [];
  if (kind === "sequence" && (args.hold ?? []).length) throw new Error("This mouse can't store a While holding part yet. Leave it empty.");
  if (!steps.length && !release.length) throw new Error("Record at least one key first.");
  if ([...steps, ...release].filter((step) => step.key !== PAUSE).length > maxSteps) throw new Error(`A macro holds at most ${maxSteps} steps.`);
  const chords = steps.length ? stepsToChords(steps) : [];
  const after = release.length ? stepsToChords(release) : [];
  if (!chords.length && !after.length) throw new Error("A macro stored on the mouse needs a key besides Ctrl, Shift, Alt or Win.");
  return { layer: "primary" as const, button: Number(args.button) || 0, kind, steps: chords, release: after };
}

export const MODIFIERS: Record<string, number> = { Ctrl: 0xe0, Shift: 0xe1, Alt: 0xe2, Win: 0xe3 };
const MOUSE = ["Left", "Right", "Middle", "Back", "Forward"];
export const numbered = (count: number, word: string): Choice[] =>
  Array.from({ length: count }, (_, i) => ({ value: i, label: `${word} ${i + 1}` }));
export const nameOf = (usage: number): string => {
  const modifier = Object.keys(MODIFIERS).find((k) => MODIFIERS[k] === usage || MODIFIERS[k]! + 4 === usage);
  if (modifier) return modifier;
  const candidates = [..."ABCDEFGHIJKLMNOPQRSTUVWXYZ1234567890", ...Array.from({ length: 24 }, (_, i) => `F${i + 1}`),
    "Enter", "Escape", "Backspace", "Tab", "Space", "Minus", "Equal", "BracketLeft", "BracketRight", "Backslash",
    "Semicolon", "Quote", "Backquote", "Comma", "Period", "Slash", "CapsLock", "PrintScreen", "ScrollLock", "Pause",
    "Insert", "Home", "PageUp", "Delete", "End", "PageDown", "ArrowRight", "ArrowLeft", "ArrowDown", "ArrowUp", "NumLock", "IntlBackslash"];
  const found = candidates.find((name) => hidUsage(name) === usage);
  if (!found) throw new Error("This macro uses a key the app can't show, so it is left as it is.");
  return found;
};

export function waitsBefore(steps: MacroStep[]): MacroStep[] {
  const events: MacroStep[] = [];
  let waiting = 0;
  for (const step of steps) {
    if (step.key !== PAUSE) {
      events.push({ ...step, delay: waiting });
      waiting = 0;
    }
    waiting += step.delay;
  }
  return events;
}

export function waitsAfter(events: MacroStep[]): MacroStep[] {
  const first = events[0]?.delay ?? 0;
  const steps = events.map((event, i) => ({ ...event, delay: events[i + 1]?.delay ?? 0 }));
  return first > 0 ? [{ key: PAUSE, down: false, delay: first }, ...steps] : steps;
}

interface Brand {
  method: string;
  order?: (steps: MacroStep[]) => MacroStep[];
  panel: () => MacroPanel;
  read?: (info: HidInterfaceInfo, slot: number) => Promise<MacroStep[]>;
  write: (info: HidInterfaceInfo, slot: number, button: number, steps: MacroStep[]) => Promise<unknown>;
}

const BRANDS: Record<string, Brand> = {
  WallhackMouseHidClient: {
    method: "setMacroSlot",
    order: waitsBefore,
    panel: () => ({
      slots: numbered(4, "Macro"), buttons: [], maxSteps: 30, modifiers: true, mouse: true, readable: true, warning: null,
      note: "Put a macro on a button by choosing it in the button list above. Needs mouse firmware 57 or newer.",
    }),
    read: async (info, slot) => {
      const slots = (await callClientMethod(info, "getMacros")) as any[];
      return waitsAfter((slots?.[slot] ?? []).map((step: any): MacroStep => {
        const event = step.event;
        if (event.type === "keyDown" || event.type === "keyUp") {
          return { key: nameOf(event.hidUsage), down: event.type === "keyDown", delay: step.delayMs };
        }
        if (event.type === "buttonDown" || event.type === "buttonUp") {
          const name = event.button.charAt(0).toUpperCase() + event.button.slice(1);
          return { key: `Mouse ${name}`, down: event.type === "buttonDown", delay: step.delayMs };
        }
        throw new Error("This macro scrolls or moves the pointer, which the app can't edit.");
      }));
    },
    write: (info, slot, _button, steps) =>
      steps.length === 0
        ? callClientMethod(info, "clearMacroSlot", slot)
        : callClientMethod(info, "setMacroSlot", slot, steps.map((s) => ({
          delayMs: s.delay,
          event: s.key.startsWith("Mouse ")
            ? { type: s.down ? "buttonDown" : "buttonUp", button: s.key.slice(6).toLowerCase() }
            : { type: s.down ? "keyDown" : "keyUp", hidUsage: MODIFIERS[s.key] ?? hidUsage(s.key) },
        }))),
  },
  AtkHidClient: {
    method: "setR1ButtonMacro",
    panel: () => ({
      slots: numbered(12, "Macro"),
      buttons: (ATK_R1_BUTTONS as readonly { label: string }[]).map((b, value) => ({ value, label: b.label })),
      maxSteps: 70, modifiers: false, mouse: true, readable: true, warning: null,
      note: "Saving stores the macro and puts it on the chosen button, to run once. Gaps shorter than 20 ms become 20 ms.",
    }),
    read: async (info, slot) => {
      const steps = (await callClientMethod(info, "readR1ButtonMacro", slot)) as any[];
      return (steps ?? []).map((s): MacroStep => {
        const down = String(s.kind).endsWith("down");
        if (String(s.kind).startsWith("mouse")) {
          const bit = Object.entries(ATK_R1_MACRO_MOUSE_BUTTON as Record<string, number>).find(([, v]) => v === s.keyCode);
          if (!bit) throw new Error("This macro uses a button the app can't show.");
          return { key: `Mouse ${bit[0].charAt(0).toUpperCase()}${bit[0].slice(1)}`, down, delay: s.holdTime };
        }
        if (String(s.kind).startsWith("wheel")) throw new Error("This macro scrolls, which the app can't edit.");
        return { key: nameOf(s.keyCode), down, delay: s.holdTime };
      });
    },
    write: (info, slot, button, steps) =>
      callClientMethod(info, "setR1ButtonMacro", button, steps.map((s) => (s.key.startsWith("Mouse ")
        ? { kind: s.down ? "mouse-down" : "mouse-up", keyCode: (ATK_R1_MACRO_MOUSE_BUTTON as any)[s.key.slice(6).toLowerCase()], holdTime: s.delay }
        : { kind: s.down ? "key-down" : "key-up", keyCode: hidUsage(s.key), holdTime: s.delay })),
      { startType: ATK_R1_MACRO_START_TYPES.loopCount, runCount: 1, macroId: slot }),
  },
  XiaomiHidClient: {
    method: "setMacro",
    order: (steps) => waitsBefore(foldPauses(steps)),
    panel: () => ({
      slots: [],
      buttons: (XIAOMI_BUTTON_NAMES as readonly string[]).map((label, value) => ({ value, label })).filter((b) => b.value > 0),
      maxSteps: 56, modifiers: false, mouse: false, readable: true, warning: null,
      note: "A macro belongs to a button: saving replaces what that button did.",
    }),
    read: async (info, button) => {
      const events = (await callClientMethod(info, "readMacro", button)) as any[];
      // 0 is a press on the wire, 1 a release.
      return waitsAfter((events ?? []).map((e): MacroStep => ({ key: nameOf(e.key), down: e.state === 0, delay: e.delayMs })))
        .filter((step) => step.key !== PAUSE);
    },
    write: (info, _slot, button, steps) =>
      callClientMethod(info, "setMacro", button, XIAOMI_KEY_COMBOS.MACROS_WITH_DELAY,
        steps.map((s) => ({ key: hidUsage(s.key), state: s.down ? 0 : 1, delayMs: s.delay }))),
  },
  KsnakeHidClient: {
    method: "setMacros",
    panel: () => ({
      slots: numbered(32, "Macro"), buttons: [], maxSteps: 200, modifiers: false, mouse: false, readable: false,
      warning: "The mouse can't report its macros, so saving erases every macro except this one.",
      note: "Put a macro on a button by choosing it in the button list above.",
    }),
    // Slots are written together: the earlier ones are sent empty.
    write: (info, slot, _button, steps) =>
      callClientMethod(info, "setMacros", Array.from({ length: slot + 1 }, (_, i) => ({
        steps: i === slot ? steps.map((s) => ({ type: 2, action: s.down ? 1 : 2, delayMs: s.delay, code: hidUsage(s.key) })) : [],
      }))),
  },
  WLMouseHidClient: {
    method: "writeMacro",
    panel: () => ({
      slots: numbered(4, "Macro"), buttons: [], maxSteps: 64, modifiers: true, mouse: true, readable: true, warning: null,
      note: "Put a macro on a button by choosing Macro 1–4 in the Buttons tab. Save an empty list to delete a slot.",
    }),
    read: async (info, slot) => {
      const macro = (await callClientMethod(info, "readMacro", slot + 1)) as { events?: any[] } | null;
      const events = macro?.events ?? [];
      const out: MacroStep[] = [];
      for (const ev of events) {
        if (ev.type === "delay") {
          if (out.length) out[out.length - 1]!.delay += Number(ev.ms) || 0;
          continue;
        }
        if (ev.type === "keyDown" || ev.type === "keyUp") {
          out.push({ key: nameOf(Number(ev.keyCode)), down: ev.type === "keyDown", delay: 0 });
        } else if (ev.type === "mouseDown" || ev.type === "mouseUp") {
          out.push({ key: `Mouse ${ev.button}`, down: ev.type === "mouseDown", delay: 0 });
        }
      }
      return out;
    },
    write: (info, slot, _button, steps) => {
      if (steps.length === 0) return callClientMethod(info, "deleteMacro", slot + 1);
      const events: any[] = [];
      for (const s of steps) {
        if (s.key.startsWith("Mouse ")) {
          events.push({ type: s.down ? "mouseDown" : "mouseUp", button: s.key.slice(6) });
        } else if (s.key in MODIFIERS) {
          events.push({ type: s.down ? "keyDown" : "keyUp", keyCode: MODIFIERS[s.key]!, modifier: true });
        } else {
          events.push({ type: s.down ? "keyDown" : "keyUp", keyCode: hidUsage(s.key) });
        }
        if (s.delay > 0) events.push({ type: "delay", ms: s.delay });
      }
      return callClientMethod(info, "writeMacro", slot + 1, events);
    },
  },
};

export function macroPanel(status: any): MacroPanel | null {
  if (status.driverName === "LogitechHidppClient") return logitechPanel(status);
  if (status.driverName === "WLMouseHidClient") {
    return status.wlmouse?.macroSlots ? BRANDS.WLMouseHidClient!.panel() : null;
  }
  const brand = BRANDS[status.driverName];
  return brand && (status.methods ?? []).includes(brand.method) ? brand.panel() : null;
}

function brandOf(status: any): Brand {
  const brand = BRANDS[status.driverName];
  if (!brand) throw new Error("This mouse has no macros the app can edit.");
  return brand;
}

/** `read` the macro in a slot (or on a button), or `save` one. */
export function foldPauses(steps: MacroStep[]): MacroStep[] {
  const out: MacroStep[] = [];
  for (const step of steps) {
    if (step.key !== PAUSE) {
      out.push({ ...step });
      continue;
    }
    const last = out.at(-1);
    if (!last) throw new Error("This mouse can't wait before the first key.");
    last.delay += step.delay;
  }
  return out;
}

export async function macroOp(info: HidInterfaceInfo, status: any, op: string, args: any): Promise<unknown> {
  if (status.driverName === "LogitechHidppClient") return logitechMacroOp(info, status, op, args);
  const brand = brandOf(status);
  const panel = brand.panel();
  const slot = Number(args.slot) || 0;
  const button = Number(args.button) || 0;
  if (op === "read") {
    if (!brand.read) return [];
    return brand.read(info, panel.slots.length ? slot : button);
  }
  if (op !== "save") throw new Error(`Unknown macro operation ${op}`);
  const recorded = args.steps as MacroStep[];
  const steps = (brand.order ?? foldPauses)(recorded);
  if (steps.length > panel.maxSteps) throw new Error(`A macro holds at most ${panel.maxSteps} steps.`);
  if (steps.length === 0 && (recorded.length > 0 || status.driverName !== "WallhackMouseHidClient" && status.driverName !== "WLMouseHidClient")) {
    throw new Error("Record at least one key first.");
  }
  for (const step of steps) {
    if (!Number.isInteger(step.delay) || step.delay < 0 || step.delay > 65535) throw new Error("A delay must be 0 to 65535 ms.");
    if (step.key in MODIFIERS && !panel.modifiers) throw new Error("This mouse's macros can't hold Ctrl, Shift, Alt or Win.");
    if (step.key.startsWith("Mouse ") && (!panel.mouse || !MOUSE.includes(step.key.slice(6)))) {
      throw new Error("This mouse's macros can't click that button.");
    }
  }
  await brand.write(info, slot, button, steps);
  return true;
}
