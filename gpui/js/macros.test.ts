import assert from "node:assert/strict";
import test from "node:test";

import { macroPanel, onboardMacroEntry, stepsToChords, type MacroStep } from "./macros";
import { commandFor } from "./lib/logitech-commands";

const s = (key: string, down: boolean, delay = 0): MacroStep => ({ key, down, delay });
const logitech = (extra: Record<string, unknown>) => ({ driverName: "LogitechHidppClient", methods: [], ...extra });

test("stepsToChords turns Ctrl+C into one chord with modifier 0x01", () => {
  assert.deepEqual(stepsToChords([s("Ctrl", true), s("C", true), s("C", false), s("Ctrl", false)]), [{ key: 0x06, modifiers: 0x01, delayMs: 0 }]);
});

test("stepsToChords keeps the delay before each chord", () => {
  assert.deepEqual(stepsToChords([s("A", true, 10), s("A", false, 20), s("B", true, 50), s("B", false, 10)]), [
    { key: 0x04, modifiers: 0, delayMs: 0 },
    { key: 0x05, modifiers: 0, delayMs: 50 },
  ]);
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
  assert.equal(panel.maxSteps, 56);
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
    layer: "primary", button: 3, kind: "toggle", steps: [{ key: 0x04, modifiers: 0, delayMs: 0 }], release: [],
  });
  const sequence = onboardMacroEntry({ button: 3, steps: [], kind: "sequence", release: tap("B") }, 10);
  assert.deepEqual(sequence.release, [{ key: 0x05, modifiers: 0, delayMs: 0 }]);
  const late = onboardMacroEntry({ button: 3, steps: [], kind: "sequence", release: [s("B", true, 250), s("B", false)] }, 10);
  assert.deepEqual(late.release, [{ key: 0x05, modifiers: 0, delayMs: 250 }]);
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

test("a macro stored on the mouse reads as Macro, an empty record does not", () => {
  assert.equal(commandFor("Custom", [0, 7, 0, 0]), "Macro");
  assert.equal(commandFor("Custom", [0, 3, 7, 0]), "Macro");
  assert.equal(commandFor("Custom", [0, 0, 0, 0]), "Custom");
});
