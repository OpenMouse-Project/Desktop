import assert from "node:assert/strict";
import test, { type TestContext } from "node:test";
import { IROK_MG68_FN_FACTORY_DEFAULTS, IROK_MG68_KEYS } from "@openmouse/keyboard-protocol/attackshark";
import { forgetIrokConnections, formatMacro, irokOp, irokSections, parseMacro, writeIrokKeyboard } from "./keyboard-irok.ts";
import { connectKeyboard, keyboardOp, writeKeyboard } from "./keyboards";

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
  assert.deepEqual(parseMacro("+0x04 -0x04").map((step) => step.hid), [4, 4]);
  for (const text of ["0x04,0x05", "+0x04junk", "0x", "0x100", "0x0"]) assert.throws(() => parseMacro(text), /Unknown key/, text);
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
  assert.equal(sections.find((s) => s.title === "Advanced keys (MT / TGL / DKS)")!.controls.length, 2);

  await writeIrokKeyboard(client, "dev-a", "control:irok.kb.macro.0", "B");
  assert.equal(storedMacros.get(0)!.repeatCount, 5);
  await writeIrokKeyboard(client, "dev-a", "control:irok.kb.macroRepeat.0", 3);
  assert.equal(storedMacros.get(0)!.repeatCount, 3);
  await writeIrokKeyboard(client, "dev-a", "control:irok.kb.adv.spec", "===");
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

const READ_LIMIT_MS = 20000;
const WINDOWS_TICK_MS = 15.625;
const FN_SLOT = 65;
const slotOf = (label: string) => IROK_MG68_KEYS.find((key) => key.label === label)!.slot;

function mg68(t: TestContext, key: string, path = "port-1") {
  const columns = new Map<number, Uint8Array>();
  const column = (subop: number) => columns.get(subop) ?? columns.set(subop, new Uint8Array(512)).get(subop)!;
  const width = (subop: number) => (subop === 8 ? 4 : [5, 7, 9].includes(subop) ? 1 : 2);
  const keymap = new Uint8Array(4 * 512);
  const fn = new Uint8Array(512);
  const macros = Array.from({ length: 16 }, () => new Uint8Array(256).fill(0xff));
  const settings = new Uint8Array(64);
  const lighting = new Uint8Array(64);
  const sent: Uint8Array[] = [];
  const keyboard = { clock: 0, keepsFn: true, rate: 0 };
  let reply = new Uint8Array(64);
  const answer = (bytes: ArrayLike<number>) => {
    reply = new Uint8Array(64);
    reply.set(Array.from(bytes).slice(0, 64));
  };
  for (const { slot, hid } of IROK_MG68_KEYS) keymap.set(slot === FN_SLOT ? [10, 1, 0, 0] : [0, 0, hid, 0], slot * 4);
  for (const [slot, entry] of IROK_MG68_FN_FACTORY_DEFAULTS) fn.set(entry, slot * 4);
  lighting.set([0x87, 13, 0, 4, 7]);
  settings[0] = 0x89;

  const take = (frame: Uint8Array) => {
    const [command, a, b, c, d] = frame as unknown as number[];
    const data = frame.subarray(8);
    if (command === 0x8f) return answer([0x8f, 2504 & 0xff, 2504 >> 8, 0, 0, 0, 0, 2, 3]);
    if (command === 0x84) return answer([0x84, 1, 0, 0, 0, 0, 0, 0x7a]);
    if (command === 0x83) return answer([0x83, 0, keyboard.rate]);
    if (command === 0x87) return answer(lighting);
    if (command === 0x89) return answer(settings);
    if (command === 0x82) return answer([0x82, 100, 0]);
    if (command === 0x91) return answer([0x91]);
    if (command === 0x8a) return answer(keymap.subarray(b === 0xff ? d! * 512 + c! * 64 : d! * 512 + b! * 4));
    if (command === 0x90) return answer(fn.subarray(d! * 64));
    if (command === 0x8b) return answer(macros[a!]!.subarray(b! * 64));
    if (command === 0xe5) return answer(column(a!).subarray(b === 1 ? c! * 64 : c! * width(a!)));
    if (command === 0x07) lighting.set(frame.subarray(1, 8), 1);
    if (command === 0x09) settings.set(frame.subarray(1), 1);
    if (command === 0x0a) keymap.set(data.subarray(0, 4), frame[6]! * 512 + b! * 4);
    if (command === 0x10 && keyboard.keepsFn) fn.set(data.subarray(0, 4), c! * 4);
    if (command === 0x0b) macros[a!]!.set(data.subarray(0, Math.min(56, 256 - b! * 56)), b! * 56);
    if (command === 0x65) column(a!).set(data.subarray(0, b === 1 ? 56 : width(a!)), b === 1 ? c! * 56 : c! * width(a!));
    answer(frame);
  };
  const setTimer = globalThis.setTimeout;
  t.after(() => { globalThis.setTimeout = setTimer; });
  (globalThis as any).setTimeout = (run: () => void, ms = 0) => {
    if (ms >= READ_LIMIT_MS) return 0;
    keyboard.clock += (Math.ceil(ms / WINDOWS_TICK_MS) + 1) * WINDOWS_TICK_MS;
    queueMicrotask(run);
    return 0;
  };
  (globalThis as any).__host = {
    invoke: async () => "",
    hidSendFeatureReport: async (_key: string, _vendor: number, _product: number, _report: number, data: Uint8Array) => {
      keyboard.clock += 1;
      sent.push(Uint8Array.from(data));
      take(sent.at(-1)!);
    },
    hidGetFeatureReport: async () => {
      keyboard.clock += 1;
      return reply.slice();
    },
  };
  const info = (token: string): any => ({ key, connectionToken: token, vendorId: 0x3151, productId: 0x502d, productString: "", manufacturerString: "", collections: [{ usagePage: 0xffff, usage: 2, children: [] }] });
  const modes = column(7);
  const partners = column(9);
  return Object.assign(keyboard, {
    fn, keymap, modes, partners, sent,
    count: (command: number) => sent.filter((frame) => frame[0] === command).length,
    op: (op: string, args: any = {}, token = path) => keyboardOp(info(token), op, args) as Promise<any>,
    write: (id: string, value: unknown) => writeKeyboard(info(path), `control:irok.kb.${id}`, value) as Promise<any>,
    connect: () => connectKeyboard(info(path)) as Promise<any>,
  });
}

const controlIn = (readout: any, id: string) => readout.tabs.advanced.flatMap((section: any) => section.controls).find((c: any) => c.id === `irok.kb.${id}`);

test("restoring the Fn keys writes only what differs and leaves the Fn key alone", async (t) => {
  const keyboard = mg68(t, "fn-few");
  await keyboard.write("fnReset", 1);
  assert.equal(keyboard.count(0x10), 0);
  keyboard.fn.set([0, 0, 4, 0], slotOf("1") * 4);
  keyboard.fn.set([0, 0, 5, 0], slotOf("G") * 4);
  keyboard.fn.set([10, 1, 0, 0], FN_SLOT * 4);
  await keyboard.write("fnReset", 1);
  assert.deepEqual(keyboard.sent.filter((frame) => frame[0] === 0x10).map((frame) => frame[3]).sort(), [slotOf("1"), slotOf("G")].sort());
  assert.deepEqual([...keyboard.fn.subarray(slotOf("1") * 4, slotOf("1") * 4 + 4)], [0, 0, 0x3a, 0]);
  assert.deepEqual([...keyboard.fn.subarray(slotOf("G") * 4, slotOf("G") * 4 + 4)], [0, 0, 0, 0]);
  assert.deepEqual([...keyboard.fn.subarray(FN_SLOT * 4, FN_SLOT * 4 + 4)], [10, 1, 0, 0]);
});

test("restoring the Fn keys stays far below the time limit even when every key differs", async (t) => {
  const keyboard = mg68(t, "fn-all");
  for (const { slot } of IROK_MG68_KEYS) keyboard.fn.set([0, 0, 0x73, 0], slot * 4);
  await keyboard.write("fnReset", 1);
  for (const { slot } of IROK_MG68_KEYS.filter((key) => key.slot !== FN_SLOT)) {
    assert.deepEqual([...keyboard.fn.subarray(slot * 4, slot * 4 + 4)], [...(IROK_MG68_FN_FACTORY_DEFAULTS.get(slot) ?? [0, 0, 0, 0])]);
  }
  assert.ok(keyboard.clock < 0.7 * READ_LIMIT_MS, `took ${keyboard.clock} ms`);
});

test("a keyboard that does not keep the restored Fn keys is reported", async (t) => {
  const keyboard = mg68(t, "fn-refused");
  keyboard.keepsFn = false;
  keyboard.fn.set([0, 0, 4, 0], slotOf("1") * 4);
  await assert.rejects(keyboard.write("fnReset", 1), /did not restore every Fn key/);
});

test("key colours are found again on another port and unknown ones are reported", async (t) => {
  const keyboard = mg68(t, "colours");
  const colour = (page: any, label: string) => page.keys.find((key: any) => key.label === label).colour;
  assert.equal((await keyboard.op("keyColours")).coloursUnknown, true);
  await keyboard.op("setKeyColours", { keys: IROK_MG68_KEYS.map((key) => key.slot), rgb: [0, 0, 255] });
  await keyboard.op("setKeyColours", { keys: [slotOf("A")], rgb: [255, 0, 0] });
  const moved = await keyboard.op("keyColours", {}, "port-2");
  assert.equal(moved.coloursUnknown, false);
  assert.deepEqual([colour(moved, "A"), colour(moved, "D")], [[255, 0, 0], [0, 0, 255]]);
  await keyboard.op("setKeyColours", { keys: [slotOf("D")], rgb: [0, 255, 0] }, "port-2");
  const back = await keyboard.op("keyColours");
  assert.deepEqual([colour(back, "A"), colour(back, "D"), colour(back, "S")], [[255, 0, 0], [0, 255, 0], [0, 0, 255]]);
  await keyboard.write("factoryReset", 1);
  assert.equal((await keyboard.op("keyColours")).coloursUnknown, true);
});

test("macros are read once and again only after they may have changed", async (t) => {
  const keyboard = mg68(t, "macros");
  const reads = async (work: () => Promise<unknown>) => {
    const before = keyboard.count(0x8b);
    await work();
    return keyboard.count(0x8b) - before;
  };
  assert.equal(await reads(keyboard.connect), 64);
  assert.equal(await reads(() => keyboard.write("touchGuard", true)), 0);
  assert.equal(await reads(keyboard.connect), 0);
  const written = await keyboard.write("macro.2", "+Ctrl C -Ctrl");
  assert.equal(controlIn(written, "macro.2").current, "+LCtrl C -LCtrl");
  assert.equal(controlIn(await keyboard.connect(), "macro.2").current, "+LCtrl C -LCtrl");
  assert.equal(await reads(() => keyboard.write("factoryReset", 1)), 64);
  forgetIrokConnections(new Set());
  assert.equal(await reads(keyboard.connect), 64);
});

test("values that could not be read are not made up", async () => {
  const fail = async () => { throw new Error("no answer"); };
  const sections = await irokSections({
    readPollingRate: fail, readKeyboardInfo: fail, readKeyModes: fail, readSleepTime: fail, readCharging: fail,
    readMacro: async (slot: number) => (slot === 3 ? fail() : { repeatCount: 1, steps: [] }),
  }, "unread");
  const controls = new Map(sections.flatMap((section) => section.controls as any[]).map((c) => [c.id.replace("irok.kb.", ""), c]));
  for (const id of ["rate", "touchGuard", "rtStab", "pair.ad", "pair.ws", "pair.lr", "pair.ud"]) {
    assert.deepEqual([controls.get(id).kind, controls.get(id).current], ["choice", null], id);
  }
  assert.equal(controls.get("info.bindings").current, "Unknown");
  assert.equal(controls.get("info.macro.3").current, "Unknown");
  assert.equal(controls.has("macro.3") || controls.has("macroRepeat.3"), false);
  assert.equal(controls.get("macro.2").current, "");
});

test("opposing keys show other modes and other partners as Custom", async (t) => {
  const keyboard = mg68(t, "pairs");
  const [a, d, w, s] = ["A", "D", "W", "S"].map(slotOf) as [number, number, number, number];
  const shown = async () => {
    const readout = await keyboard.connect();
    return ["ad", "ws"].map((id) => controlIn(readout, `pair.${id}`).options.find((o: any) => o.value === controlIn(readout, `pair.${id}`).current).label);
  };
  assert.deepEqual(await shown(), ["Off", "Off"]);
  await keyboard.write("pair.ad", 7);
  assert.deepEqual(await shown(), ["Last input wins", "Off"]);
  keyboard.modes[a] = keyboard.modes[d] = 8;
  assert.deepEqual(await shown(), ["Custom", "Off"]);
  await keyboard.write("pair.ad", -1);
  assert.deepEqual([keyboard.modes[a], keyboard.modes[d]], [8, 8]);
  await keyboard.write("pair.ad", 0);
  assert.deepEqual(await shown(), ["Off", "Off"]);
  keyboard.modes[a] = keyboard.modes[w] = 7;
  [keyboard.partners[a], keyboard.partners[w], keyboard.partners[s]] = [w, a, 0];
  assert.deepEqual(await shown(), ["Custom", "Custom"]);
});

test("advanced bindings take key names and the page lists the keys that have one", async (t) => {
  const keyboard = mg68(t, "bindings");
  const bindings = (readout: any) => controlIn(readout, "info.bindings").current;
  assert.equal(bindings(await keyboard.connect()), "None");
  assert.equal(bindings(await keyboard.write("adv.spec", "G=mt:G,LCtrl,20")), "G (mod-tap)");
  assert.equal(keyboard.modes[slotOf("G")], 3);
  assert.equal(bindings(await keyboard.write("adv.spec", "9=tgl:E")), "9 (toggle), G (mod-tap)");
  assert.equal(bindings(await keyboard.write("adv.spec", "g=G")), "9 (toggle)");
  for (const spec of ["33=mt:G,LCtrl,20", "Fn=A", "F1=A", "mt:G", "=A"]) {
    await assert.rejects(keyboard.write("adv.spec", spec), /Start with the name of a key/, spec);
  }
});

test("the Fn key counts as unchanged and a key shows its whole combination", async (t) => {
  const keyboard = mg68(t, "labels");
  keyboard.keymap.set([0, 0xe0, 0x06, 0], slotOf("G") * 4);
  const page = await keyboard.op("keys", { layer: 0 });
  const fnKey = page.keys.find((key: any) => key.col === FN_SLOT);
  assert.deepEqual([fnKey.label, fnKey.standardLabel, fnKey.code === fnKey.standard], ["Fn", "Fn", true]);
  assert.equal(page.keys.find((key: any) => key.col === slotOf("G")).label, "LCtrl+C");
  for (const stored of [[0, 0, 0, 0], [10, 1, 0, 0]]) {
    keyboard.fn.set(stored, FN_SLOT * 4);
    const layer = await keyboard.op("keys", { layer: 1 });
    const key = layer.keys.find((k: any) => k.col === FN_SLOT);
    assert.equal(key.code, key.standard);
  }
});

test("no text on the page has a long dash", async (t) => {
  const keyboard = mg68(t, "dashes");
  const idle = await keyboard.connect();
  const running = await keyboard.write("calibrate", 0);
  assert.match(controlIn(running, "calibrate").options[0].label, /^Running/);
  assert.doesNotMatch(JSON.stringify([idle, running]), /[\u2013\u2014]/);
});
