import assert from "node:assert/strict";
import test from "node:test";

import { LogitechHidppClient } from "@openmouse/protocol/drivers/logitech/hidpp";
import { decodeOnboardProfile, encodeDpiStages, encodeReportRate, factoryProfileForFormat, layoutForFormat } from "@openmouse/protocol/drivers/logitech/onboard-profiles";
import { currentStage, isStoredButton, isStoredSetting, liveSettings, runsOnboard, sameMouse, takeHomeMode, withoutLiftOff, writeStoredProfile } from "./logitech-buttons";

const id = (button: number, layer = "primary") => `logi.button.${layer}.${button}`;
const PROFILE = 1;
const MACRO = [0x01, 0x00, 0x20, 0x04, 0xff];
const FORMAT = 8;
const GRID = Array.from({ length: 640 }, (_, n) => (n + 1) * 50);
const STAGES = [{ x: 800, y: 800, lod: 1 }, { x: 1600, y: 1600, lod: 1 }];

function fakeMouse(sectors: Record<number, number[]> = {}, fails?: (values: any) => boolean) {
  const writes: any[] = [];
  const reloads: number[] = [];
  const state = { stage: 0, onboard: true, sector: PROFILE, chosen: [] as number[], grid: GRID, rates: [125, 250, 500, 1000], refusals: 0, unit: "11111111" as string | null, stageRefusals: 0 };
  let profile = encodeDpiStages(factoryProfileForFormat(FORMAT, 255)!, FORMAT, { stages: STAGES, defaultIndex: 0 });
  for (const link of ["wired", "wireless"] as const) profile = encodeReportRate(profile, FORMAT, link, 1000);
  const start = profile.slice();
  const client = {
    wiredConnection: false,
    usbTransportId: null,
    async ensureProfileLinkContext() {},
    async getDpiOptions() { return state.grid; },
    async getSupportedPollingRateOptions() { return state.rates; },
    async getFeature(feature: number) { return { index: feature === 0x0003 ? 3 : 9 }; },
    async readIdentity(index: number) {
      assert.equal(index, 3);
      return { unitId: state.unit };
    },
    async readProfileState() { return { activeProfile: state.sector, deviceMode: state.onboard ? "Onboard" : "Host" }; },
    async request(_feature: number, fn: number, stage?: number) {
      if (fn === 0xb0) return new Uint8Array([1, 9, fn, state.stage]);
      assert.equal(fn, 0xc0);
      if (state.stageRefusals > 0) {
        state.stageRefusals -= 1;
        throw new Error("The mouse did not take the stage.");
      }
      state.chosen.push(stage!);
      state.stage = stage!;
      return new Uint8Array([1, 9, fn]);
    },
    async openActiveProfile(sector: number) { return { featureIndex: 9, sector, sectorSize: 255, formatId: FORMAT, profile }; },
    async readProfileSector(_feature: number, sector: number) {
      const bytes = new Uint8Array(32).fill(0xff);
      bytes.set(sector === 0 ? [0, PROFILE, 1, 0xff] : sectors[sector] ?? []);
      return bytes;
    },
    async writeActiveProfile(values: any) {
      if (fails?.(values)) throw new Error("The mouse did not store the profile as written.");
      writes.push(values);
      if (values.dpiStages) profile = encodeDpiStages(profile, FORMAT, values.dpiStages);
      if (values.reportRateWiredHz) profile = encodeReportRate(profile, FORMAT, "wired", values.reportRateWiredHz);
      if (values.reportRateWirelessHz) profile = encodeReportRate(profile, FORMAT, "wireless", values.reportRateWirelessHz);
    },
    async setCurrentProfile(sector: number) {
      if (state.refusals > 0) {
        state.refusals -= 1;
        throw new Error("The mouse did not load the profile.");
      }
      reloads.push(sector);
      state.stage = 0;
    },
  };
  const stored = () => decodeOnboardProfile(profile, FORMAT, { sector: PROFILE, enabled: true }, true);
  const emptySlots = (...slots: number[]) => {
    profile = profile.slice();
    for (const slot of slots) profile.fill(0, layoutForFormat(FORMAT).dpi + 2 + slot * 5, layoutForFormat(FORMAT).dpi + 7 + slot * 5);
  };
  return { client, writes, reloads, state, stored, emptySlots, unchanged: () => assert.deepEqual([...profile], [...start]) };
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
const SPEED = { sector: PROFILE, stages: STAGES, defaultIndex: 0, index: 0 };
const HZ = { sector: PROFILE, reportRateWiredHz: 1000, reportRateWirelessHz: 1000 };
const at = (x: number) => ({ dpi: { x, y: x } });
const key = (button: number): [string, unknown] => [id(button), { sector: PROFILE, command: "Keyboard: F13" }];

test("a game's speed and rate go in the same write as its buttons, the mouse loads them, and all of it returns", async () => {
  const mouse = fakeMouse();
  mouse.state.stage = 1;
  const { failed, skipped, applied } = await writeStoredProfile(mouse.client, [
    [DPI, { ...SPEED, ...at(420), lod: "High" }],
    [RATE, { ...HZ, hz: 500, link: "reportRateWirelessHz" }],
    key(5),
  ]);
  assert.equal(failed.size + skipped.size, 0);
  assert.equal(mouse.writes.length, 1);
  assert.deepEqual(mouse.writes[0].dpiStages, { stages: [{ x: 400, y: 400, lod: 3 }, { x: 1600, y: 1600, lod: 3 }], defaultIndex: 0 });
  assert.deepEqual([mouse.writes[0].reportRateWirelessHz, mouse.writes[0].reportRateWiredHz], [500, undefined]);
  assert.deepEqual(mouse.writes[0].buttonAssignments.map((a: any) => a.button), [5]);
  assert.deepEqual([mouse.reloads, mouse.state.stage], [[PROFILE], 0]);
  assert.deepEqual(applied, { dpi: 400, dpiY: 400, liftOffDistance: "High", pollingRateHz: 500 });
  const back = await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, index: 1 }], [RATE, HZ]]);
  assert.deepEqual([back.failed.size, back.applied], [0, { dpi: 1600, dpiY: 1600, pollingRateHz: 1000 }]);
  assert.deepEqual([mouse.writes.length, mouse.state.stage], [2, 1]);
  mouse.unchanged();
});

test("the default speed is loaded from another stage without a write", async () => {
  const mouse = fakeMouse();
  mouse.state.stage = 1;
  await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, ...at(800), again: false }]]);
  assert.deepEqual([mouse.writes, mouse.reloads, mouse.state.chosen], [[], [], [0]]);
  mouse.state.stage = 1;
  await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, ...at(800), again: true }], key(5)]);
  assert.deepEqual([mouse.writes.length, mouse.reloads, mouse.state.stage], [1, [], 1]);
});

test("a rate alone keeps the stage the mouse is on", async () => {
  const mouse = fakeMouse();
  mouse.state.stage = 1;
  await writeStoredProfile(mouse.client, [[RATE, { ...HZ, hz: 500, link: "reportRateWirelessHz" }]]);
  assert.deepEqual([mouse.stored().reportRateWireless, mouse.reloads, mouse.state.stage], [500, [PROFILE], 1]);
});

test("a profile the mouse is not running is written and not loaded", async () => {
  for (const other of [{ sector: 2 }, { onboard: false }]) {
    const mouse = fakeMouse();
    Object.assign(mouse.state, other);
    await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, ...at(400) }]]);
    assert.deepEqual([mouse.stored().dpiStages[0].x, mouse.reloads, mouse.state.chosen], [400, [], []]);
  }
});

test("a restore of a profile the mouse is not running says nothing about the speed it has now", async () => {
  for (const other of [{ sector: 2 }, { onboard: false }]) {
    const mouse = fakeMouse();
    await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, ...at(400) }], [RATE, { ...HZ, hz: 500, link: "reportRateWirelessHz" }]]);
    Object.assign(mouse.state, other);
    const { failed, applied } = await writeStoredProfile(mouse.client, [[DPI, SPEED], [RATE, HZ]]);
    assert.deepEqual([failed.size, applied], [0, {}]);
    mouse.unchanged();
  }
});

test("a game speed whose stage the mouse refuses is skipped and its macros are kept", async () => {
  const mouse = fakeMouse();
  Object.assign(mouse.state, { stage: 1, stageRefusals: 2 });
  const { failed, skipped, applied } = await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, ...at(800) }], key(5)]);
  assert.deepEqual([failed.size, [...skipped.keys()], applied, mouse.state.stage], [0, [DPI], {}, 1]);
  assert.deepEqual(mouse.writes.map((w) => w.buttonAssignments[0].button), [5]);
});

test("a stage is asked for twice, and a restore is done without it", async () => {
  for (const [stageRefusals, stage, applied] of [[1, 1, { dpi: 1600, dpiY: 1600 }], [Infinity, 0, {}]] as const) {
    const mouse = fakeMouse();
    await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, ...at(400) }]]);
    Object.assign(mouse.state, { stageRefusals });
    const back = await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, index: 1 }]]);
    assert.deepEqual([back.failed.size, back.applied, mouse.state.stage, mouse.writes.length], [0, applied, stage, 2]);
    mouse.unchanged();
  }
});

test("a stage the mouse took without answering counts as taken", async () => {
  const mouse = fakeMouse();
  const { request } = mouse.client;
  mouse.client.request = async (feature, fn, stage) => {
    const reply = await request(feature, fn, stage);
    if (fn === 0xc0) throw new Error("The mouse did not answer.");
    return reply;
  };
  mouse.state.stage = 1;
  const { skipped, applied } = await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, ...at(800) }]]);
  assert.deepEqual([skipped.size, applied, mouse.state.stage], [0, { dpi: 800, dpiY: 800 }, 0]);
});

test("a lift-off distance the profile has no place for is skipped and the speed beside it is kept", async () => {
  const mouse = fakeMouse();
  const stages = STAGES.map((stage) => ({ ...stage, lod: 0 }));
  const profile = encodeDpiStages(new Uint8Array(255), 5, { stages, defaultIndex: 0 });
  mouse.client.openActiveProfile = async (sector) => ({ featureIndex: 9, sector, sectorSize: 255, formatId: 5, profile });
  mouse.client.writeActiveProfile = async (values) => void mouse.writes.push(values);
  const { failed, skipped, applied } = await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, stages, ...at(400), lod: "High" }]]);
  assert.deepEqual([failed.size, applied, mouse.writes.length], [0, { dpi: 400, dpiY: 400 }, 1]);
  assert.match(skipped.get(DPI)!, /lift-off/);
});

test("a refused speed leaves the macros working and one that could not come back is never written", async () => {
  const odd = [{ x: 825, y: 825, lod: 1 }, STAGES[1]];
  const mouse = fakeMouse({}, (values) => values.dpiStages);
  const first = await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, ...at(400) }], key(5)]);
  const second = await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, stages: odd, ...at(400) }], key(6)]);
  for (const { failed, skipped, applied } of [first, second]) assert.deepEqual([failed.size, [...skipped.keys()], applied], [0, [DPI], {}]);
  assert.match(second.skipped.get(DPI)!, /825/);
  assert.deepEqual(mouse.writes.map((w) => [w.dpiStages, w.buttonAssignments[0].button]), [[undefined, 5], [undefined, 6]]);
});

test("a rate the mouse does not offer is skipped and the speed beside it is kept", async () => {
  const mouse = fakeMouse();
  const { failed, skipped } = await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, ...at(400) }], [RATE, { ...HZ, hz: 8000, link: "reportRateWirelessHz" }]]);
  assert.deepEqual([failed.size, [...skipped.keys()], mouse.stored().dpiStages[0].x, mouse.stored().reportRateWireless], [0, [RATE], 400, 1000]);
});

test("a restore finishes when the mouse already has the old values, whatever it offers now", async () => {
  const mouse = fakeMouse();
  mouse.state.grid = [400];
  mouse.state.rates = [125];
  const { failed } = await writeStoredProfile(mouse.client, [[DPI, SPEED], [RATE, HZ]]);
  assert.deepEqual([failed.size, mouse.writes, mouse.reloads], [0, [], [PROFILE]]);
});

test("old values the mouse did not load are tried again, and only as long as there is something to write", async () => {
  const mouse = fakeMouse();
  await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, ...at(400) }], [RATE, { ...HZ, hz: 500, link: "reportRateWirelessHz" }]]);
  mouse.state.refusals = 2;
  const first = await writeStoredProfile(mouse.client, [[DPI, SPEED], [RATE, HZ]]);
  assert.deepEqual([[...first.failed.keys()], first.applied, mouse.writes.length, mouse.reloads.length], [[DPI, RATE], {}, 2, 1]);
  const second = await writeStoredProfile(mouse.client, [[DPI, SPEED], [RATE, HZ]]);
  assert.deepEqual([second.failed.size, mouse.writes.length, mouse.reloads.length], [0, 2, 2]);
  mouse.state.refusals = Infinity;
  const third = await writeStoredProfile(mouse.client, [[DPI, SPEED]]);
  assert.deepEqual([third.failed.size, third.applied], [0, {}]);
});

test("one refused load is tried a second time", async () => {
  const mouse = fakeMouse();
  mouse.state.refusals = 1;
  const { failed, skipped, applied } = await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, ...at(400) }]]);
  assert.deepEqual([failed.size, skipped.size, applied, mouse.reloads], [0, 0, { dpi: 400, dpiY: 400 }, [PROFILE]]);
});

test("a single speed behind an empty stage is found where the mouse keeps it", async () => {
  const mouse = fakeMouse();
  mouse.emptySlots(0);
  const speed = { ...SPEED, stages: [STAGES[1]] };
  await writeStoredProfile(mouse.client, [[DPI, { ...speed, ...at(1600) }]]);
  assert.deepEqual([mouse.writes, mouse.state.stage], [[], 1]);
});

test("an empty stage between two speeds leaves the speeds alone and the macros working", async () => {
  const mouse = fakeMouse();
  mouse.emptySlots(0);
  const [{ x, y, lod }] = STAGES;
  await mouse.client.writeActiveProfile({ dpiStages: { stages: [...STAGES, { x: x * 3, y: y * 3, lod }], defaultIndex: 0 } });
  mouse.emptySlots(1);
  mouse.writes.length = 0;
  const stages = [STAGES[0], { x: x * 3, y: y * 3, lod }];
  const { failed, skipped } = await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, stages, ...at(400) }], key(5)]);
  assert.deepEqual([failed.size, [...skipped.keys()]], [0, [DPI]]);
  assert.deepEqual(mouse.writes.map((w) => [w.dpiStages, w.buttonAssignments[0].button]), [[undefined, 5]]);
});

test("what a mouse could not store is handed over as live settings, an old value never is", () => {
  assert.deepEqual(liveSettings([
    [DPI, { ...SPEED, dpi: { x: 1600, y: 1200 }, lod: "High" }],
    [RATE, { ...HZ, hz: 500, link: "reportRateWirelessHz" }],
    key(5),
  ]), { dpi: 1600, dpiY: 1200, pollingRateHz: 500, liftOffDistance: "High" });
  assert.deepEqual(liveSettings([[DPI, SPEED], [RATE, HZ], key(5)]), {});
});

test("one setting that cannot return does not keep the other from returning", async () => {
  const mouse = fakeMouse();
  await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, ...at(400) }], [RATE, { ...HZ, hz: 500, link: "reportRateWirelessHz" }]]);
  mouse.state.grid = [400];
  const { failed } = await writeStoredProfile(mouse.client, [[DPI, SPEED], [RATE, HZ]]);
  assert.deepEqual([[...failed.keys()], mouse.stored().dpiStages[0].x, mouse.stored().reportRateWireless], [[DPI], 400, 1000]);
});

test("the stage and the mode are read from the mouse", async () => {
  const { client, state } = fakeMouse();
  Object.assign(state, { stage: 1, onboard: false, sector: 2 });
  assert.deepEqual([await currentStage(client), await runsOnboard(client)], [1, { onboard: false, sector: 2 }]);
});

test("the mode a mouse goes home to is no control of its own", () => {
  const controls: Record<string, unknown> = { "logi.stored.mode": "Onboard", [DPI]: {} };
  assert.equal(takeHomeMode(controls), true);
  assert.deepEqual(Object.keys(controls).map((name) => isStoredSetting(name)), [true]);
  assert.equal(takeHomeMode(controls), false);
  assert.equal(takeHomeMode(undefined), false);
});

test("the driver still has what a stored profile needs", () => {
  const names = ["openActiveProfile", "readProfileSector", "writeActiveProfile", "setCurrentProfile", "getFeature", "request", "readProfileState", "ensureProfileLinkContext", "getDpiOptions", "getSupportedPollingRateOptions", "readIdentity"];
  for (const name of names) assert.equal(typeof (LogitechHidppClient.prototype as any)[name], "function", name);
});

test("another mouse under the same key keeps its own profile", async () => {
  const { client, writes, state, unchanged } = fakeMouse();
  await writeStoredProfile(client, [[id(2), { sector: PROFILE, command: "Keyboard: F13" }]], "11111111");
  state.unit = "22222222";
  await assert.rejects(writeStoredProfile(client, [[id(2), { sector: PROFILE, command: "Keyboard: F14" }], [DPI, SPEED]], "11111111"), /Another mouse/);
  assert.deepEqual(writes.length, 1);
  unchanged();
  state.unit = null;
  await writeStoredProfile(client, [[id(2), { sector: PROFILE, command: "Keyboard: F15" }]], "11111111");
  assert.deepEqual(writes.length, 2);
});

test("a mouse that does not say which one it is gets nothing written", async () => {
  const { client, writes } = fakeMouse();
  client.readIdentity = async () => { throw new Error("The mouse did not answer."); };
  await assert.rejects(writeStoredProfile(client, [key(2)], "11111111"), /did not answer/);
  assert.deepEqual(writes, []);
});

test("a stage the mouse neither takes nor tells is not held against the speed", async () => {
  const mouse = fakeMouse();
  mouse.state.stage = 1;
  mouse.client.request = async () => { throw new Error("The mouse did not answer."); };
  const { failed, skipped, applied } = await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, ...at(400) }], [RATE, { ...HZ, hz: 500, link: "reportRateWirelessHz" }]]);
  assert.deepEqual([failed.size, skipped.size, applied], [0, 0, { dpi: 400, dpiY: 400, pollingRateHz: 500 }]);
});

test("a stage the mouse refuses leaves the rate beside it reported", async () => {
  const mouse = fakeMouse();
  Object.assign(mouse.state, { stageRefusals: Infinity });
  await writeStoredProfile(mouse.client, [[RATE, { ...HZ, hz: 500, link: "reportRateWirelessHz" }]]);
  const { failed, applied } = await writeStoredProfile(mouse.client, [[DPI, { ...SPEED, index: 1 }], [RATE, HZ]]);
  assert.deepEqual([failed.size, applied], [0, { pollingRateHz: 1000 }]);
});

test("a lift-off distance is taken out for a mouse that has none and the rest stays", () => {
  const speed = { ...SPEED, ...at(400) };
  assert.deepEqual(withoutLiftOff([[DPI, { ...speed, lod: "High" }], [RATE, { ...HZ, hz: 500 }], key(5)]), [[DPI, speed], [RATE, { ...HZ, hz: 500 }], key(5)]);
  assert.deepEqual(withoutLiftOff([[DPI, { ...SPEED, lod: "High" }], key(5)]), [key(5)]);
});

test("only the mouse a profile was made for passes, and one that cannot tell", async () => {
  const { client, state } = fakeMouse();
  await sameMouse(client, "11111111");
  await sameMouse(client);
  await assert.rejects(sameMouse(client, "22222222"), /Another mouse/);
  state.unit = null;
  await sameMouse(client, "22222222");
});
