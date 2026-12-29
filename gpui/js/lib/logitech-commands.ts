// What a Logitech onboard-profile button can be set to, grouped as the web app's
// button map groups it (openmouse src/features/buttons/logitech-commands.ts).
//
// A command travels between the page and the driver as one string: an action
// name ("Back"), a shortcut in the key capture's own form ("Keyboard: Ctrl+C"),
// or a media key ("Media: 233", a consumer usage).

import { LOGITECH_BUTTON_ACTIONS, type LogitechButtonAction, type LogitechButtonBinding } from "@openmouse/protocol/drivers/logitech/onboard-profiles";
import { MODIFIER_BITS, parseShortcut } from "../keys";

export interface CommandSection {
  title: string;
  options: { value: string; label: string }[];
}

const KEY = "Keyboard: ";
const MEDIA = "Media: ";

const shortcut = (label: string, keys: string) => ({ value: KEY + keys, label: `${label}  ${keys}` });
const key = (keys: string) => ({ value: KEY + keys, label: keys });
const media = (label: string, usage: number) => ({ value: `${MEDIA}${usage}`, label });
const actions = (...names: string[]) =>
  names
    .filter((name) => (LOGITECH_BUTTON_ACTIONS as readonly string[]).includes(name))
    .map((name) => ({ value: name, label: name }));

export const LOGITECH_COMMANDS: readonly CommandSection[] = [
  { title: "Mouse", options: actions("Left click", "Right click", "Middle click", "Back", "Forward", "Tilt left", "Tilt right", "Scroll up", "Scroll down", "Disabled") },
  { title: "DPI", options: actions("Next DPI", "Previous DPI", "Cycle DPI", "Default DPI", "DPI Shift") },
  { title: "Profiles", options: actions("Next profile", "Previous profile", "Cycle profiles", "G-Shift", "Toggle performance mode", "Host button", "Battery indicator") },
  {
    title: "Editing",
    options: [
      shortcut("Copy", "Ctrl+C"), shortcut("Paste", "Ctrl+V"), shortcut("Cut", "Ctrl+X"), shortcut("Undo", "Ctrl+Z"),
      shortcut("Redo", "Ctrl+Y"), shortcut("Select all", "Ctrl+A"), shortcut("Save", "Ctrl+S"), shortcut("Open", "Ctrl+O"),
      shortcut("New", "Ctrl+N"),
    ],
  },
  {
    title: "Browser",
    options: [
      shortcut("New tab", "Ctrl+T"), shortcut("Close tab", "Ctrl+W"), shortcut("Next tab", "Ctrl+Tab"),
      shortcut("Previous tab", "Ctrl+Shift+Tab"), shortcut("Zoom in", "Ctrl+Equal"), shortcut("Zoom out", "Ctrl+Minus"),
      shortcut("Zoom reset", "Ctrl+0"), shortcut("Reload", "F5"), shortcut("Page back", "Alt+ArrowLeft"),
      shortcut("Page forward", "Alt+ArrowRight"),
    ],
  },
  {
    title: "Media",
    options: [
      media("Volume up", 233), media("Volume down", 234), media("Mute", 226),
      media("Play / pause", 205), media("Next track", 181), media("Previous track", 182),
    ],
  },
  {
    // Every key, pickable without pressing it: F13-F24 can't be recorded from
    // most keyboards, and push-to-talk users bind them. F5 and Print Screen are
    // offered above as Reload and Print screen.
    title: "Keys",
    options: [
      ...[1, 2, 3, 4, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24].map((n) => key(`F${n}`)),
      ...["Enter", "Escape", "Tab", "Space", "Backspace", "Delete", "Insert", "Home", "End", "PageUp", "PageDown",
        "ScrollLock", "Pause", "ArrowLeft", "ArrowRight", "ArrowDown", "ArrowUp"].map(key),
    ],
  },
  {
    title: "System",
    options: [
      shortcut("Task manager", "Ctrl+Shift+Escape"), shortcut("Close window", "Alt+F4"), shortcut("Show desktop", "Win+D"),
      shortcut("Screenshot", "Shift+Win+S"), shortcut("Lock screen", "Win+L"), shortcut("Print screen", "PrintScreen"),
    ],
  },
];

/** The command string for a page value, as the driver's binding. */
export function bindingFor(value: string): LogitechButtonBinding {
  if (value.startsWith(KEY)) {
    const keys = value.slice(KEY.length).split("+");
    if (keys.every((k) => k in MODIFIER_BITS)) {
      return { kind: "keyboard", key: 0, modifiers: keys.reduce((bits, k) => bits | MODIFIER_BITS[k], 0) };
    }
    const { modifiers, usage } = parseShortcut(value);
    return { kind: "keyboard", key: usage, modifiers };
  }
  if (value.startsWith(MEDIA)) return { kind: "consumer", usage: Number(value.slice(MEDIA.length)) };
  if ((LOGITECH_BUTTON_ACTIONS as readonly string[]).includes(value)) return { kind: "action", action: value as LogitechButtonAction };
  throw new Error(`Unknown button command ${value}.`);
}

const NAMES = new Map<number, string>([
  ...Array.from({ length: 26 }, (_, i): [number, string] => [0x04 + i, String.fromCharCode(65 + i)]),
  ...Array.from({ length: 9 }, (_, i): [number, string] => [0x1e + i, String(i + 1)]),
  [0x27, "0"],
  ...Array.from({ length: 12 }, (_, i): [number, string] => [0x3a + i, `F${i + 1}`]),
  ...Array.from({ length: 12 }, (_, i): [number, string] => [0x68 + i, `F${i + 13}`]),
  ...Object.entries({
    Enter: 0x28, Escape: 0x29, Backspace: 0x2a, Tab: 0x2b, Space: 0x2c, Minus: 0x2d, Equal: 0x2e, BracketLeft: 0x2f,
    BracketRight: 0x30, Backslash: 0x31, Semicolon: 0x33, Quote: 0x34, Backquote: 0x35, Comma: 0x36, Period: 0x37,
    Slash: 0x38, CapsLock: 0x39, PrintScreen: 0x46, ScrollLock: 0x47, Pause: 0x48, Insert: 0x49, Home: 0x4a,
    PageUp: 0x4b, Delete: 0x4c, End: 0x4d, PageDown: 0x4e, ArrowRight: 0x4f, ArrowLeft: 0x50, ArrowDown: 0x51,
    ArrowUp: 0x52, NumLock: 0x53, IntlBackslash: 0x64,
  }).map(([name, usage]): [number, string] => [usage, name]),
]);

/**
 * A stored assignment as a page value. `raw` is the 4-byte record: a shortcut is
 * 80 02 <modifiers> <key>, a media key 80 03 <usage hi> <usage lo>, a macro
 * 00 <sector> 00 00. Anything else stays "Custom".
 */
export function commandFor(action: string, raw: readonly number[]): string {
  if (action !== "Custom") return action;
  if (raw[0] === 0x80 && raw[1] === 0x02) {
    const alone = (raw[3] ?? 0) === 0 && ((raw[2] ?? 0) & 0x0f) !== 0;
    const name = alone ? "" : NAMES.get(raw[3] ?? 0);
    // Right-hand modifiers (0x10-0x80) have no name here; showing the key
    // without them would be wrong, and saving it back would drop them.
    if ((!name && !alone) || ((raw[2] ?? 0) & 0xf0) !== 0) return "Custom";
    // Canonical left-hand names only: Meta is an input alias for Win.
    const held = ["Ctrl", "Shift", "Alt", "Win"].filter((mod) => ((raw[2] ?? 0) & (MODIFIER_BITS[mod] ?? 0)) !== 0);
    return KEY + (alone ? held : [...held, name]).join("+");
  }
  if (raw[0] === 0x80 && raw[1] === 0x03) return `${MEDIA}${((raw[2] ?? 0) << 8) | (raw[3] ?? 0)}`;
  if (raw[0] === 0x00 && ((raw[1] ?? 0) > 0 || (raw[2] ?? 0) > 0)) return "Macro";
  return "Custom";
}
