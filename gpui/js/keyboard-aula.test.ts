import assert from "node:assert/strict";
import test from "node:test";
import {
  AULA_HFD_CUSTOM_LIGHTING_MODE,
  AULA_HFD_MINI60_HE_MAX_KEYS,
  AULA_HFD_SOCD_MODES,
  type AulaHfdCustomLedEntry,
  type AulaHfdGameModePatch,
  type AulaHfdGameModeSettings,
  type AulaHfdKeyBinding,
  type AulaHfdLightingPatch,
  type AulaHfdLightingState,
  type AulaHfdMagneticRtEntry,
  type AulaHfdMagneticRtPatch,
  type AulaHfdSocdPair,
} from "@openmouse/keyboard-protocol/aula";
import {
  AULA_FEATURES,
  aulaOp,
  aulaSections,
  isAulaHfdClient,
  isAulaKeyboardControl,
  writeAulaKeyboard,
} from "./keyboard-aula.ts";

function createFakeHfdClient() {
  let lighting: AulaHfdLightingState = {
    mode: 3,
    red: 255,
    green: 100,
    blue: 50,
    secondaryRed: 0,
    secondaryGreen: 0,
    secondaryBlue: 0,
    randomColor: false,
    brightness: 3,
    speed: 2,
    direction: 0,
  };
  let gameMode: AulaHfdGameModeSettings = {
    disableWinKey: false,
    disableAltTab: false,
    disableAltF4: false,
    sleepMinutes: 5,
    pollingRateHz: 1000,
    systemMode: "windows",
    topDeadzoneMm: 0.1,
    bottomDeadzoneMm: 0.1,
    stabilityMode: false,
    autoCalibration: true,
    nkroEnabled: true,
    raw: new Uint8Array(56),
  };
  const customLed = new Map<number, AulaHfdCustomLedEntry>(
    AULA_HFD_MINI60_HE_MAX_KEYS.map((key) => [key.slot, { slot: key.slot, red: 255, green: 255, blue: 255 }]),
  );
  const rt = new Map<number, AulaHfdMagneticRtEntry>(
    AULA_HFD_MINI60_HE_MAX_KEYS.map((key) => [key.slot, {
      slot: key.slot,
      axisType: 5,
      actuationMm: 1.5,
      rapidTriggerEnabled: false,
      pressRtMm: 0,
      releaseRtMm: 0,
      continuousRt: false,
      rampageMode: false,
    }]),
  );
  const mainMatrix = new Map<number, AulaHfdKeyBinding>(
    AULA_HFD_MINI60_HE_MAX_KEYS.map((key) => [key.slot, { slot: key.slot, kind: "default" }]),
  );
  const fnMatrix = new Map<number, AulaHfdKeyBinding>(
    AULA_HFD_MINI60_HE_MAX_KEYS.map((key) => [key.slot, { slot: key.slot, kind: "default" }]),
  );

  const matrixFor = (layer: "main" | "fn" = "main") => (layer === "fn" ? fnMatrix : mainMatrix);

  return {
    device: { vendorId: 0x0c45, productId: 0xfefc },
    async readStatus() {
      return {
        aulaHfd: {
          gameMode: { ...gameMode },
          lighting: { ...lighting },
          verified: true,
        },
      };
    },
    async setLighting(patch: AulaHfdLightingPatch) {
      lighting = { ...lighting, ...patch };
      return { ...lighting };
    },
    async readCustomLed() {
      return [...customLed.values()];
    },
    async setCustomLed(entries: readonly AulaHfdCustomLedEntry[]) {
      for (const entry of entries) customLed.set(entry.slot, { ...entry });
      lighting = { ...lighting, mode: AULA_HFD_CUSTOM_LIGHTING_MODE };
      return entries.map((e) => ({ ...e }));
    },
    async readMagneticRt() {
      return [...rt.values()];
    },
    async setMagneticRt(updates: readonly AulaHfdMagneticRtPatch[]) {
      for (const u of updates) {
        const prev = rt.get(u.slot)!;
        const rapidTriggerEnabled = u.rapidTriggerEnabled ?? prev.rapidTriggerEnabled;
        rt.set(u.slot, {
          ...prev,
          actuationMm: u.actuationMm ?? prev.actuationMm,
          rapidTriggerEnabled,
          pressRtMm: rapidTriggerEnabled ? (u.pressRtMm ?? prev.pressRtMm) : 0,
          releaseRtMm: rapidTriggerEnabled ? (u.releaseRtMm ?? prev.releaseRtMm) : 0,
          continuousRt: rapidTriggerEnabled ? (u.continuousRt ?? prev.continuousRt) : false,
        });
      }
      return [...rt.values()];
    },
    async readKeyMatrix(layer: "main" | "fn" = "main") {
      return [...matrixFor(layer).values()];
    },
    async setKeyMatrix(bindings: readonly AulaHfdKeyBinding[], layer: "main" | "fn" = "main") {
      const m = matrixFor(layer);
      for (const b of bindings) m.set(b.slot, b);
      return [...m.values()];
    },
    async setSocdPair(pair: AulaHfdSocdPair) {
      mainMatrix.set(pair.slot1, { slot: pair.slot1, kind: "socd", mode: pair.mode, hidKey1: pair.hidKey1, hidKey2: pair.hidKey2 });
      mainMatrix.set(pair.slot2, { slot: pair.slot2, kind: "socd", mode: pair.mode, hidKey1: pair.hidKey1, hidKey2: pair.hidKey2 });
      return [...mainMatrix.values()];
    },
    async setGameMode(patch: AulaHfdGameModePatch) {
      gameMode = { ...gameMode, ...patch };
      return { ...gameMode };
    },
  };
}

test("isAulaHfdClient and isAulaKeyboardControl route both AULA families cleanly", () => {
  assert.equal(isAulaHfdClient(createFakeHfdClient()), true);
  assert.equal(isAulaHfdClient({ readKeymap() {}, readPerKeyRgb() {} }), false);
  assert.deepEqual(AULA_FEATURES, { actuation: true, remap: true, lighting: true });
  assert.equal(isAulaKeyboardControl("control:aula.hfd.system"), true);
  assert.equal(isAulaKeyboardControl("control:aula.kb.system"), true);
  assert.equal(isAulaKeyboardControl("control:mchose.kb.profile"), false);
});

test("HFD lighting reads, toggles off/on remembering previous effect, and validates input", async () => {
  const client = createFakeHfdClient();
  const initial = await aulaOp(client, "lighting", {}) as any;
  assert.equal(initial.on, true);
  assert.equal(initial.effect, 3);
  assert.equal(initial.brightness, 60);
  assert.equal(initial.speedMax, 5);
  assert.deepEqual(initial.rgb, [255, 100, 50]);
  assert.equal(initial.effects.length, 20);

  const off = await aulaOp(client, "setLighting", {
    on: false,
    effect: 5,
    brightness: 100,
    speed: 4,
    rainbow: true,
    rgb: [10, 20, 30],
  }) as any;
  assert.equal(off.on, false);
  assert.equal(off.effect, 5);
  assert.equal(off.brightness, 100);
  assert.equal(off.rainbow, true);

  await assert.rejects(
    () => aulaOp(client, "setLighting", { on: true, effect: 99, brightness: 50, speed: 1, rainbow: false, rgb: [0, 0, 0] }),
    RangeError,
  );
});

test("HFD per-key RGB reads all 61 keys and switches lighting to Custom mode on write", async () => {
  const client = createFakeHfdClient();
  const colours = await aulaOp(client, "keyColours", {}) as any;
  assert.equal(colours.keys.length, 61);
  assert.equal(await aulaOp(client, "save", {}), true);

  const res = await aulaOp(client, "setKeyColours", { keys: [49, 51], rgb: [255, 0, 0] }) as any;
  assert.deepEqual(res.keys, [{ col: 49, colour: [255, 0, 0] }, { col: 51, colour: [255, 0, 0] }]);
  assert.equal(res.lights.effect, AULA_HFD_CUSTOM_LIGHTING_MODE);

  await assert.rejects(
    () => aulaOp(client, "setKeyColours", { keys: [999], rgb: [255, 0, 0] }),
    RangeError,
  );
});

test("HFD keys, remapping, and magnetic actuation / rapid trigger / continuous RT work end to end", async () => {
  const client = createFakeHfdClient();
  const board = await aulaOp(client, "keys", { layer: 0 }) as any;
  assert.equal(board.keys.length, 61);
  assert.deepEqual(board.layerNames, ["Normal", "Fn"]);
  assert.equal(board.stored, true);

  const remapped = await aulaOp(client, "setKey", { layer: 0, row: 2, col: 49, code: 0x05 }) as any;
  assert.equal(remapped.label, "B");
  const disabled = await aulaOp(client, "setKey", { layer: 1, row: 2, col: 49, code: 0x01000000 }) as any;
  assert.equal(disabled.label, "Disabled");

  await assert.rejects(
    () => aulaOp(client, "setActuation", { keys: [[2, 49]], patch: { rtPress: 0.1 } }),
    /Rapid trigger mode/,
  );

  const updated = await aulaOp(client, "setActuation", {
    keys: [[2, 49]],
    patch: { travel: 0.4, mode: 2, rtPress: 0.08, rtRelease: 0.12 },
  }) as any[];
  assert.deepEqual(updated[0].actuation, { travel: 0.4, rtPress: 0.08, rtRelease: 0.12, mode: 2 });

  const reset = await aulaOp(client, "setActuation", {
    keys: [[2, 49]],
    patch: { mode: 0 },
  }) as any[];
  assert.equal(reset[0].actuation.mode, 0);
  assert.equal(reset[0].actuation.rtPress, 0);
});

test("aulaSections and writeAulaKeyboard isolate HFD SOCD pairs and update game-mode settings", async () => {
  const client = createFakeHfdClient();
  await writeAulaKeyboard(client, "control:aula.hfd.pair.ad", AULA_HFD_SOCD_MODES.lastInputPriority);
  await writeAulaKeyboard(client, "control:aula.hfd.pair.ws", AULA_HFD_SOCD_MODES.cancel);
  await writeAulaKeyboard(client, "control:aula.hfd.system", 1);
  await writeAulaKeyboard(client, "control:aula.hfd.topDeadzone", 0.25);
  await writeAulaKeyboard(client, "control:aula.hfd.sleep", 10);
  await writeAulaKeyboard(client, "control:aula.hfd.lockWin", true);

  let sections = await aulaSections(await client.readStatus(), client);
  const byId = new Map(sections.flatMap((s: any) => s.controls.map((c: any) => [c.id, c] as const)));
  assert.equal(byId.get("aula.hfd.pair.ad")?.current, AULA_HFD_SOCD_MODES.lastInputPriority);
  assert.equal(byId.get("aula.hfd.pair.ws")?.current, AULA_HFD_SOCD_MODES.cancel);
  assert.equal(byId.get("aula.hfd.system")?.current, 1);
  assert.equal(byId.get("aula.hfd.topDeadzone")?.current, 0.25);
  assert.equal(byId.get("aula.hfd.sleep")?.current, 10);
  assert.equal(byId.get("aula.hfd.lockWin")?.current, true);

  // Turning off A/D leaves W/S untouched.
  await writeAulaKeyboard(client, "control:aula.hfd.pair.ad", 0);
  sections = await aulaSections(await client.readStatus(), client);
  const after = new Map(sections.flatMap((s: any) => s.controls.map((c: any) => [c.id, c] as const)));
  assert.equal(after.get("aula.hfd.pair.ad")?.current, 0);
  assert.equal(after.get("aula.hfd.pair.ws")?.current, AULA_HFD_SOCD_MODES.cancel);

  await assert.rejects(() => writeAulaKeyboard(client, "control:aula.hfd.sleep", 99), RangeError);
  await assert.rejects(() => writeAulaKeyboard(client, "control:aula.hfd.topDeadzone", 2), RangeError);
  await assert.rejects(() => writeAulaKeyboard({ setGameMode() {} }, "control:aula.hfd.system", 1), /AULA HFD/);
});

test("HFD brightness stepping is directional across the 5 hardware levels", async () => {
  const client = createFakeHfdClient();
  // Initial brightness is level 3 (60%); stepping to 50% must dim to level 2 (40%).
  const dimmed = await aulaOp(client, "setLighting", {
    on: true, effect: 3, brightness: 50, speed: 2, rainbow: false, rgb: [255, 100, 50],
  }) as any;
  assert.equal(dimmed.brightness, 40);

  // Unchanged percentage keeps the current hardware level.
  const same = await aulaOp(client, "setLighting", {
    on: true, effect: 3, brightness: 40, speed: 2, rainbow: false, rgb: [255, 100, 50],
  }) as any;
  assert.equal(same.brightness, 40);

  // Stepping from 40% to 50% must brighten to level 3 (60%).
  const brighter = await aulaOp(client, "setLighting", {
    on: true, effect: 3, brightness: 50, speed: 2, rainbow: false, rgb: [255, 100, 50],
  }) as any;
  assert.equal(brighter.brightness, 60);
});

test("HFD modifier-bearing bindings and Fn-layer defaults preserve identity", async () => {
  const client = createFakeHfdClient();
  // Store Ctrl+C on C (slot 67, default usage 0x06).
  await client.setKeyMatrix([{ slot: 67, kind: "keyboard", hidUsage: 0x06, modMask: 0x01 }], "main");
  const mainBoard = await aulaOp(client, "keys", { layer: 0 }) as any;
  const keyC = mainBoard.keys.find((k: any) => k.col === 67);
  assert.equal(keyC.label, "Ctrl+C");
  assert.equal(keyC.code, 0x0106);
  assert.notEqual(keyC.code, keyC.standard);

  // Writing back a modifier-bearing code keeps modMask intact.
  const writtenMod = await aulaOp(client, "setKey", { layer: 0, row: 3, col: 67, code: 0x0106 }) as any;
  assert.equal(writtenMod.label, "Ctrl+C");
  assert.equal(writtenMod.code, 0x0106);

  // On Fn layer, `standard` is HFD_CODE_DEFAULT (0), so binding Fn+A to 0x04 differs from standard
  // and resetting with code 0 stores kind "default".
  const fnRemap = await aulaOp(client, "setKey", { layer: 1, row: 2, col: 49, code: 0x04 }) as any;
  assert.equal(fnRemap.label, "A");
  const fnBoard = await aulaOp(client, "keys", { layer: 1 }) as any;
  const fnA = fnBoard.keys.find((k: any) => k.col === 49);
  assert.equal(fnA.standard, 0);
  assert.notEqual(fnA.code, fnA.standard);

  const fnReset = await aulaOp(client, "setKey", { layer: 1, row: 2, col: 49, code: 0 }) as any;
  assert.equal(fnReset.code, 0);
  assert.equal(fnReset.label, "Default");
  const fnMatrix = await client.readKeyMatrix("fn");
  assert.deepEqual(fnMatrix.find((b) => b.slot === 49), { slot: 49, kind: "default" });
});

test("HFD SOCD display validates both slots, swaps reversed priority, and preserves unrelated remaps on Off", async () => {
  const client = createFakeHfdClient();
  // Partial SOCD (only slot 49, slot 51 remapped to E) must report Off (0).
  await client.setKeyMatrix([
    { slot: 49, kind: "socd", mode: AULA_HFD_SOCD_MODES.lastInputPriority, hidKey1: 0x04, hidKey2: 0x07 },
    { slot: 51, kind: "keyboard", hidUsage: 0x08, modMask: 0 },
  ], "main");
  let sections = await aulaSections(await client.readStatus(), client);
  let byId = new Map(sections.flatMap((s: any) => s.controls.map((c: any) => [c.id, c] as const)));
  assert.equal(byId.get("aula.hfd.pair.ad")?.current, 0);

  // Reversed pair with key1Priority (D wins) must display key2Priority (second key D wins).
  await client.setKeyMatrix([
    { slot: 49, kind: "socd", mode: AULA_HFD_SOCD_MODES.key1Priority, hidKey1: 0x07, hidKey2: 0x04 },
    { slot: 51, kind: "socd", mode: AULA_HFD_SOCD_MODES.key1Priority, hidKey1: 0x07, hidKey2: 0x04 },
  ], "main");
  sections = await aulaSections(await client.readStatus(), client);
  byId = new Map(sections.flatMap((s: any) => s.controls.map((c: any) => [c.id, c] as const)));
  assert.equal(byId.get("aula.hfd.pair.ad")?.current, AULA_HFD_SOCD_MODES.key2Priority);

  // Turning SOCD Off when slot 49 is an ordinary remap A->B must leave slot 49 intact.
  await client.setKeyMatrix([
    { slot: 49, kind: "keyboard", hidUsage: 0x05, modMask: 0 },
    { slot: 51, kind: "default" },
  ], "main");
  await writeAulaKeyboard(client, "control:aula.hfd.pair.ad", 0);
  const matrix = await client.readKeyMatrix("main");
  assert.deepEqual(matrix.find((b) => b.slot === 49), { slot: 49, kind: "keyboard", hidUsage: 0x05, modMask: 0 });
});

test("a control of the other AULA keyboard family is refused", async () => {
  const hfd = createFakeHfdClient();
  await assert.rejects(() => writeAulaKeyboard(hfd, "control:aula.kb.sideMode", 1, { aula: {} }), /HERO 68 XS/);
  await assert.rejects(() => writeAulaKeyboard({}, "control:aula.hfd.system", 1), /HFD/);
});

test("HFD remembered lighting effect is scoped per physical device", async () => {
  const boardA = createFakeHfdClient();
  const boardB = createFakeHfdClient();
  await aulaOp(boardA, "setLighting", {
    on: false, effect: 5, brightness: 60, speed: 2, rainbow: false, rgb: [255, 0, 0],
  }, "dev-a|tok-a");
  await aulaOp(boardB, "lighting", {}, "dev-b|tok-b");

  const readA = await aulaOp(boardA, "lighting", {}, "dev-a|tok-a") as any;
  assert.equal(readA.on, false);
  assert.equal(readA.effect, 5);
});
