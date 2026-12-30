// Keyboard keys by the names the app's key capture reports, as USB HID usages.

const NUMPAD_OPERATORS = [["Divide", "/"], ["Multiply", "*"], ["Subtract", "-"], ["Add", "+"], ["Enter", "Enter"]];

export const NUMPAD: readonly { name: string; label: string; usage: number }[] = [
  ...[..."1234567890"].map((digit, i) => ({ name: `Numpad${digit}`, label: `Numpad ${digit}`, usage: 0x59 + i })),
  ...NUMPAD_OPERATORS.map(([name, sign], i) => ({ name: `Numpad${name}`, label: `Numpad ${sign}`, usage: 0x54 + i })),
  { name: "NumpadDecimal", label: "Numpad .", usage: 0x63 },
];

export const NAMED: Record<string, number> = {
  Enter: 0x28, Escape: 0x29, Backspace: 0x2a, Tab: 0x2b, Space: 0x2c, Minus: 0x2d, Equal: 0x2e,
  BracketLeft: 0x2f, BracketRight: 0x30, Backslash: 0x31, Semicolon: 0x33, Quote: 0x34, Backquote: 0x35,
  Comma: 0x36, Period: 0x37, Slash: 0x38, CapsLock: 0x39, PrintScreen: 0x46, ScrollLock: 0x47, Pause: 0x48,
  Insert: 0x49, Home: 0x4a, PageUp: 0x4b, Delete: 0x4c, End: 0x4d, PageDown: 0x4e,
  ArrowRight: 0x4f, ArrowLeft: 0x50, ArrowDown: 0x51, ArrowUp: 0x52, NumLock: 0x53, IntlBackslash: 0x64,
  ...Object.fromEntries(NUMPAD.map(({ name, usage }) => [name, usage])),
};

export function hidUsage(name: string): number {
  if (/^[A-Z]$/.test(name)) return 0x04 + name.charCodeAt(0) - 65;
  if (/^[1-9]$/.test(name)) return 0x1e + Number(name) - 1;
  if (name === "0") return 0x27;
  const f = /^F(\d+)$/.exec(name);
  if (f) {
    const n = Number(f[1]);
    if (n >= 1 && n <= 12) return 0x3a + n - 1;
    if (n >= 13 && n <= 24) return 0x68 + n - 13;
  }
  const named = NAMED[name];
  if (named === undefined) throw new Error(`The key ${name} can't be used here.`);
  return named;
}

/** Modifier names, with their bit in a HID modifier byte (left-hand keys, plus right-hand aliases). */
export const MODIFIER_BITS: Record<string, number> = {
  Ctrl: 0x01, Shift: 0x02, Alt: 0x04, Win: 0x08, Meta: 0x08,
  RCtrl: 0x10, RShift: 0x20, RAlt: 0x40, RMeta: 0x80,
};

/** `Keyboard: Ctrl+Shift+A` as a modifier byte and a key usage. */
export function parseShortcut(text: string): { modifiers: number; usage: number } {
  const parts = text.replace(/^Keyboard: /, "").split("+");
  const key = parts.pop()!;
  const modifiers = parts.reduce((bits, name) => {
    const bit = MODIFIER_BITS[name];
    if (bit === undefined) throw new Error(`Unknown modifier ${name}.`);
    return bits | bit;
  }, 0);
  return { modifiers, usage: hidUsage(key) };
}

export function isShortcut(text: string): boolean {
  try {
    parseShortcut(text);
    return true;
  } catch {
    return false;
  }
}
