import assert from "node:assert/strict";
import test from "node:test";

import { foldPauses, macroOp, macroPanel, onboardMacroEntry, PAUSE, stepsToChords, waitsAfter, waitsBefore, type MacroStep } from "./macros";
import { NUMPAD } from "./keys";
import { LOGITECH_COMMANDS, bindingFor, commandFor } from "./lib/logitech-commands";
import { viaMacroOp } from "./keyboard-via";
import { xiaomiShortcut } from "./more-controls";
import { encodeMacroSector } from "@openmouse/protocol/drivers/logitech/onboard-profiles";

const s = (key: string, down: boolean, delay = 0): MacroStep => ({ key, down, delay });
const logitech = (extra: Record<string, unknown>) => ({ driverName: "LogitechHidppClient", methods: [], ...extra });

test("stepsToChords turns Ctrl+C into one chord with modifier 0x01", () => {
  assert.deepEqual(stepsToChords([s("Ctrl", true), s("C", true), s("C", false), s("Ctrl", false)]), [{ key: 0x06, modifiers: 0x01, delayMs: 0, holdMs: 0, gapMs: 0 }]);
});

test("stepsToChords keeps each delay as the wait after its key", () => {
  assert.deepEqual(stepsToChords([s("A", true, 10), s("A", false, 20), s("B", true, 50), s("B", false, 10)]), [
    { key: 0x04, modifiers: 0, delayMs: 0, holdMs: 10, gapMs: 20 },
    { key: 0x05, modifiers: 0, delayMs: 0, holdMs: 50, gapMs: 10 },
  ]);
});

test("a delay after a modifier waits before the next key, and one after the last modifier ends the macro", () => {
  assert.deepEqual(stepsToChords([s("A", true), s("A", false), s("Ctrl", true, 40), s("C", true), s("C", false), s("Ctrl", false, 70)]), [
    { key: 0x04, modifiers: 0, delayMs: 0, holdMs: 0, gapMs: 0 },
    { key: 0x06, modifiers: 0x01, delayMs: 40, holdMs: 0, gapMs: 70 },
  ]);
});

test("a wait at the start goes before the first key, and other brands fold or refuse it", () => {
  assert.deepEqual(stepsToChords([s(PAUSE, false, 300), s("A", true, 10), s("A", false, 20)]), [
    { key: 0x04, modifiers: 0, delayMs: 300, holdMs: 10, gapMs: 20 },
  ]);
  assert.deepEqual(foldPauses([s("A", true, 10), s(PAUSE, false, 5), s("A", false)]), [s("A", true, 15), s("A", false)]);
  assert.throws(() => foldPauses([s(PAUSE, false, 5), s("A", true)]), /wait before the first key/);
});

test("stepsToChords refuses overlapping keys", () => {
  assert.throws(() => stepsToChords([s("A", true), s("B", true), s("B", false), s("A", false)]), /holds a key across another key/);
});

test("stepsToChords refuses mouse clicks", () => {
  assert.throws(() => stepsToChords([s("Mouse Left", true), s("Mouse Left", false)]), /can't store mouse clicks/);
});

test("panel prefers onboard storage and keeps left and right click out of reach", () => {
  const panel = macroPanel(logitech({ logitechMacroSupport: { sectorSize: 255, buttonCount: 6 } }))!;
  assert.equal(panel.note, "Stored on the mouse.");
  assert.equal(panel.takeover, false);
  assert.deepEqual(panel.buttons.map((b) => b.value), [2, 3, 4, 5]);
  assert.equal(panel.maxSteps, 40);
});

test("panel falls back to take-over buttons", () => {
  const panel = macroPanel(logitech({
    logitechButtons: [
      { controlId: 0x0050, name: "Left click", flags: 0x01, virtual: false },
      { controlId: 0x00c3, name: "Gesture button", flags: 0x31, virtual: false },
      { controlId: 0x00d7, name: "Virtual gesture button", flags: 0xa0, virtual: true },
    ],
  }))!;
  assert.equal(panel.note, "Plays while OpenMouse is running.");
  assert.equal(panel.takeover, true);
  assert.deepEqual(panel.buttons, [{ value: 0x00c3, label: "Gesture button" }]);
  assert.equal(panel.mouse, false);
});

test("an onboard mouse without macro storage takes its side buttons over", () => {
  const panel = macroPanel(logitech({ onboardProfileFormat: { supported: true } }))!;
  assert.equal(panel.takeover, true);
  assert.deepEqual(panel.buttons, [{ value: 0x08, label: "Back" }, { value: 0x10, label: "Forward" }]);
});

test("panel says this mouse can't run macros", () => {
  const panel = macroPanel(logitech({ logitechButtons: [] }))!;
  assert.equal(panel.note, "This mouse can't run macros.");
  assert.deepEqual(panel.buttons, []);
});

test("game profiles take buttons over even on a mouse that stores macros", () => {
  const onboard = macroPanel(logitech({ logitechMacroSupport: { sectorSize: 255, buttonCount: 6 }, onboardProfileFormat: { supported: true } }))!;
  assert.deepEqual(onboard.gameButtons, [{ value: 0x08, label: "Back" }, { value: 0x10, label: "Forward" }]);
  const mx = macroPanel(logitech({ logitechButtons: [{ controlId: 0x00c3, name: "Gesture button", flags: 0x31, virtual: false }] }))!;
  assert.deepEqual(mx.gameButtons, [{ value: 0x00c3, label: "Gesture button" }]);
});

test("Logitech macros live on the buttons card, not a card of their own", () => {
  assert.equal(macroPanel(logitech({ logitechMacroSupport: { sectorSize: 255, buttonCount: 6 } }))!.inline, true);
  assert.equal(macroPanel(logitech({ logitechButtons: [] }))!.inline, true);
});

test("a stored Logitech macro carries its type and the sequence's release part", () => {
  const tap = (key: string): MacroStep[] => [{ key, down: true, delay: 0 }, { key, down: false, delay: 20 }];
  assert.deepEqual(onboardMacroEntry({ button: 3, steps: tap("A"), kind: "toggle" }, 10), {
    layer: "primary", button: 3, kind: "toggle", steps: [{ key: 0x04, modifiers: 0, delayMs: 0, holdMs: 0, gapMs: 20 }], release: [],
  });
  const sequence = onboardMacroEntry({ button: 3, steps: [], kind: "sequence", release: tap("B") }, 10);
  assert.deepEqual(sequence.release, [{ key: 0x05, modifiers: 0, delayMs: 0, holdMs: 0, gapMs: 20 }]);
  const late = onboardMacroEntry({ button: 3, steps: [], kind: "sequence", release: [s("B", true, 250), s("B", false)] }, 10);
  assert.deepEqual(late.release, [{ key: 0x05, modifiers: 0, delayMs: 0, holdMs: 250, gapMs: 0 }]);
  assert.equal(onboardMacroEntry({ button: 3, steps: tap("A") }, 10).kind, "once");
  assert.throws(() => onboardMacroEntry({ button: 3, steps: tap("A"), kind: "sequence", hold: tap("B") }, 10), /While holding/);
  assert.throws(() => onboardMacroEntry({ button: 3, steps: [], kind: "sequence" }, 10), /Record at least one key/);
  assert.throws(() => onboardMacroEntry({ button: 3, steps: tap("A"), kind: "sequence", release: tap("B") }, 3), /at most 3/);
});

test("a macro of only Ctrl, Shift, Alt or Win is refused instead of saving empty", () => {
  const ctrl: MacroStep[] = [{ key: "Ctrl", down: true, delay: 0 }, { key: "Ctrl", down: false, delay: 20 }];
  assert.throws(() => onboardMacroEntry({ button: 3, steps: ctrl }, 10), /besides Ctrl/);
  assert.throws(() => onboardMacroEntry({ button: 3, steps: [], kind: "sequence", release: ctrl }, 10), /besides Ctrl/);
});

test("the key beside the left Shift reads back as the shortcut that was stored", () => {
  assert.equal(commandFor("Custom", [0x80, 2, 1, 0x64]), "Keyboard: Ctrl+IntlBackslash");
  assert.deepEqual(bindingFor("Keyboard: Ctrl+IntlBackslash"), { kind: "keyboard", key: 0x64, modifiers: 1 });
});

test("every numpad key can be picked for a Logitech button and reads back as the same key", () => {
  assert.deepEqual(NUMPAD.map((key) => key.usage).sort((a, b) => a - b), Array.from({ length: 16 }, (_, i) => 0x54 + i));
  const offered = LOGITECH_COMMANDS.find((section) => section.title === "Numpad")!.options.map((option) => option.value);
  for (const { name, usage } of NUMPAD) {
    assert.ok(offered.includes(`Keyboard: ${name}`), name);
    assert.deepEqual(bindingFor(`Keyboard: Ctrl+${name}`), { kind: "keyboard", key: usage, modifiers: 1 });
    assert.equal(commandFor("Custom", [0x80, 2, 0, usage]), `Keyboard: ${name}`);
    assert.equal(commandFor("Custom", [0x80, 2, 1, usage]), `Keyboard: Ctrl+${name}`);
  }
});

test("numpad keys are stored in macros and read back", async () => {
  let stored: number[][] = [[]];
  const client = {
    readStatus: async () => ({ via: { protocolVersion: 12 } }),
    readMacros: async () => ({ count: 1, bufferSize: 200, macros: stored }),
    writeMacros: async (next: number[][]) => { stored = next; },
  };
  const steps = [s("Numpad0", true, 20), s("Numpad0", false, 30), s("NumpadAdd", true, 20), s("NumpadAdd", false, 30)];
  await viaMacroOp(client, "save", { slot: 0, steps });
  assert.deepEqual(await viaMacroOp(client, "read", { slot: 0 }), steps);
  assert.deepEqual(stepsToChords([s("NumpadEnter", true), s("NumpadEnter", false)]).map((chord) => chord.key), [0x58]);
});

test("a macro of the most steps the editor allows fits one sector with every delay set", () => {
  const { maxSteps } = macroPanel(logitech({ logitechMacroSupport: { sectorSize: 255, buttonCount: 5 } }))!;
  const taps = (steps: number) => Array.from({ length: steps / 2 }, () => [s("A", true, 20), s("A", false, 20)]).flat();
  const entry = onboardMacroEntry({ button: 3, steps: taps(maxSteps) }, maxSteps);
  for (const kind of ["once", "hold", "sequence"] as const) {
    assert.doesNotThrow(() => encodeMacroSector(255, entry.steps, { kind }));
  }
  assert.throws(() => encodeMacroSector(255, stepsToChords(taps(maxSteps + 2)), { kind: "hold" }), /too long/);
});

test("a wait at the start does not count as one of the steps a macro may have", () => {
  const { maxSteps } = macroPanel(logitech({ logitechMacroSupport: { sectorSize: 255, buttonCount: 5 } }))!;
  const taps = (steps: number) => Array.from({ length: steps / 2 }, () => [s("A", true, 20), s("A", false, 20)]).flat();
  const full = onboardMacroEntry({ button: 3, steps: [s(PAUSE, false, 300), ...taps(maxSteps)] }, maxSteps);
  assert.doesNotThrow(() => encodeMacroSector(255, full.steps, { kind: "once" }));
  const half = [s(PAUSE, false, 300), ...taps(maxSteps / 2)];
  const both = onboardMacroEntry({ button: 3, kind: "sequence", steps: half, release: half }, maxSteps);
  assert.doesNotThrow(() => encodeMacroSector(255, both.steps, { kind: "sequence", release: both.release }));
  assert.throws(() => onboardMacroEntry({ button: 3, steps: taps(maxSteps + 2) }, maxSteps), /at most 40/);
});

test("mice that store the wait before each event get and give back the wait after it", () => {
  const steps = [s("A", true, 20), s("A", false, 500), s("B", true, 30), s("B", false, 40)];
  const events = [s("A", true), s("A", false, 20), s("B", true, 500), s("B", false, 30)];
  assert.deepEqual(waitsBefore(steps), events);
  assert.deepEqual(waitsAfter(events), [...steps.slice(0, 3), s("B", false)]);
  const late = [s(PAUSE, false, 300), s("A", true, 10), s("A", false)];
  assert.deepEqual(waitsBefore(late), [s("A", true, 300), s("A", false, 10)]);
  assert.deepEqual(waitsAfter(waitsBefore(late)), late);
});

test("only a mouse that can store a wait before the first key takes one", async () => {
  const late = [s(PAUSE, false, 300), s("A", true, 10), s("A", false)];
  const save = (driverName: string, steps: MacroStep[]) => macroOp({ key: "mock:m" } as any, { driverName }, "save", { slot: 0, button: 1, steps });
  assert.equal(await save("WallhackMouseHidClient", late), true);
  assert.equal(await save("WallhackMouseHidClient", []), true);
  await assert.rejects(save("WallhackMouseHidClient", [s(PAUSE, false, 300)]), /Record at least one key/);
  await assert.rejects(save("XiaomiHidClient", late), /wait before the first key/);
});

test("a VIA keyboard stores and reads back a wait before the first key", async () => {
  let stored: number[][] = [[]];
  const client = {
    readStatus: async () => ({ via: { protocolVersion: 12 } }),
    readMacros: async () => ({ count: 1, bufferSize: 200, macros: stored }),
    writeMacros: async (next: number[][]) => { stored = next; },
  };
  const steps = [s(PAUSE, false, 50), s("A", true, 20), s("A", false, 30)];
  await viaMacroOp(client, "save", { slot: 0, steps });
  assert.deepEqual(await viaMacroOp(client, "read", { slot: 0 }), steps);
});

test("a custom Xiaomi shortcut reads back as the keys that were stored", () => {
  assert.equal(xiaomiShortcut("Custom (Ctrl+Y)"), "Keyboard: Ctrl+Y");
  assert.equal(xiaomiShortcut("Custom (Ctrl+Shift+ONE)"), "Keyboard: Ctrl+Shift+1");
  assert.equal(xiaomiShortcut("Custom (SQR BRKT OPEN)"), "Keyboard: BracketLeft");
  assert.equal(xiaomiShortcut("Custom (NUMPAD 1)"), "Keyboard: Numpad1");
  assert.equal(xiaomiShortcut("Custom (R-Ctrl+Y)"), "Custom (R-Ctrl+Y)");
  assert.equal(xiaomiShortcut("Back"), "Back");
  assert.equal(xiaomiShortcut(null), null);
});

test("a macro stored on the mouse reads as Macro, an empty record does not", () => {
  assert.equal(commandFor("Custom", [0, 7, 0, 0]), "Macro");
  assert.equal(commandFor("Custom", [0, 3, 7, 0]), "Macro");
  assert.equal(commandFor("Custom", [0, 0, 0, 0]), "Custom");
});
