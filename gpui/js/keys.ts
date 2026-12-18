// Keyboard keys by the names the app's key capture reports, as USB HID usages.

const NAMED: Record<string, number> = {
  Enter: 0x28, Escape: 0x29, Backspace: 0x2a, Tab: 0x2b, Space: 0x2c, Minus: 0x2d, Equal: 0x2e,
  BracketLeft: 0x2f, BracketRight: 0x30, Backslash: 0x31, Semicolon: 0x33, Quote: 0x34, Backquote: 0x35,
  Comma: 0x36, Period: 0x37, Slash: 0x38, CapsLock: 0x39, PrintScreen: 0x46, ScrollLock: 0x47, Pause: 0x48,
  Insert: 0x49, Home: 0x4a, PageUp: 0x4b, Delete: 0x4c, End: 0x4d, PageDown: 0x4e,
  ArrowRight: 0x4f, ArrowLeft: 0x50, ArrowDown: 0x51, ArrowUp: 0x52, NumLock: 0x53,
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

/** Modifier names, with their bit in a HID modifier byte (left-hand keys). */
export const MODIFIER_BITS: Record<string, number> = { Ctrl: 0x01, Shift: 0x02, Alt: 0x04, Win: 0x08 };

/** `Keyboard: Ctrl+Shift+A` as a modifier byte and a key usage. */
/** A modifier key pressed alone: the HID usage a real Ctrl/Shift/Alt sends. */
const MODIFIER_USAGE: Record<string, number> = { Ctrl: 0xe0, Shift: 0xe1, Alt: 0xe2, Meta: 0xe3, Win: 0xe3 };

export function parseShortcut(text: string): { modifiers: number; usage: number } {
  const parts = text.replace(/^Keyboard: /, "").split("+");
  const key = parts.pop()!;
  // "Keyboard: Ctrl" — a button that sends the modifier itself, no key.
  if (parts.length === 0 && MODIFIER_USAGE[key] !== undefined) return { modifiers: 0, usage: MODIFIER_USAGE[key] };
  const modifiers = parts.reduce((bits, name) => {
    const bit = MODIFIER_BITS[name];
    if (bit === undefined) throw new Error(`Unknown modifier ${name}.`);
    return bits | bit;
  }, 0);
  return { modifiers, usage: hidUsage(key) };
}
