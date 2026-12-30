import assert from "node:assert/strict";
import test from "node:test";

import { dpiStageIndicesToEdit, reloadIfRunning, reloadProfileAndVerify, stageAfterEdit } from "./logitech-onboard";

const stages = [{ x: 1600, y: 1600 }, { x: 1600, y: 1600 }, { x: 3200, y: 3200 }];

function mouse(state: { mode: number; sector: number; stage: number }, refused: string[] = []) {
  const sent: string[] = [];
  const refuse = (what: string) => {
    if (refused.includes(what)) throw new Error(`The mouse refused ${what}.`);
  };
  return {
    sent,
    async getFeature() { return { index: 9 }; },
    async request(_index: number, fn: number, value?: number) {
      const reply = (...bytes: number[]) => new Uint8Array([1, 9, fn, ...bytes]);
      if (fn === 0x20) return reply(state.mode);
      if (fn === 0x40) return reply(state.sector >> 8, state.sector & 0xff);
      if (fn === 0xb0) return reply(state.stage);
      assert.equal(fn, 0xc0);
      refuse("the stage");
      sent.push(`stage ${value}`);
      state.stage = value!;
      return reply();
    },
    async setCurrentProfile(sector: number) {
      refuse("the profile");
      sent.push(`profile ${sector}`);
      state.sector = sector;
      state.stage = 0;
    },
    async setOnboardMode(mode: "Onboard" | "Host") {
      sent.push(mode);
      state.mode = mode === "Onboard" ? 1 : 2;
    },
  };
}

test("a new DPI goes into the stage the mouse runs", () => {
  assert.deepEqual(dpiStageIndicesToEdit(stages, 2, { x: 3200, y: 3200 }, 0), [2]);
  assert.deepEqual(dpiStageIndicesToEdit(stages, 0, { x: 3200, y: 3200 }, 0), [2]);
  assert.deepEqual(dpiStageIndicesToEdit(stages, null, { x: 3200, y: 3200 }, 0), [2]);
  assert.deepEqual(dpiStageIndicesToEdit(stages, 1, { x: 900, y: 900 }, 0), [1]);
  assert.deepEqual(dpiStageIndicesToEdit(stages, 9, { x: 900, y: 900 }, 2), [2]);
  assert.deepEqual(dpiStageIndicesToEdit([{ x: 1600, y: 800 }, { x: 1600, y: 1600 }], null, { x: 1600, y: 1600 }, 0), [1]);
  assert.deepEqual(dpiStageIndicesToEdit([], 0, { x: 800, y: 800 }, 0), []);
});

test("a profile is loaded again on the stage that was active", async () => {
  const state = { mode: 1, sector: 1, stage: 2 };
  const client = mouse(state);
  await reloadIfRunning(client, 1, 2);
  assert.deepEqual(client.sent, ["profile 1", "stage 2"]);
  assert.deepEqual(state, { mode: 1, sector: 1, stage: 2 });
});

test("a profile the mouse does not run is left alone", async () => {
  for (const state of [{ mode: 1, sector: 2, stage: 1 }, { mode: 2, sector: 1, stage: 1 }]) {
    const client = mouse(state);
    await reloadIfRunning(client, 1, 1);
    assert.deepEqual(client.sent, []);
  }
});

test("a saved change is not reported as failed when only the reload is refused", async () => {
  await reloadIfRunning(mouse({ mode: 1, sector: 1, stage: 0 }, ["the profile"]), 1, 0);
  const client = mouse({ mode: 1, sector: 1, stage: 0 }, ["the stage"]);
  assert.equal(await reloadProfileAndVerify(client, 1, { activeDpiIndex: 2, verify: async () => true }), true);
  assert.deepEqual(client.sent, ["profile 1"]);
});

test("a mouse that never takes the value ends in the mode it was in", async () => {
  const onboard = { mode: 1, sector: 1, stage: 0 };
  const client = mouse(onboard);
  assert.equal(await reloadProfileAndVerify(client, 1, { activeDpiIndex: 0, verify: async () => false }), false);
  assert.deepEqual(client.sent, ["profile 1", "stage 0", "Host", "Onboard", "profile 1", "stage 0"]);
  assert.equal(onboard.mode, 1);
  const host = mouse({ mode: 2, sector: 1, stage: 0 });
  assert.equal(await reloadProfileAndVerify(host, 1, { activeDpiIndex: 0, verify: async () => false }), false);
  assert.deepEqual(host.sent, ["profile 1", "stage 0"]);
});

test("the mouse stays on its speed when another stage is removed", () => {
  const at = (...values: number[]) => values.map((dpi) => ({ x: dpi, y: dpi }));
  assert.equal(stageAfterEdit(at(800, 1600, 3200), 0, { stages: at(1600, 3200), defaultIndex: 0 }, 1), 0);
  assert.equal(stageAfterEdit(at(800, 1600, 3200, 6400), 1, { stages: at(1600, 3200, 6400), defaultIndex: 0 }, 2), 1);
  assert.equal(stageAfterEdit(at(800, 1600, 3200), 0, { stages: at(800, 1600), defaultIndex: 0 }, 1), 1);
  assert.equal(stageAfterEdit(at(1600, 1600, 3200), 0, { stages: at(1600, 3200), defaultIndex: 0 }, 1), 0);
  assert.equal(stageAfterEdit(at(800, 1600, 3200, 6400), 0, { stages: at(3200, 6400), defaultIndex: 0 }, 3), 1);
  assert.equal(stageAfterEdit(at(800, 1600, 3200), 0, { stages: at(800, 3200), defaultIndex: 0 }, 1), 0);
  assert.equal(stageAfterEdit(at(800, 1600, 3200), 1, { stages: at(1600, 3200), defaultIndex: 0 }, null), null);
});

test("a new start stage is used at once, and other edits keep the running stage", () => {
  const at = (...values: number[]) => values.map((dpi) => ({ x: dpi, y: dpi }));
  assert.equal(stageAfterEdit(at(800, 1600, 3200), 0, { stages: at(800, 1600, 3200), defaultIndex: 2 }, 1), 2);
  assert.equal(stageAfterEdit(at(800, 1600, 3200), 0, { stages: at(800, 1800, 3200), defaultIndex: 0 }, 1), 1);
  assert.equal(stageAfterEdit(at(800, 1600), 0, { stages: at(800, 1600, 2000), defaultIndex: 0 }, 1), 1);
  assert.equal(stageAfterEdit(at(800, 1600), 0, { stages: at(800, 1600), defaultIndex: 0 }, null), null);
  assert.equal(stageAfterEdit([], undefined, { stages: at(800, 1600), defaultIndex: 0 }, 5), null);
});
