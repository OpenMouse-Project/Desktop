// Keychron Nape: what its six buttons and its dial send, per layer, and which
// way each layer is turned. The layer being edited is read from the device; it
// need not be the one in use.

import {
  KEYCHRON_NAPE_BUTTON_ACTIONS,
  KEYCHRON_NAPE_ORIENTATION_OPTIONS,
  keychronKeycodeForAction,
} from "@openmouse/protocol/keychron";
import { callClientMethod } from "./generic-write";
import type { Control, Section } from "./controls";
import type { HidInterfaceInfo } from "./native-hid/tauri-hid-device";

/** The buttons in the order the web app lists them, by keymap column. */
const BUTTONS: [number, string][] = [[2, "01"], [3, "02"], [0, "03"], [1, "04"], [4, "M1"], [5, "M2"]];

/** Layers are numbered from 1. */
export const napeEditedLayer = (status: any, written: Record<string, unknown>): number =>
  Number(written["x.nape.edit"] ?? status.napeLayer ?? 1);

export function napeSections(s: any): Section[] {
  const count: number = s.napeLayerCount ?? 0;
  if (count < 1) return [];
  const layers = Array.from({ length: count }, (_, i) => ({ value: i + 1, label: `Layer ${i + 1}` }));
  const out: Section[] = [{
    title: "Nape - layers",
    controls: [{ id: "x.nape.layer", label: "Layer in use", kind: "choice", options: layers, current: s.napeLayer ?? null }],
  }];
  const map = s.napeKeymap;
  if (!map) return out;
  const actions = (current: string) =>
    [...new Set([...(KEYCHRON_NAPE_BUTTON_ACTIONS as readonly string[]), current])].map((value) => ({ value, label: value }));
  const key = (id: string, label: string, current: string): Control =>
    ({ id, label, kind: "choice", options: actions(current), current });
  out.push({
    title: "Nape - buttons and dial",
    controls: [
      { id: "x.nape.edit", label: "Editing", description: "Choose a layer to see and change.", kind: "choice", options: layers, current: map.layer },
      {
        id: "x.nape.orientation", label: "Orientation", kind: "choice", current: map.orientationIndex,
        options: (KEYCHRON_NAPE_ORIENTATION_OPTIONS as readonly { index: number; label: string }[]).map((o) => ({ value: o.index, label: o.label })),
      },
      ...BUTTONS.flatMap(([col, name]) => {
        const found = map.keys.find((k: any) => k.col === col);
        return found ? [key(`x.nape.key.${col}`, `Button ${name}`, found.action)] : [];
      }),
      key("x.nape.wheel.ccw", "Dial anticlockwise", map.wheel.ccw.action),
      key("x.nape.wheel.cw", "Dial clockwise", map.wheel.cw.action),
    ],
  });
  return out;
}

export const readNapeLayer = (info: HidInterfaceInfo, layer: number): Promise<any> =>
  callClientMethod(info, "readLayerKeymap", layer);

export async function writeNape(info: HidInterfaceInfo, s: any, id: string, value: any): Promise<void> {
  const [, , kind, which] = id.split(".");
  if (kind === "layer") {
    await callClientMethod(info, "setLayer", Number(value));
    s.napeLayer = Number(value);
    return;
  }
  if (kind === "edit") {
    s.napeKeymap = await readNapeLayer(info, Number(value));
    return;
  }
  const map = s.napeKeymap;
  if (!map) throw new Error("The layer has not been read yet.");
  if (kind === "orientation") {
    await callClientMethod(info, "setLayerOrientation", map.layer, Number(value));
    map.orientationIndex = Number(value);
    return;
  }
  const keycode = keychronKeycodeForAction(value);
  if (kind === "key") {
    const col = Number(which);
    await callClientMethod(info, "setKeycode", map.layer, col, keycode);
    for (const k of map.keys) if (k.col === col) Object.assign(k, { action: String(value), keycode });
  } else if (kind === "wheel") {
    await callClientMethod(info, "setEncoder", map.layer, which === "cw", keycode);
    Object.assign(map.wheel[which as "cw" | "ccw"], { action: String(value), keycode });
  } else {
    throw new Error(`Unknown control ${id}`);
  }
}
