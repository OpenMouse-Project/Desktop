import assert from "node:assert/strict";
import test from "node:test";

import { withHidOpenLock } from "./native-hid/hid-open-lock";
import { Takeover, type TakeoverClient } from "./logitech-takeover";

function fakeMouse(options: { noReprog?: boolean; refuseDivert?: boolean; connected?: () => boolean; quietMs?: number; maxAgeMs?: number } = {}) {
  const calls: string[] = [];
  const modes: string[] = [];
  let diverted = new Set<number>();
  let held: ((ids: number[]) => void) | undefined;
  let bits: ((value: number) => void) | undefined;
  const client: TakeoverClient = {
    async readButtons() { return [0x00c3, 0x0053, 0x00c4].map((controlId) => ({ controlId, diverted: diverted.has(controlId) })); },
    async divertButtons(ids) {
      calls.push(`divert ${ids.join(",")}`);
      diverted.add(ids[0]!);
      if (options.refuseDivert) throw new Error("The mouse did not hand X over.");
      ids.forEach((id) => diverted.add(id));
    },
    async clearButtonDiversion() {
      if (options.noReprog) throw new Error("This mouse does not expose reprogrammable controls.");
      calls.push("clear"); diverted = new Set();
    },
    onDivertedButtons(listener) { held = listener; return () => { held = undefined; }; },
    async setOnboardMode(mode) { calls.push(`mode ${mode}`); },
    async startButtonListener() { calls.push("listen"); },
    async stopButtonListener() { calls.push("unlisten"); },
    onButtonChange(listener) { bits = listener; return () => { bits = undefined; }; },
    async close() { calls.push("close"); },
  };
  return {
    calls,
    modes,
    takeover: new Takeover(async () => client, {
      connected: options.connected,
      modeChanged: (_key, mode) => modes.push(mode),
      quietMs: options.quietMs ?? 0,
      maxAgeMs: options.maxAgeMs,
    }),
    press: (ids: number[]) => held?.(ids),
    host: (value: number) => bits?.(value),
  };
}

const strip = (events: Array<{ control: number; down: boolean }>) => events.map(({ control, down }) => ({ control, down }));

test("diverted presses become down and up events", async () => {
  const mouse = fakeMouse();
  await mouse.takeover.sync("m", { controls: [0x00c3], hostButtons: [] });
  assert.deepEqual(await mouse.takeover.drain("m"), []);
  assert.ok(mouse.calls.includes("divert 195"));
  mouse.press([0x00c3]);
  mouse.press([]);
  assert.deepEqual(strip(await mouse.takeover.drain("m")), [{ control: 0x00c3, down: true }, { control: 0x00c3, down: false }]);
  await mouse.takeover.stop("m");
});

test("host mode bits become control 0x08 and 0x10 events", async () => {
  const mouse = fakeMouse();
  await mouse.takeover.sync("m", { controls: [], hostButtons: [0x08, 0x10] });
  await mouse.takeover.drain("m");
  assert.ok(mouse.calls.includes("mode Host"));
  assert.ok(mouse.calls.includes("listen"));
  mouse.host(0x01 | 0x08);
  mouse.host(0x08 | 0x10);
  mouse.host(0x00);
  assert.deepEqual(strip(await mouse.takeover.drain("m")), [
    { control: 0x08, down: true }, { control: 0x10, down: true }, { control: 0x08, down: false }, { control: 0x10, down: false },
  ]);
  await mouse.takeover.stop("m");
});

test("an operation that pauses the take-over runs, then the take-over diverts again", async () => {
  const mouse = fakeMouse();
  await mouse.takeover.sync("m", { controls: [0x00c3], hostButtons: [] });
  await mouse.takeover.drain("m");
  await mouse.takeover.pause("m");
  let ran = false;
  await withHidOpenLock("m", async () => { ran = true; });
  assert.ok(ran);
  await mouse.takeover.drain("m");
  assert.equal(mouse.calls.filter((call) => call.startsWith("divert")).length, 2);
  await mouse.takeover.stop("m");
});

test("pausing while a button is held lets it go", async () => {
  const mouse = fakeMouse();
  await mouse.takeover.sync("m", { controls: [0x00c3], hostButtons: [] });
  await mouse.takeover.drain("m");
  mouse.press([0x00c3]);
  await mouse.takeover.pause("m");
  assert.deepEqual(strip(await mouse.takeover.drain("m")), [{ control: 0x00c3, down: true }, { control: 0x00c3, down: false }]);
  await mouse.takeover.stop("m");
});

test("a drain while another operation has the mouse returns nothing", async () => {
  const mouse = fakeMouse();
  await mouse.takeover.sync("m", { controls: [0x00c3], hostButtons: [] });
  let drained: unknown;
  await withHidOpenLock("m", async () => { drained = await mouse.takeover.drain("m"); });
  assert.deepEqual(drained, []);
  await mouse.takeover.stop("m");
});

test("a button dropped from the plan is handed back", async () => {
  const mouse = fakeMouse();
  await mouse.takeover.sync("m", { controls: [0x00c3, 0x0053], hostButtons: [] });
  await mouse.takeover.drain("m");
  await mouse.takeover.sync("m", { controls: [0x0053], hostButtons: [] });
  await mouse.takeover.drain("m");
  assert.deepEqual(mouse.calls.filter((call) => call.startsWith("divert") || call === "clear"), ["divert 195,83", "clear", "divert 83"]);
  await mouse.takeover.stop("m");
});

test("stop hands every button back and restores the starting onboard mode", async () => {
  const mouse = fakeMouse();
  await mouse.takeover.sync("m", { controls: [0x00c3], hostButtons: [0x08] }, "Onboard");
  await mouse.takeover.drain("m");
  mouse.calls.length = 0;
  await mouse.takeover.stop("m");
  assert.deepEqual(mouse.calls, ["close", "clear", "unlisten", "mode Onboard", "close"]);
  assert.deepEqual(await mouse.takeover.drain("m"), []);
});

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

test("a drain for a mouse that is gone lets go and fails", async () => {
  let connected = true;
  const mouse = fakeMouse({ connected: () => connected });
  await mouse.takeover.sync("m", { controls: [0x00c3], hostButtons: [] });
  await mouse.takeover.drain("m");
  mouse.press([0x00c3]);
  connected = false;
  await assert.rejects(() => mouse.takeover.drain("m"), /isn't connected/);
  assert.ok(mouse.calls.includes("close"));
  connected = true;
  await mouse.takeover.stop("m");
});

test("stop restores the onboard mode on a mouse without reprogrammable controls", async () => {
  const mouse = fakeMouse({ noReprog: true });
  await mouse.takeover.sync("m", { controls: [], hostButtons: [0x08] }, "Onboard");
  await mouse.takeover.drain("m");
  await mouse.takeover.stop("m");
  assert.ok(mouse.calls.includes("mode Onboard"));
});

test("every mode change is reported so the remembered mode stays true", async () => {
  const mouse = fakeMouse();
  await mouse.takeover.sync("m", { controls: [], hostButtons: [0x08] }, "Onboard");
  await mouse.takeover.drain("m");
  await mouse.takeover.stop("m");
  assert.deepEqual(mouse.modes, ["Host", "Onboard"]);
});

test("right after another operation the take-over waits before taking the mouse back", async () => {
  const mouse = fakeMouse({ quietMs: 300 });
  await mouse.takeover.sync("m", { controls: [0x00c3], hostButtons: [] });
  await withHidOpenLock("m", async () => undefined);
  const started = Date.now();
  assert.deepEqual(await mouse.takeover.drain("m"), []);
  assert.ok(Date.now() - started >= 50, "a refused drain waits instead of spinning");
  let second = false;
  await withHidOpenLock("m", async () => { second = true; });
  assert.ok(second, "the next step of the operation still gets the mouse");
  assert.equal(mouse.calls.filter((call) => call.startsWith("divert")).length, 0);
  await sleep(320);
  await mouse.takeover.drain("m");
  assert.equal(mouse.calls.filter((call) => call.startsWith("divert")).length, 1);
  await mouse.takeover.stop("m");
});

test("a long session re-applies the take-over, as a mouse waking from sleep forgets it", async () => {
  const mouse = fakeMouse({ maxAgeMs: 150 });
  await mouse.takeover.sync("m", { controls: [0x00c3], hostButtons: [] });
  const until = Date.now() + 500;
  while (Date.now() < until) await mouse.takeover.drain("m");
  assert.ok(mouse.calls.filter((call) => call.startsWith("divert")).length >= 2);
  await mouse.takeover.stop("m");
});

test("a divert the mouse refuses hands the buttons it took back", async () => {
  const mouse = fakeMouse({ refuseDivert: true });
  await mouse.takeover.sync("m", { controls: [0x00c3, 0x0053], hostButtons: [] });
  await assert.rejects(mouse.takeover.drain("m"), /did not hand/);
  const divert = mouse.calls.indexOf("divert 195,83");
  assert.ok(mouse.calls.indexOf("clear", divert) > divert, mouse.calls.join(" | "));
});

test("sync reports the mode to go back to, and stop can restore it after a restart", async () => {
  const mouse = fakeMouse();
  const synced = await mouse.takeover.sync("m", { controls: [], hostButtons: [0x08] }, "Onboard");
  assert.equal(synced.hostFrom, "Onboard");
  const fresh = fakeMouse();
  await fresh.takeover.stop("m", "Onboard");
  assert.ok(fresh.calls.includes("mode Onboard"), fresh.calls.join(" | "));
  const plain = fakeMouse();
  await plain.takeover.stop("m");
  assert.ok(!plain.calls.some((c) => c.startsWith("mode")));
});

test("restore puts a mouse left in Host mode back without touching the plan", async () => {
  const mouse = fakeMouse();
  await mouse.takeover.sync("m", { controls: [0x00c3], hostButtons: [] });
  await mouse.takeover.restore("m", "Onboard");
  assert.ok(mouse.calls.includes("unlisten"));
  assert.ok(mouse.calls.includes("mode Onboard"));
  assert.deepEqual(mouse.modes, ["Onboard"]);
  await mouse.takeover.drain("m");
  assert.ok(mouse.calls.includes("divert 195"));
  await mouse.takeover.stop("m");
});
