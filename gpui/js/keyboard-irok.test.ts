import assert from "node:assert/strict";
import test from "node:test";
import { formatMacro, irokOp, irokSections, parseMacro, writeIrokKeyboard } from "./keyboard-irok.ts";

test("IROK MG68 macro format/parse round-trips digits, minus, RWin, 0ms, and non-default delays", () => {
  const cases = [
    [
      { hid: 0x1e, press: true, delayMs: 20 },
      { hid: 0x1e, press: false, delayMs: 20 },
      { hid: 0x2d, press: true, delayMs: 20 },
      { hid: 0x2d, press: false, delayMs: 50 },
    ],
    [
      { hid: 0x04, press: true, delayMs: 5 },
      { hid: 0x04, press: false, delayMs: 100 },
    ],
    [
      { hid: 0xe7, press: true, delayMs: 20 },
      { hid: 0xe7, press: false, delayMs: 0 },
    ],
  ];
  for (const steps of cases) {
    const formatted = formatMacro(steps);
    assert.deepEqual(parseMacro(formatted), steps, `round-trip failed for ${formatted}`);
  }
});

test("IROK MG68 Desktop adapter scopes color cache, persists macro repeat, allows '=' and empty macro clear, and gates calibration", async () => {
  const storedMacros = new Map<number, { repeatCount: number; steps: any[] }>([
    [0, { repeatCount: 5, steps: [{ hid: 0x04, press: true, delayMs: 20 }, { hid: 0x04, press: false, delayMs: 20 }] }],
  ]);
  let failNextColor = false;
  let failNextCal = false;
  let lastClearArgs: any = null;
  const makeClient = () => ({
    device: { productId: 0x502d },
    readPollingRate: async () => 8000,
    readKeyboardInfo: async () => ({ touchGuard: false, rtStabilization: 0 }),
    readKeyModes: async () => Array(126).fill(0),
    readSleepTime: async () => null,
    readCharging: async () => null,
    readLighting: async () => ({ effect: 1, speed: 0, brightness: 4, direction: 0, rainbow: false, rgb: { r: 255, g: 255, b: 255 } }),
    setCustomKeyColors: async () => {
      if (failNextColor) throw new Error("write failed");
      return { effect: 13, speed: 0, brightness: 4, direction: 0, rainbow: false, rgb: { r: 0, g: 0, b: 0 } };
    },
    readMacro: async (slot: number) => storedMacros.get(slot) ?? { repeatCount: 1, steps: [] },
    writeMacro: async (slot: number, steps: any[], _mode: number, repeatCount: number) => {
      const m = { repeatCount, steps };
      storedMacros.set(slot, m);
      return m;
    },
    clearAdvancedKey: async (slot: number, hid: number) => { lastClearArgs = [slot, hid]; },
    startCalibration: async () => { if (failNextCal) throw new Error("cal failed"); },
    endCalibration: async () => {},
    readLiveTravel: async () => [],
    factoryReset: async () => {},
  });

  const client = makeClient();
  const sections = await irokSections(client, "dev-a");
  const macroCtrl = sections.find((s) => s.title === "Macros")!.controls.find((c: any) => c.id === "irok.kb.macro.0") as any;
  assert.equal(macroCtrl.optional, true);
  assert.equal(sections.find((s) => s.title === "Advanced keys (MT / TGL / DKS)")!.controls.length, 1);

  await writeIrokKeyboard(client, "dev-a", "control:irok.kb.macro.0", "B");
  assert.equal(storedMacros.get(0)!.repeatCount, 5);
  await writeIrokKeyboard(client, "dev-a", "control:irok.kb.macroRepeat.0", 3);
  assert.equal(storedMacros.get(0)!.repeatCount, 3);
  await writeIrokKeyboard(client, "dev-a", "control:irok.kb.adv.spec", "73==");
  assert.deepEqual(lastClearArgs, [73, 0x2e]);

  failNextColor = true;
  await assert.rejects(() => irokOp(client, "dev-a", "setKeyColours", { keys: [9], rgb: [255, 0, 0] }));
  const afterFail = (await irokOp(client, "dev-a", "keyColours", {})) as any;
  assert.deepEqual(afterFail.keys.find((k: any) => k.col === 9).colour, [255, 255, 255]);

  failNextColor = false;
  await irokOp(client, "dev-a", "setKeyColours", { keys: [9], rgb: [255, 0, 0] });
  const devB = (await irokOp(client, "dev-b", "keyColours", {})) as any;
  assert.deepEqual(devB.keys.find((k: any) => k.col === 9).colour, [255, 255, 255]);
  await writeIrokKeyboard(client, "dev-a", "control:irok.kb.factoryReset", 1);
  const afterReset = (await irokOp(client, "dev-a", "keyColours", {})) as any;
  assert.deepEqual(afterReset.keys.find((k: any) => k.col === 9).colour, [255, 255, 255]);

  failNextCal = true;
  await assert.rejects(() => writeIrokKeyboard(client, "dev-a", "control:irok.kb.calibrate", 0));
  const afterFailedCal = await irokSections(client, "dev-a");
  const calCtrl = afterFailedCal.find((s) => s.title === "Calibration")!.controls[0] as any;
  assert.equal(calCtrl.options[1].value, 0);

  // Persisted per-key colours load on first readKeyColours call (simulated restart via fresh deviceKey)
  const store = new Map<string, string>([
    ["openmouse-irok-key-colors-v1:dev-restarted", JSON.stringify({ "9": { r: 255, g: 0, b: 0 } })],
  ]);
  const prevStorage = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  Object.defineProperty(globalThis, "localStorage", {
    configurable: true,
    value: {
      getItem: (k: string) => store.get(k) ?? null,
      setItem: (k: string, v: string) => store.set(k, v),
      removeItem: (k: string) => store.delete(k),
    },
  });
  try {
    const restarted = (await irokOp(client, "dev-restarted", "keyColours", {})) as any;
    assert.deepEqual(restarted.keys.find((k: any) => k.col === 9).colour, [255, 0, 0]);
  } finally {
    if (prevStorage) Object.defineProperty(globalThis, "localStorage", prevStorage);
    else delete (globalThis as any).localStorage;
  }
});
