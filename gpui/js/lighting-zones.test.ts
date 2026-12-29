import assert from "node:assert/strict";
import test from "node:test";

import { describeControls, profileLighting, writeLighting } from "./controls";
import type { HidInterfaceInfo } from "./native-hid/tauri-hid-device";

(globalThis as any).window ??= globalThis;

const report = (reportId: number, reportCount: number) => ({ reportId, items: [{ reportSize: 8, reportCount }] });
const collection = (usagePage: number, usage: number, reports: object) => ({
  usagePage, usage, type: 1, children: [], inputReports: [], outputReports: [], featureReports: [], ...reports,
});
const device = (vendorId: number, productId: number, collections: object[]) =>
  ({ key: `${vendorId}:${productId}`, vendorId, productId, productString: "", manufacturerString: "", collections }) as unknown as HidInterfaceInfo;

const host = (send: (command: string, data: number[]) => string | void) => {
  (globalThis as any).__host = {
    platform: "linux",
    log() {},
    setInputListenerCount() {},
    sleep: (ms: number) => new Promise((resolve) => setTimeout(resolve, ms)),
    invoke: async (command: string, args: string) => send(command, JSON.parse(args || "{}").data ?? []) ?? "",
  };
};
const answer = (info: HidInterfaceInfo, reportId: number, bytes: Uint8Array) =>
  setTimeout(() => (globalThis as any).__dispatchInputReport(info.key, reportId, bytes), 0);

const zone = (name: string, more: object = {}) => ({
  zone: name, modes: ["Off", "Static", "Spectrum"], mode: "Static", color: "#00ff00", color2: null, colorModes: ["Static"],
  dualColorModes: [], reactiveModes: [], speeds: [], speed: null, ...more,
});
const led = (index: number, group: string) => zone(`LED ${index}`, { group, hardwareZoneId: index, modes: ["Off", "Static"], writeOnly: true });

const RAZER = device(0x1532, 0x00e2, [collection(0x0c, 1, { featureReports: [report(0, 90)] })]);
const LOGITECH = device(0x046d, 0xc095, [
  collection(0xff00, 1, { inputReports: [report(0x10, 6)], outputReports: [report(0x10, 6)] }),
  collection(0xff00, 2, { inputReports: [report(0x11, 19)], outputReports: [report(0x11, 19)] }),
]);
const ASUS = (productId: number) => device(0x0b05, productId, [collection(0xff01, 1, { inputReports: [report(0, 64)], outputReports: [report(0, 64)] })]);
const CORSAIR = device(0x1b1c, 0x1be3, [collection(0xff42, 1, { inputReports: [report(0, 128)], outputReports: [report(0, 128)] })]);

function plugInBasilisk() {
  const names = new Map([[0, "Mouse"], [1, "Scroll wheel"], [4, "Logo"], [10, "Underglow"]]);
  const levels: Record<string, number> = { Mouse: 100, "Scroll wheel": 100, Logo: 20, Underglow: 100 };
  const colors: Record<string, string> = {};
  let frames = 0;
  let reply = new Uint8Array(90);
  host((command, data) => {
    if (command === "hid_get_feature_report") return JSON.stringify([...reply]);
    if (command !== "hid_send_feature_report") return;
    reply = Uint8Array.from(data);
    reply[0] = 2;
    const [group, id, args] = [data[6], data[7], data.slice(8)];
    const name = names.get(args[1]!)!;
    if (group === 0x05 && id === 0x84) reply[8] = 1;
    if (group === 0x0f && id === 0x84) reply[10] = Math.round(levels[name]! * 2.55);
    if (group === 0x0f && id === 0x04) levels[name] = Math.round(args[2]! / 2.55);
    if (group === 0x0f && id === 0x02 && args[2] !== 0x08) colors[name] = args.slice(6, 9).map((part) => part.toString(16).padStart(2, "0")).join("");
    if (group === 0x0f && id === 0x03) frames += 1;
    reply[88] = reply.slice(2, 88).reduce((sum, byte) => sum ^ byte, 0);
  });
  const levelsOf = [...names.values()].map((name) => zone(name, { brightness: levels[name], brightnessLevels: [25, 50, 75, 100], writeOnly: true }));
  const status = { lighting: levelsOf[0], lightingZones: [...levelsOf, ...[0, 1, 2].map((index) => led(index, "Custom frame"))] };
  return { status, levels, colors, frames: () => frames };
}

test("all zones of a Razer mouse get the color without the single LEDs, and keep their own brightness", async () => {
  const mouse = plugInBasilisk();
  const applied = await writeLighting(RAZER, mouse.status, { zone: "*", mode: "Static", color: "#ff0000", brightness: null });
  assert.deepEqual(mouse.colors, { Mouse: "ff0000", "Scroll wheel": "ff0000", Logo: "ff0000", Underglow: "ff0000" });
  assert.equal(mouse.frames(), 0);
  assert.deepEqual(mouse.levels, { Mouse: 100, "Scroll wheel": 100, Logo: 20, Underglow: 100 });
  assert.deepEqual([applied.zone, applied.mode, applied.brightness], ["*", "Static", null]);
});

test("a color after a new brightness keeps the new brightness before the mouse is read again", async () => {
  const mouse = plugInBasilisk();
  const applied = await writeLighting(RAZER, mouse.status, { zone: "*", mode: "Static", color: "#ff0000", brightness: 50 });
  assert.equal(applied.brightness, 50);
  await writeLighting(RAZER, mouse.status, { zone: "*", mode: "Static", color: "#0000ff", brightness: null });
  assert.deepEqual(mouse.levels, { Mouse: 50, "Scroll wheel": 50, Logo: 50, Underglow: 50 });
});

function plugInAsus(info: HidInterfaceInfo, zones: Record<number, number[]>) {
  host((command, data) => {
    if (command !== "hid_send_report") return;
    if (data[0] === 0x51 && data[1] === 0x28) zones[data[2]!] = data.slice(4, 9);
    const out = Uint8Array.from(data);
    if (data[0] === 0x12 && data[1] === 0x03) out.set(zones[data[2]!]!, 4);
    answer(info, 0, out);
  });
}

test("a mouse that needs a brightness with every color keeps the one of each zone", async () => {
  const info = ASUS(0x1a88);
  const zones = { 0: [0, 40, 0, 255, 0], 1: [0, 80, 0, 255, 0] };
  plugInAsus(info, zones);
  const status = { lightingZones: [zone("Logo", { brightness: 40 }), zone("Scroll wheel", { brightness: 80 })] };
  await writeLighting(info, status, { zone: "*", mode: "Static", color: "#ff0000", brightness: null });
  assert.deepEqual(zones, { 0: [0, 40, 255, 0, 0], 1: [0, 80, 255, 0, 0] });
});

test("a light that was off does not stay dark when an effect is picked", async () => {
  const info = ASUS(0x1b63);
  const zones: Record<number, number[]> = { 1: [0, 40, 0, 255, 0] };
  plugInAsus(info, zones);
  const status = { lighting: zone("Scroll wheel", { brightness: 40 }) };
  await writeLighting(info, status, { mode: "Off", brightness: 40 });
  assert.equal(zones[1]![1], 0);
  await writeLighting(info, status, { mode: "Static", color: "#ff0000", brightness: null });
  assert.deepEqual(zones[1], [0, 100, 255, 0, 0]);
});

test("a single LED of a Razer mouse is not written", async () => {
  const mouse = plugInBasilisk();
  await assert.rejects(writeLighting(RAZER, mouse.status, { zone: "LED 2", mode: "Static", color: "#0000ff" }), /not supported/);
  assert.equal(mouse.frames(), 0);
  assert.deepEqual(mouse.colors, {});
});

test("single LEDs are offered for Logitech mice only", () => {
  const shown = (brand: string) =>
    describeControls(brand, { lighting: zone("Logo"), lightingZones: [zone("Logo"), led(1, "")] }, {} as any).lightingZones.map((z: any) => z.zone);
  assert.deepEqual(shown("Razer"), ["Logo"]);
  assert.deepEqual(shown("Logitech"), ["Logo", "LED 1"]);
});

test("all zones of a G502 X PLUS writes the strip once, and a single LED still works", async () => {
  const features: Record<number, number> = { 0x0003: 3, 0x8071: 5, 0x8081: 6, 0x8100: 7 };
  const effects = [0x00, 0x01, 0x03, 0x04, 0x0a];
  const written: string[] = [];
  let mode = 1;
  host((command, data) => {
    if (command !== "hid_send_report") return;
    const [index, feature, address, ...args] = data as [number, number, number, ...number[]];
    const call = address & 0xf0;
    const out = new Uint8Array(19);
    out.set([index, feature, address]);
    if (feature === 0 && call === 0) out.set([features[(args[0]! << 8) | args[1]!] ?? 0, 0, 1], 3);
    if (feature === 5 && call === 0) {
      if (args[0] === 0xff) out.set([0xff, 0xff, 1], 3);
      else if (args[1] === 0xff) out.set([0, 0, 5, effects.length], 3);
      else out.set([args[0]!, args[1]!, 0, effects[args[1]!]!, 0, 0, 0x13, 0x88], 3);
    }
    if (feature === 5 && call === 0x10 && args[0] !== 0xff) written.push("strip");
    if (feature === 6 && call === 0x10) written.push(`LED ${args[0]}`);
    if (feature === 7 && call === 0x10) mode = args[0]!;
    if (feature === 7 && call === 0x20) out[3] = mode;
    answer(LOGITECH, 0x11, out);
  });
  const strip = zone("Combined", { writeOnly: true });
  const status = { lighting: strip, lightingZones: [strip, ...[1, 2, 3, 4, 5, 6, 7, 8].map((index) => led(index, "Lightstrip"))] };
  await writeLighting(LOGITECH, status, { zone: "*", mode: "Static", color: "#ff0000" });
  assert.deepEqual(written.splice(0), ["strip"]);
  await writeLighting(LOGITECH, status, { zone: "LED 3", mode: "Static", color: "#0000ff" });
  assert.deepEqual(written, ["LED 3"]);
});

test("a Corsair mouse goes off, comes back on and keeps a lower brightness", async () => {
  const values: Record<number, number> = { 0x02: 330, 0x03: 1 };
  host((command, data) => {
    if (command !== "hid_send_report") return;
    const [slot, action, property, , low, high] = data as [number, number, number, number, number, number];
    const known = (action === 1 || action === 2) && property in values;
    if (known && action === 1) values[property] = low | (high << 8);
    const out = new Uint8Array(128);
    out.set(known ? [slot & 7, action, 0, values[property]! & 0xff, values[property]! >> 8] : [slot & 7, action, 5]);
    answer(CORSAIR, 0, out);
  });
  const write = async (mode: string, brightness: number | null) => {
    const level = values[0x02]! / 10;
    const status = { lighting: zone("Mouse", { mode: level ? "Static" : "Off", brightness: level, brightnessLevels: [0, 33, 66, 100] }) };
    await writeLighting(CORSAIR, status, { zone: null, mode, brightness });
    return values[0x02]! / 10;
  };
  assert.equal(await write("Static", 33), 33);
  assert.equal(await write("Off", 33), 0);
  assert.equal(await write("Off", 0), 0);
  assert.equal(await write("Static", null), 100);
  assert.equal(await write("Off", 33), 0);
  assert.equal(await write("Off", 66), 66);
  const saved = { mode: "Off", brightness: 100 };
  for (let start = 0; start < 3; start += 1) assert.equal(await write("Off", profileLighting(CORSAIR, saved).brightness), 0);
  assert.equal(profileLighting(RAZER, saved), saved);
});
