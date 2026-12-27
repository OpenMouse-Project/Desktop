import assert from "node:assert/strict";
import test from "node:test";

import { LogitechHidppClient } from "@openmouse/protocol/drivers/logitech/hidpp";
import { isStoredButton, isStoredSetting, takeHomeMode, writeStoredProfile } from "./logitech-buttons";

const id = (button: number, layer = "primary") => `logi.button.${layer}.${button}`;
const PROFILE = 1;
const MACRO = [0x01, 0x00, 0x20, 0x04, 0xff];

function fakeMouse(sectors: Record<number, number[]> = {}, fails?: (values: any) => boolean) {
  const writes: any[] = [];
  const reloads: number[] = [];
  const client = {
    async openActiveProfile(sector: number) { return { featureIndex: 9, sector, sectorSize: 32 }; },
    async readProfileSector(_feature: number, sector: number) {
      const bytes = new Uint8Array(32).fill(0xff);
      bytes.set(sector === 0 ? [0, PROFILE, 1, 0xff] : sectors[sector] ?? []);
      return bytes;
    },
    async writeActiveProfile(values: any) {
      if (fails?.(values)) throw new Error("The mouse did not store the profile as written.");
      writes.push(values);
    },
    async setCurrentProfile(sector: number) { reloads.push(sector); },
  };
  return { client, writes, reloads };
}

test("only the mouse's stored buttons are grouped", () => {
  assert.deepEqual([id(3), id(10, "g-shift"), "logi.remap.195", "perf.motionSync", "logi.button.primary.x"].map(isStoredButton), [true, true, false, false, false]);
});

test("all buttons of one profile go in one write", async () => {
  const { client, writes } = fakeMouse();
  const { failed } = await writeStoredProfile(client, [
    [id(2), { sector: PROFILE, command: "Keyboard: F13" }],
    [id(5), { sector: PROFILE, command: "Keyboard: F24" }],
    [id(6), { sector: PROFILE, raw: [0x80, 0x01, 0x00, 0x10] }],
    [id(3, "g-shift"), { sector: PROFILE, command: "Back" }],
  ]);
  assert.equal(failed.size, 0);
  assert.deepEqual(writes, [{ sector: PROFILE, buttonAssignments: [
    { layer: "primary", button: 2, binding: { kind: "keyboard", key: 0x68, modifiers: 0 } },
    { layer: "primary", button: 5, binding: { kind: "keyboard", key: 0x73, modifiers: 0 } },
    { layer: "primary", button: 6, binding: { kind: "stored", raw: [0x80, 0x01, 0x00, 0x10] } },
    { layer: "g-shift", button: 3, binding: { kind: "action", action: "Back" } },
  ] }]);
});

test("a button without a profile of its own goes to the running one", async () => {
  const { client, writes } = fakeMouse();
  await writeStoredProfile(client, [[id(3), "Forward"], [id(4), { sector: 2, command: "Back" }], [id(5), "Back"]]);
  assert.deepEqual(writes.map(({ sector, buttonAssignments }) => [sector, buttonAssignments.map((a: any) => a.button)]), [[undefined, [3, 5]], [2, [4]]]);
});

test("a macro returns in the same write unless it is gone from the mouse", async () => {
  const { client, writes } = fakeMouse({ 6: MACRO, 7: [], 8: [0xa0] });
  const { failed } = await writeStoredProfile(client, [
    [id(2), { sector: PROFILE, raw: [0x80, 0x01, 0x00, 0x04] }],
    ...[6, 7, 8, PROFILE].map((macro, n): [string, unknown] => [id(3 + n), { sector: PROFILE, raw: [0x00, macro, 0x00, 0x00] }]),
  ]);
  assert.equal(failed.size, 0);
  assert.equal(writes.length, 1);
  assert.deepEqual(writes[0].buttonAssignments.map((a: any) => a.button), [2, 3]);
});

test("a command nobody knows fails alone and a refused write names its buttons", async () => {
  const { client, writes } = fakeMouse({}, ({ sector }) => sector === 2);
  const { failed } = await writeStoredProfile(client, [
    [id(2), { sector: PROFILE, command: "Fly" }],
    [id(3), { sector: PROFILE, command: "Back" }],
    [id(4), { sector: 2, command: "Back" }],
    [id(5), { sector: 2, command: "Forward" }],
  ]);
  assert.deepEqual([...failed.keys()], [id(2), id(4), id(5)]);
  assert.match(failed.get(id(2))!, /Unknown button command/);
  assert.match(failed.get(id(4))!, /did not store/);
  assert.deepEqual(writes.map((w) => w.sector), [PROFILE]);
});

const DPI = "logi.stored.dpi";
const RATE = "logi.stored.rate";
const GRID = Array.from({ length: 640 }, (_, n) => (n + 1) * 50);
const STAGES = [{ x: 800, y: 800, lod: 1 }, { x: 1600, y: 1600, lod: 1 }];
const key = (button: number): [string, unknown] => [id(button), { sector: PROFILE, command: "Keyboard: F13" }];

test("a game's speed and rate go in the same write as its buttons and the mouse loads them", async () => {
  const { client, writes, reloads } = fakeMouse();
  const { failed, applied } = await writeStoredProfile(client, [
    [DPI, { sector: PROFILE, stages: STAGES, defaultIndex: 1, dpi: { x: 420, y: 420 }, lod: "High" }],
    [RATE, { sector: PROFILE, reportRateWirelessHz: 500 }],
    key(5),
  ], GRID);
  assert.equal(failed.size, 0);
  assert.equal(writes.length, 1);
  assert.deepEqual(writes[0].dpiStages, { stages: [{ x: 800, y: 800, lod: 3 }, { x: 400, y: 400, lod: 3 }], defaultIndex: 1 });
  assert.equal(writes[0].reportRateWirelessHz, 500);
  assert.deepEqual(writes[0].buttonAssignments.map((a: any) => a.button), [5]);
  assert.deepEqual(reloads, [PROFILE]);
  assert.deepEqual(applied, { dpi: 400, dpiY: 400, liftOffDistance: "High", pollingRateHz: 500 });
});

test("the old stages come back exactly as they were", async () => {
  const { client, writes, reloads } = fakeMouse();
  const { applied } = await writeStoredProfile(client, [[DPI, { sector: PROFILE, stages: STAGES, defaultIndex: 0 }], [RATE, { sector: PROFILE, reportRateWiredHz: 1000 }]], GRID);
  assert.deepEqual(writes, [{ sector: PROFILE, dpiStages: { stages: STAGES, defaultIndex: 0 }, reportRateWiredHz: 1000 }]);
  assert.deepEqual(reloads, [PROFILE]);
  assert.deepEqual(applied, { dpi: 800, dpiY: 800, pollingRateHz: 1000 });
});

test("a speed the mouse already runs does not throw it off its stage", async () => {
  const { client, reloads } = fakeMouse();
  await writeStoredProfile(client, [[DPI, { sector: PROFILE, stages: STAGES, defaultIndex: 0, dpi: { x: 800, y: 800 } }], key(5)], GRID);
  assert.deepEqual(reloads, []);
});

test("a refused speed leaves the macros working and one that could not come back is never written", async () => {
  const { client, writes } = fakeMouse({}, (values) => values.dpiStages);
  const speed = (stages: unknown[]): [string, unknown] => [DPI, { sector: PROFILE, stages, defaultIndex: 0, dpi: { x: 400, y: 400 } }];
  assert.deepEqual([...(await writeStoredProfile(client, [speed(STAGES), key(5)], GRID)).failed.keys()], [DPI]);
  assert.deepEqual([...(await writeStoredProfile(client, [speed([{ x: 825, y: 825, lod: 1 }]), key(6)], GRID)).failed.keys()], [DPI]);
  assert.deepEqual(writes.map((w) => [w.dpiStages, w.buttonAssignments[0].button]), [[undefined, 5], [undefined, 6]]);
});

test("the mode a mouse goes home to is no control of its own", () => {
  const controls: Record<string, unknown> = { "logi.stored.mode": "Onboard", [DPI]: {} };
  assert.equal(takeHomeMode(controls), true);
  assert.deepEqual(Object.keys(controls).map((name) => isStoredSetting(name)), [true]);
  assert.equal(takeHomeMode(controls), false);
  assert.equal(takeHomeMode(undefined), false);
});

test("the driver still has what the macro check reads", () => {
  for (const name of ["openActiveProfile", "readProfileSector", "writeActiveProfile", "setCurrentProfile", "getFeature"]) {
    assert.equal(typeof (LogitechHidppClient.prototype as any)[name], "function", name);
  }
});
