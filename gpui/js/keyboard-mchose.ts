// Backlight for MCHOSE keyboards: effect, brightness, speed, direction and
// colour of the active profile. Every change is read back by the driver before
// it is reported as made, and settings live on the keyboard at once.
//
// Only the main backlight is edited. A light box (side zone) is carried through
// untouched.

import { MCHOSE_LIGHT_OFF, MCHOSE_SPEED_MAX, mchoseLayoutFromDefaults, mchoseModel, type MchoseLighting } from "@openmouse/keyboard-protocol/mchose";

export const MCHOSE_FEATURES = { actuation: false, remap: false, lighting: true };

/**
 * What an effect's direction switch does, from sampling the live colours of an
 * Ace 68 V2 III: the first name is the keyboard's value 0, the second its
 * value 1. The spin has no direction that reads clearly from the colours
 * alone, so it is only called forward and reverse.
 */
const DIRECTIONS: Record<number, [string, string]> = {
  6: ["Left to right", "Right to left"],
  7: ["Top to bottom", "Bottom to top"],
  8: ["Outward", "Inward"],
  10: ["Forward", "Reverse"],
};

/** "Constant on", the effect a board returns to when it is switched on without a remembered one. */
const DEFAULT_EFFECT = 3;
/** The effect before the backlight was switched off, so switching it on again restores it. */
let beforeOff = DEFAULT_EFFECT;

const byte = (value: unknown): value is number => Number.isInteger(value) && (value as number) >= 0 && (value as number) <= 255;

async function load(client: any) {
  const model = mchoseModel(client.device.productId);
  if (!model) throw new Error("This MCHOSE keyboard has no lighting description.");
  const { activeProfile } = await client.readBase();
  const lighting: MchoseLighting = await client.readLighting(activeProfile);
  return { profile: activeProfile as number, lighting, model };
}

function describe(lighting: MchoseLighting, effects: readonly { value: number; name: string; speed: boolean; direction: boolean; color: boolean }[]) {
  const { main } = lighting;
  const on = main.effect !== MCHOSE_LIGHT_OFF;
  if (on) beforeOff = main.effect;
  return {
    on,
    effect: on ? main.effect : beforeOff,
    brightness: main.brightness,
    speed: main.speed,
    speedMax: MCHOSE_SPEED_MAX,
    direction: main.direction,
    rainbow: main.rainbow,
    rgb: [main.color.r, main.color.g, main.color.b],
    effects: effects.map((e) => ({
      value: e.value,
      name: e.name,
      speed: e.speed,
      direction: e.direction,
      colour: e.color,
      directions: e.direction ? DIRECTIONS[e.value] ?? ["Forward", "Reverse"] : null,
    })),
  };
}

async function readLights(client: any) {
  const { lighting, model } = await load(client);
  return describe(lighting, model.effects.main);
}

async function setLights(client: any, wanted: any) {
  const { profile, lighting, model } = await load(client);
  const known = model.effects.main.some((effect) => effect.value === wanted.effect);
  const rgb: unknown[] = Array.isArray(wanted.rgb) ? wanted.rgb : [];
  if (!known || typeof wanted.on !== "boolean" || typeof wanted.rainbow !== "boolean"
    || !Number.isInteger(wanted.brightness) || wanted.brightness < 0 || wanted.brightness > 100
    || !Number.isInteger(wanted.speed) || wanted.speed < 0 || wanted.speed > MCHOSE_SPEED_MAX
    || ![0, 1].includes(wanted.direction) || rgb.length !== 3 || !rgb.every(byte)) {
    throw new RangeError("That lighting value is out of range.");
  }
  const [r, g, b] = rgb as number[];
  const main = {
    ...lighting.main,
    effect: wanted.on ? wanted.effect : MCHOSE_LIGHT_OFF,
    brightness: wanted.brightness,
    speed: wanted.speed,
    direction: wanted.direction,
    rainbow: wanted.rainbow,
    color: { r, g, b },
  };
  // The driver writes only what changed and compares the whole config on read-back.
  const confirmed: MchoseLighting = await client.setLighting(profile, { ...lighting, main });
  return describe(confirmed, model.effects.main);
}

/** The effect that shows the per-key colours. */
const CUSTOM_EFFECT = 0;

/**
 * Every key with where it sits and its own colour, in the shape the keyboard
 * pages draw. `col` is the key's slot in the colour table, which is what a
 * colour is written to.
 */
async function readKeyColours(client: any) {
  const { profile, model } = await load(client);
  // The keyboard's own default keymap places each key, as the vendor app does.
  const layout = mchoseLayoutFromDefaults(await client.readDefaultKeymap(0), model.layout);
  const colours: { r: number; g: number; b: number }[] = await client.readKeyColors(profile);
  return {
    layer: 0,
    layers: 1,
    width: Math.max(...layout.map((key) => key.x + key.width)),
    keys: layout.map((key) => {
      const c = colours[key.index] ?? { r: 0, g: 0, b: 0 };
      return { row: key.row, col: key.index, x: key.x, y: key.row, w: key.width, label: key.label, colour: [c.r, c.g, c.b] };
    }),
    categories: [],
  };
}

/** Paints keys one colour. The Custom effect is the one that shows them, so it is switched to. */
async function setKeyColours(client: any, args: any) {
  const rgb: unknown[] = Array.isArray(args.rgb) ? args.rgb : [];
  const slots: unknown[] = Array.isArray(args.keys) ? args.keys : [];
  if (rgb.length !== 3 || !rgb.every(byte) || slots.length === 0 || !slots.every((slot) => Number.isInteger(slot) && (slot as number) >= 0 && (slot as number) < 128)) {
    throw new RangeError("Those keys or that colour can't be set.");
  }
  const { profile, lighting, model } = await load(client);
  const [r, g, b] = rgb as number[];
  const written: { r: number; g: number; b: number }[] = await client.setKeyColors(
    profile,
    (slots as number[]).map((index) => ({ index, color: { r, g, b } })),
  );
  let shown = lighting;
  if (lighting.main.effect !== CUSTOM_EFFECT) {
    shown = await client.setLighting(profile, { ...lighting, main: { ...lighting.main, effect: CUSTOM_EFFECT } });
  }
  return {
    keys: (slots as number[]).map((col) => ({ col, colour: [written[col].r, written[col].g, written[col].b] })),
    lights: describe(shown, model.effects.main),
  };
}

export async function mchoseOp(client: any, op: string, args: any): Promise<unknown> {
  switch (op) {
    case "lighting":
      return readLights(client);
    case "setLighting":
      return setLights(client, args);
    case "keyColours":
      return readKeyColours(client);
    case "setKeyColours":
      return setKeyColours(client, args);
    default:
      throw new Error(`Unknown keyboard operation ${op}`);
  }
}
