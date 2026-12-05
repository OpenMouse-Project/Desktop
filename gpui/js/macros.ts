// On-board macros. The app edits one list of presses and releases; this turns
// it into what each brand's driver takes, and back where a macro can be read.
//
// LEOBOG is absent: its driver refuses uploads, as the slot to write to has not
// been worked out. None of these have been tried on the hardware concerned.

import { ATK_R1_BUTTONS, ATK_R1_MACRO_MOUSE_BUTTON, ATK_R1_MACRO_START_TYPES } from "@openmouse/protocol/atk";
import { XIAOMI_BUTTON_NAMES, XIAOMI_KEY_COMBOS } from "@openmouse/protocol/xiaomi";
import { callClientMethod } from "./generic-write";
import { hidUsage } from "./keys";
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
    "Insert", "Home", "PageUp", "Delete", "End", "PageDown", "ArrowRight", "ArrowLeft", "ArrowDown", "ArrowUp", "NumLock"];
  const found = candidates.find((name) => hidUsage(name) === usage);
  if (!found) throw new Error("This macro uses a key the app can't show, so it is left as it is.");
  return found;
};

interface Brand {
  method: string;
  panel: () => MacroPanel;
  read?: (info: HidInterfaceInfo, slot: number) => Promise<MacroStep[]>;
  write: (info: HidInterfaceInfo, slot: number, button: number, steps: MacroStep[]) => Promise<unknown>;
}

const BRANDS: Record<string, Brand> = {
  WallhackMouseHidClient: {
    method: "setMacroSlot",
    panel: () => ({
      slots: numbered(4, "Macro"), buttons: [], maxSteps: 30, modifiers: true, mouse: true, readable: true, warning: null,
      note: "Put a macro on a button by choosing it in the button list above. Needs mouse firmware 57 or newer.",
    }),
    read: async (info, slot) => {
      const slots = (await callClientMethod(info, "getMacros")) as any[];
      return (slots?.[slot] ?? []).map((step: any): MacroStep => {
        const event = step.event;
        if (event.type === "keyDown" || event.type === "keyUp") {
          return { key: nameOf(event.hidUsage), down: event.type === "keyDown", delay: step.delayMs };
        }
        if (event.type === "buttonDown" || event.type === "buttonUp") {
          const name = event.button.charAt(0).toUpperCase() + event.button.slice(1);
          return { key: `Mouse ${name}`, down: event.type === "buttonDown", delay: step.delayMs };
        }
        throw new Error("This macro scrolls or moves the pointer, which the app can't edit.");
      });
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
    panel: () => ({
      slots: [],
      buttons: (XIAOMI_BUTTON_NAMES as readonly string[]).map((label, value) => ({ value, label })).filter((b) => b.value > 0),
      maxSteps: 56, modifiers: false, mouse: false, readable: true, warning: null,
      note: "A macro belongs to a button: saving replaces what that button did.",
    }),
    read: async (info, button) => {
      const events = (await callClientMethod(info, "readMacro", button)) as any[];
      // 0 is a press on the wire, 1 a release.
      return (events ?? []).map((e): MacroStep => ({ key: nameOf(e.key), down: e.state === 0, delay: e.delayMs }));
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
export async function macroOp(info: HidInterfaceInfo, status: any, op: string, args: any): Promise<unknown> {
  const brand = brandOf(status);
  const panel = brand.panel();
  const slot = Number(args.slot) || 0;
  const button = Number(args.button) || 0;
  if (op === "read") {
    if (!brand.read) return [];
    return brand.read(info, panel.slots.length ? slot : button);
  }
  if (op !== "save") throw new Error(`Unknown macro operation ${op}`);
  const steps = args.steps as MacroStep[];
  if (steps.length > panel.maxSteps) throw new Error(`A macro holds at most ${panel.maxSteps} steps.`);
  if (steps.length === 0 && status.driverName !== "WallhackMouseHidClient" && status.driverName !== "WLMouseHidClient") {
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
