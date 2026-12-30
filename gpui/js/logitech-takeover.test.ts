import assert from "node:assert/strict";
import test from "node:test";

import { withHidOpenLock } from "./native-hid/hid-open-lock";
import { Takeover, type TakeoverClient } from "./logitech-takeover";

function fakeMouse(options: { noReprog?: boolean; refuseDivert?: boolean; connected?: () => boolean; openFails?: () => boolean | "busy"; quietMs?: number; maxAgeMs?: number; sides?: number[][]; model?: string } = {}) {
  const calls: string[] = [];
  const modes: string[] = [];
  const state = { mode: "Onboard", off: false, lostReads: 0, forget: () => { state.mode = "Onboard"; diverted = new Set(); } };
  let diverted = new Set<number>();
  const held = new Set<(ids: number[]) => void>();
  const bits = new Set<(value: number) => void>();
  const client: TakeoverClient = {
    async readButtons() {
      if (state.off) throw new Error("The mouse did not answer.");
      return [0x00c3, 0x0053, 0x00c4].map((controlId) => ({ controlId, diverted: diverted.has(controlId) }));
    },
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
    onDivertedButtons(listener) { held.add(listener); return () => { held.delete(listener); }; },
    async setOnboardMode(mode) { calls.push(`mode ${mode}`); state.mode = mode; },
    async readMode() {
      if (state.off) throw new Error("The mouse did not answer.");
      return state.mode;
    },
    async readOnboardProfiles() {
      calls.push("profiles");
      if (state.lostReads-- > 0) throw new Error("The mouse did not answer.");
      return [{ sector: 1, isCurrent: state.mode === "Onboard", buttonAssignments: (options.sides ?? []).map((raw, i) => ({ button: 3 + i, raw })) }];
    },
    async startButtonListener() { calls.push("listen"); },
    async stopButtonListener() { calls.push("unlisten"); },
    onButtonChange(listener) { bits.add(listener); return () => { bits.delete(listener); }; },
    async close() { calls.push("close"); },
  };
  return {
    calls,
    modes,
    state,
    takeover: new Takeover(async () => {
      calls.push("open");
      const fails = options.openFails?.();
      if (fails) throw new Error(fails === "busy" ? "This device is already busy with another request. Try again in a moment." : "The mouse isn't connected.");
      return client;
    }, {
      connected: options.connected,
      modelOf: () => options.model,
      modeChanged: (_key, mode) => modes.push(mode),
      quietMs: options.quietMs ?? 0,
      maxAgeMs: options.maxAgeMs,
    }),
    press: (ids: number[]) => [...held].forEach((listener) => listener(ids)),
    host: (value: number) => [...bits].forEach((listener) => listener(value)),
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

test("after an operation that only read the mouse the take-over goes on without setting it up again", async () => {
  const mouse = fakeMouse();
  await mouse.takeover.sync("m", { controls: [0x00c3], hostButtons: [0x08, 0x10] }, "Onboard");
  await mouse.takeover.drain("m");
  await mouse.takeover.pause("m");
  let ran = false;
  await withHidOpenLock("m", async () => { ran = true; });
  assert.ok(ran);
  await mouse.takeover.drain("m");
  const calls = [...mouse.calls];
  mouse.host(0x08 | 0x01);
  mouse.host(0x01);
  mouse.press([0x00c3]);
  const events = strip(await mouse.takeover.drain("m"));
  await mouse.takeover.stop("m");
  assert.deepEqual(setups(calls), ["divert 195", "mode Host", "listen"]);
  assert.deepEqual(events, [{ control: 0x08, down: true }, { control: 0x08, down: false }, { control: 0x00c3, down: true }]);
});

test("the take-over is set up again after a write, a restored mode or a mouse that forgot it", async () => {
  const changes: Record<string, (mouse: ReturnType<typeof fakeMouse>) => unknown> = {
    write: (mouse) => mouse.takeover.assignmentsChanged("m"),
    restore: (mouse) => mouse.takeover.restore("m", "Host"),
    forgot: (mouse) => mouse.state.forget(),
  };
  for (const [name, change] of Object.entries(changes)) {
    const mouse = fakeMouse();
    await mouse.takeover.sync("m", { controls: [0x00c3], hostButtons: [0x08, 0x10] }, "Onboard");
    await mouse.takeover.drain("m");
    await mouse.takeover.pause("m");
    await change(mouse);
    mouse.calls.length = 0;
    await mouse.takeover.drain("m");
    const calls = [...mouse.calls];
    await mouse.takeover.stop("m");
    assert.deepEqual(setups(calls), ["divert 195", "mode Host", "listen"], name);
  }
});

test("a button listener that was stopped or a mouse that woke is set up again at once and lets go", async () => {
  const mouse = fakeMouse();
  await mouse.takeover.sync("m", { controls: [], hostButtons: [0x08, 0x10] }, "Onboard");
  await mouse.takeover.drain("m");
  mouse.host(0x08);
  mouse.calls.length = 0;
  mouse.takeover.listenerLost("m");
  const events = await drainFor(mouse, 250);
  mouse.host(0x10);
  events.push(...strip(await mouse.takeover.drain("m")));
  const calls = [...mouse.calls];
  await mouse.takeover.stop("m");
  assert.deepEqual(setups(calls), ["mode Host", "listen"]);
  assert.deepEqual(events, [{ control: 0x08, down: true }, { control: 0x08, down: false }, { control: 0x10, down: true }]);
});

test("a take-over without a button listener ignores that one was stopped", async () => {
  const mouse = fakeMouse();
  await mouse.takeover.sync("m", { controls: [0x00c3], hostButtons: [] });
  await mouse.takeover.drain("m");
  mouse.press([0x00c3]);
  mouse.calls.length = 0;
  mouse.takeover.listenerLost("m");
  const events = await drainFor(mouse, 250);
  const calls = [...mouse.calls];
  await mouse.takeover.stop("m");
  assert.deepEqual(calls, []);
  assert.deepEqual(events, [{ control: 0x00c3, down: true }]);
});

test("a changed plan never goes on with the client it closes", async () => {
  const mouse = fakeMouse();
  await mouse.takeover.sync("m", { controls: [], hostButtons: [0x08] }, "Onboard");
  await mouse.takeover.drain("m");
  await mouse.takeover.pause("m");
  mouse.calls.length = 0;
  const changed = mouse.takeover.sync("m", { controls: [], hostButtons: [0x08, 0x10] }, "Onboard");
  await Promise.all([changed, mouse.takeover.drain("m")]);
  const calls = [...mouse.calls];
  await mouse.takeover.stop("m");
  assert.deepEqual(setups(calls), ["mode Host", "listen"]);
  assert.equal(calls.filter((call) => call === "open").length, 1);
});

test("a mouse that does not answer is asked once, not once more for a new set-up", async () => {
  const mouse = fakeMouse();
  await mouse.takeover.sync("m", { controls: [], hostButtons: [0x08, 0x10] }, "Onboard");
  await mouse.takeover.drain("m");
  await mouse.takeover.pause("m");
  mouse.calls.length = 0;
  mouse.state.off = true;
  await assert.rejects(mouse.takeover.drain("m"), /did not answer/);
  const calls = [...mouse.calls];
  mouse.state.off = false;
  await mouse.takeover.drain("m");
  const later = mouse.calls.slice(calls.length);
  await mouse.takeover.stop("m");
  assert.deepEqual(calls, ["close"]);
  assert.deepEqual(setups(later), ["mode Host", "listen"]);
});

test("one lost reply while reading the stored side buttons is read again", async () => {
  const copy = [0x80, 0x02, 0x01, 0x06];
  const mouse = fakeMouse({ sides: [[0x80, 0x01, 0x00, 0x08], copy] });
  mouse.state.lostReads = 1;
  await mouse.takeover.sync("m", { controls: [], hostButtons: [0x08] }, "Onboard");
  await mouse.takeover.drain("m");
  mouse.host(0x10);
  const events = await mouse.takeover.drain("m");
  await mouse.takeover.stop("m");
  assert.deepEqual(events.map((event) => event.stored), [copy]);
});

test("a set-up that failed is not taken for a finished one", async () => {
  let fails: boolean | "busy" = false;
  const mouse = fakeMouse({ openFails: () => fails });
  await mouse.takeover.sync("m", { controls: [], hostButtons: [0x08, 0x10] }, "Onboard");
  await mouse.takeover.drain("m");
  await mouse.takeover.pause("m");
  mouse.takeover.assignmentsChanged("m");
  fails = "busy";
  const refused = await mouse.takeover.drain("m");
  fails = false;
  mouse.calls.length = 0;
  await mouse.takeover.drain("m");
  const calls = [...mouse.calls];
  await mouse.takeover.stop("m");
  assert.deepEqual(refused, []);
  assert.deepEqual(setups(calls), ["mode Host", "listen"]);
});

test("a button held through another operation stays held until it is let go", async () => {
  const mouse = fakeMouse();
  await mouse.takeover.sync("m", { controls: [0x00c3], hostButtons: [] });
  await mouse.takeover.drain("m");
  mouse.press([0x00c3]);
  await mouse.takeover.pause("m");
  assert.deepEqual(strip(await mouse.takeover.drain("m")), [{ control: 0x00c3, down: true }]);
  assert.deepEqual(await mouse.takeover.drain("m"), []);
  mouse.press([]);
  assert.deepEqual(strip(await mouse.takeover.drain("m")), [{ control: 0x00c3, down: false }]);
  await mouse.takeover.stop("m");
});

test("presses and releases during another operation still arrive, once", async () => {
  const mouse = fakeMouse();
  await mouse.takeover.sync("m", { controls: [0x00c3, 0x0053], hostButtons: [] });
  await mouse.takeover.drain("m");
  mouse.press([0x00c3]);
  await mouse.takeover.drain("m");
  await mouse.takeover.pause("m");
  await withHidOpenLock("m", async () => {
    mouse.press([0x0053]);
    assert.deepEqual(strip(await mouse.takeover.drain("m")), [{ control: 0x00c3, down: false }, { control: 0x0053, down: true }]);
  });
  await mouse.takeover.drain("m");
  mouse.press([]);
  assert.deepEqual(strip(await mouse.takeover.drain("m")), [{ control: 0x0053, down: false }]);
  await mouse.takeover.stop("m");
});

test("an operation that gives the buttons back ends the hold", async () => {
  const mouse = fakeMouse();
  await mouse.takeover.sync("m", { controls: [], hostButtons: [0x08, 0x10] });
  await mouse.takeover.drain("m");
  mouse.host(0x08);
  await mouse.takeover.drain("m");
  await mouse.takeover.pause("m");
  mouse.state.mode = "Onboard";
  assert.deepEqual(strip(await mouse.takeover.drain("m")), [{ control: 0x08, down: false }]);
  await mouse.takeover.stop("m");
});

test("stop lets a held button go", async () => {
  const mouse = fakeMouse();
  await mouse.takeover.sync("m", { controls: [0x00c3], hostButtons: [] });
  await mouse.takeover.drain("m");
  mouse.press([0x00c3]);
  await mouse.takeover.pause("m");
  await mouse.takeover.stop("m");
  mouse.press([0x00c3, 0x0053]);
  assert.deepEqual(strip(await mouse.takeover.drain("m")), [{ control: 0x00c3, down: true }, { control: 0x00c3, down: false }]);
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
  assert.deepEqual(mouse.calls, ["close", "open", "clear", "unlisten", "mode Onboard", "close"]);
  assert.deepEqual(await mouse.takeover.drain("m"), []);
});

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

const drainFor = async (mouse: ReturnType<typeof fakeMouse>, ms: number) => {
  const events: Array<{ control: number; down: boolean }> = [];
  const until = Date.now() + ms;
  while (Date.now() < until) events.push(...strip(await mouse.takeover.drain("m")));
  return events;
};

const setups = (calls: string[]) => calls.filter((call) => call === "listen" || call.startsWith("mode") || call.startsWith("divert"));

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

test("a long session sends nothing again while the mouse is still taken over, whatever is held", async () => {
  for (const held of [0, 0x01 | 0x02, 0x08]) {
    const mouse = fakeMouse({ maxAgeMs: 100 });
    await mouse.takeover.sync("m", { controls: [0x00c3], hostButtons: [0x08, 0x10] }, "Onboard");
    await mouse.takeover.drain("m");
    mouse.host(held);
    mouse.calls.length = 0;
    const events = await drainFor(mouse, 450);
    const calls = [...mouse.calls];
    await mouse.takeover.stop("m");
    assert.deepEqual(calls, [], String(held));
    assert.deepEqual(events, held === 0x08 ? [{ control: 0x08, down: true }] : [], String(held));
  }
});

test("a long session re-applies the take-over once a mouse waking from sleep forgot it", async () => {
  const mouse = fakeMouse({ maxAgeMs: 100 });
  await mouse.takeover.sync("m", { controls: [0x00c3], hostButtons: [0x08, 0x10] }, "Onboard");
  await mouse.takeover.drain("m");
  mouse.host(0x08);
  mouse.calls.length = 0;
  mouse.state.forget();
  const events = await drainFor(mouse, 450);
  const calls = [...mouse.calls];
  await mouse.takeover.stop("m");
  assert.deepEqual(setups(calls), ["divert 195", "mode Host", "listen"]);
  assert.deepEqual(events, [{ control: 0x08, down: true }, { control: 0x08, down: false }]);
});

test("a button held longer than a session may last stays held, but not on a mouse that stopped answering", async () => {
  const mouse = fakeMouse({ maxAgeMs: 150 });
  await mouse.takeover.sync("m", { controls: [0x00c3], hostButtons: [] });
  await mouse.takeover.drain("m");
  mouse.press([0x00c3]);
  const events: Array<{ control: number; down: boolean }> = [];
  const drainFor = async (ms: number) => {
    const until = Date.now() + ms;
    while (Date.now() < until) events.push(...strip(await mouse.takeover.drain("m")));
  };
  await drainFor(500);
  assert.deepEqual(events, [{ control: 0x00c3, down: true }]);
  assert.equal(mouse.calls.filter((call) => call.startsWith("divert")).length, 1);
  mouse.state.off = true;
  await assert.rejects(drainFor(1000), /did not answer/);
  assert.deepEqual(events, [{ control: 0x00c3, down: true }, { control: 0x00c3, down: false }]);
  mouse.state.off = false;
  await mouse.takeover.stop("m");
});

test("a side button without a macro reports what the mouse has stored on it", async () => {
  const back = [0x80, 0x01, 0x00, 0x08];
  const copy = [0x80, 0x02, 0x01, 0x06];
  const mouse = fakeMouse({ sides: [back, copy] });
  await mouse.takeover.sync("m", { controls: [], hostButtons: [0x08] }, "Onboard");
  await mouse.takeover.drain("m");
  assert.ok(mouse.calls.indexOf("profiles") < mouse.calls.indexOf("mode Host"));
  mouse.host(0x08 | 0x10);
  mouse.host(0);
  assert.deepEqual((await mouse.takeover.drain("m")).map(({ ageMs, ...event }) => event), [
    { control: 0x08, down: true }, { control: 0x10, down: true, stored: copy }, { control: 0x08, down: false }, { control: 0x10, down: false, stored: copy },
  ]);
  await mouse.takeover.pause("m");
  await mouse.takeover.drain("m");
  assert.equal(mouse.calls.filter((call) => call === "profiles").length, 1);
  await mouse.takeover.pause("m");
  mouse.takeover.assignmentsChanged("m");
  await mouse.takeover.drain("m");
  assert.equal(mouse.calls.filter((call) => call === "profiles").length, 2);
  mouse.host(0x10);
  assert.deepEqual((await mouse.takeover.drain("m")).map((event) => event.stored), [copy], "in Host mode no profile is marked as running");
  await mouse.takeover.pause("m");
  await mouse.takeover.drain("m");
  assert.equal(mouse.calls.filter((call) => call === "profiles").length, 2);
  await mouse.takeover.stop("m");
});

test("a G502 X answers Forward with the button stored after DPI Shift", async () => {
  const [back, copy, paste] = [[0x80, 0x01, 0x00, 0x08], [0x80, 0x02, 0x01, 0x06], [0x80, 0x02, 0x01, 0x19]];
  for (const [model, stored, forward] of [["G502 X PLUS", paste, 0x20], ["G502 X LIGHTSPEED", paste, 0x20], ["G502 HERO", copy, 0x10], [undefined, copy, 0x10]] as const) {
    const mouse = fakeMouse({ sides: [back, copy, paste], model });
    await mouse.takeover.sync("m", { controls: [], hostButtons: [0x08] }, "Onboard");
    await mouse.takeover.drain("m");
    mouse.host(forward);
    assert.deepEqual((await mouse.takeover.drain("m")).map((event) => event.stored), [stored], String(model));
    await mouse.takeover.stop("m");
  }
});

test("a G502 X plays the Forward macro on Forward and nothing on DPI Shift", async () => {
  const [back, forward, dpiShift] = [0x08, 0x20, 0x10];
  for (const model of ["G502 X", "G502 X PLUS", "G502 X LIGHTSPEED"]) {
    const mouse = fakeMouse({ model });
    await mouse.takeover.sync("m", { controls: [], hostButtons: [0x08, 0x10] });
    await mouse.takeover.drain("m");
    mouse.host(dpiShift);
    mouse.host(0);
    assert.deepEqual(strip(await mouse.takeover.drain("m")), [], model);
    mouse.host(dpiShift | forward);
    mouse.host(forward | back);
    mouse.host(0);
    assert.deepEqual(strip(await mouse.takeover.drain("m")), [
      { control: 0x10, down: true }, { control: 0x08, down: true }, { control: 0x08, down: false }, { control: 0x10, down: false },
    ], model);
    await mouse.takeover.stop("m");
  }
});

test("a mouse that was in Host mode already reports only the click", async () => {
  const mouse = fakeMouse({ sides: [[0x80, 0x01, 0x00, 0x08], [0x80, 0x02, 0x01, 0x06]] });
  await mouse.takeover.sync("m", { controls: [], hostButtons: [0x08] }, "Host");
  await mouse.takeover.drain("m");
  mouse.host(0x10);
  assert.deepEqual((await mouse.takeover.drain("m")).map(({ ageMs, ...event }) => event), [{ control: 0x10, down: true }]);
  await mouse.takeover.stop("m");
});

test("macros for a mouse the user keeps in Host mode leave it there", async () => {
  const mouse = fakeMouse();
  const synced = await mouse.takeover.sync("m", { controls: [], hostButtons: [0x08], fromHost: true }, "Onboard");
  assert.equal(synced.hostFrom, "Host");
  await mouse.takeover.drain("m");
  mouse.calls.length = 0;
  await mouse.takeover.stop("m");
  assert.ok(mouse.calls.includes("unlisten"), mouse.calls.join(" | "));
  assert.ok(!mouse.calls.some((call) => call.startsWith("mode")), mouse.calls.join(" | "));
});

test("a mouse unplugged in Host mode starts over with the mode it comes back in", async () => {
  let connected = true;
  const mouse = fakeMouse({ connected: () => connected, openFails: () => !connected });
  await mouse.takeover.sync("m", { controls: [], hostButtons: [0x08], fromHost: true });
  await mouse.takeover.drain("m");
  connected = false;
  await assert.rejects(mouse.takeover.stop("m"));
  connected = true;
  mouse.calls.length = 0;
  await mouse.takeover.stop("m");
  assert.ok(mouse.calls.includes("unlisten"), mouse.calls.join(" | "));
  const synced = await mouse.takeover.sync("m", { controls: [], hostButtons: [0x08] }, "Onboard");
  assert.equal(synced.hostFrom, "Onboard");
  await mouse.takeover.stop("m");
});

test("choosing onboard memory ends Host mode macros, but not the ones of a game", async () => {
  const mouse = fakeMouse();
  const plan = { controls: [], hostButtons: [0x08], fromHost: true };
  await mouse.takeover.sync("m", plan);
  await mouse.takeover.drain("m");
  mouse.host(0x08);
  assert.deepEqual(await mouse.takeover.leaveHost("m"), plan);
  mouse.calls.length = 0;
  assert.deepEqual(strip(await mouse.takeover.drain("m")), [{ control: 0x08, down: true }, { control: 0x08, down: false }]);
  assert.deepEqual(await mouse.takeover.drain("m"), []);
  assert.deepEqual(mouse.calls, []);
  await mouse.takeover.stop("m");
  assert.ok(!mouse.calls.some((call) => call.startsWith("mode")), mouse.calls.join(" | "));
  await mouse.takeover.sync("m", { controls: [], hostButtons: [0x08] }, "Onboard");
  await mouse.takeover.drain("m");
  assert.equal(await mouse.takeover.leaveHost("m"), undefined);
  await mouse.takeover.stop("m");
  assert.equal(mouse.state.mode, "Onboard");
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
