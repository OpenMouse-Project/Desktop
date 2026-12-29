import assert from "node:assert/strict";
import test from "node:test";

import { connectKeyboard, describeKeyboard, keyboardOp } from "./keyboards";
import { AttackSharkR82HEKeyboardHidClient } from "@openmouse/keyboard-protocol/drivers/attackshark/hid";

const R82 = 2844;
const X68 = 2902;
const UNAVAILABLE = /This app can't change that on this keyboard yet\./;
const supportsActuation = typeof (AttackSharkR82HEKeyboardHidClient.prototype as any).writeActuationSlots === "function";
const featureTest = (name: string, fn: () => Promise<void>) => test(name, { skip: !supportsActuation }, fn);

const SLOTS: Record<number, Record<number, number[]>> = {
  [R82]: { 0: [0, 0, 0x29, 0], 6: [0, 0, 0x3a, 0], 1: [0, 0, 0x35, 0], 9: [0, 0, 0x04, 0], 41: [0, 0, 0x2c, 0], 59: [10, 1, 0, 0], 89: [0, 0, 0x4f, 0], 91: [3, 0, 0xe2, 0], 96: [13, 3, 1, 0] },
  [X68]: { 6: [0, 0, 0x3a, 0], 1: [0, 0, 0x29, 0], 9: [0, 0, 0x04, 0], 41: [0, 0, 0x2c, 0], 65: [10, 1, 0, 0], 89: [0, 0, 0x4f, 0] },
};

function board(model: number, firmware: number, productId = 0x502d) {
  const keymap: Record<number, number[]> = { ...SLOTS[model] };
  const columns = [Array.from({ length: 128 }, (_, slot) => 100 + slot), Array.from({ length: 128 }, (_, slot) => 50 + slot)];
  const sent: Uint8Array[] = [];
  const answer = () => {
    const request = sent.at(-1)!;
    const reply = new Uint8Array(64);
    if (request[0] === 0x8f) reply.set([0x8f, model & 0xff, model >> 8, 0, 0, 0, 0, firmware & 0xff, firmware >> 8]);
    if (request[0] === 0x84) reply.set([0x84, 0, 0, 0, 0, 0, 0, 0x7b]);
    if (request[0] === 0x8a) for (let i = 0; i < 16; i += 1) reply.set(keymap[request[3]! * 16 + i] ?? [0, 0, 0, 0], i * 4);
    if (request[0] === 0xe5) columns[request[1]!]!.slice(request[3]! * 32, request[3]! * 32 + 32).forEach((count, i) => reply.set([count & 0xff, count >> 8], i * 2));
    return reply;
  };
  (globalThis as any).__host = {
    invoke: async () => "",
    hidSendFeatureReport: async (_key: string, _vendor: number, _product: number, _report: number, data: Uint8Array) => {
      const frame = Uint8Array.from(data);
      sent.push(frame);
      if (frame[0] !== 0x65) return;
      const paged = frame[2] === 1;
      const first = paged ? frame[3]! * 28 : frame[3]!;
      for (let i = 0; i < (paged ? 28 : 1) && first + i < 128; i += 1) columns[frame[1]!]![first + i] = frame[8 + i * 2]! | (frame[9 + i * 2]! << 8);
    },
    hidGetFeatureReport: async () => answer(),
  };
  const info: any = { key: `attackshark:${model}`, vendorId: 0x3151, productId, productString: "", manufacturerString: "", collections: [{ usagePage: 0xffff, usage: 2, children: [] }] };
  return {
    info, keymap, columns, sent,
    writes: () => sent.filter((frame) => frame[0] === 0x65),
    keys: () => keyboardOp(info, "keys", { layer: 0 }) as Promise<any>,
    set: (keys: unknown, patch: unknown) => keyboardOp(info, "setActuation", { keys, patch }) as Promise<any>,
  };
}

const find = (page: any, label: string) => page.keys.find((key: any) => key.label === label);
const place = (key: any) => [key.row, key.col, key.x, key.y];

featureTest("the R82 HE's keys sit where the board has them", async () => {
  const page = await board(R82, 0x0507).keys();
  assert.deepEqual(place(find(page, "Esc")), [0, 0, 0, 0]);
  assert.deepEqual(place(find(page, "F1")), [0, 1, 1, 0]);
  assert.deepEqual(place(find(page, "A")), [3, 1, 1, 3]);
  assert.deepEqual(place(find(page, "Space")), [5, 6, 6, 5]);
  assert.deepEqual(page.keys.map((key: any) => key.label), ["Esc", "`", "F1", "A", "Space", "Fn", "Right"]);
});

featureTest("the X68 HE's keys start at the top and have no F row", async () => {
  const page = await board(X68, 0x0314).keys();
  assert.deepEqual(place(find(page, "Esc")), [1, 0, 0, 0]);
  assert.deepEqual(place(find(page, "A")), [3, 1, 1, 2]);
  assert.deepEqual(place(find(page, "Space")), [5, 6, 6, 4]);
  assert.deepEqual(page.keys.map((key: any) => key.label), ["Esc", "A", "Space", "Fn", "Right"]);
});

featureTest("travel follows the scale of the firmware", async () => {
  for (const [model, firmware, step, travel, release] of [[R82, 0x0507, 0.005, 0.545, 0.295], [X68, 0x0500, 0.005, 0.545, 0.295], [X68, 0x0314, 0.01, 1.09, 0.59], [R82, 0x0300, 0.01, 1.09, 0.59]] as const) {
    const page = await board(model, firmware).keys();
    assert.deepEqual(page.fields.map(({ id, name, min, max, step }: any) => ({ id, name, min, max, step })), [
      { id: "travel", name: "Actuation point", min: 0.1, max: 3.3, step },
      { id: "release", name: "Release point", min: 0.1, max: 3.3, step },
    ]);
    assert.deepEqual(find(page, "A").actuation, { travel, release });
    const { layer, layers, width, stored, modes, categories } = page;
    assert.deepEqual({ layer, layers, width, stored, modes, categories }, { layer: 0, layers: 1, width: 15, stored: true, modes: [], categories: [] });
  }
});

featureTest("keys with a combination, media, macro or other action get a short label", async () => {
  const keyboard = board(X68, 0x0314);
  Object.assign(keyboard.keymap, {
    7: [0, 0xe0, 0x06, 0], 8: [0, 0, 0xe3, 0x07], 13: [3, 0, 0xe9, 0], 14: [3, 0, 0x23, 0x02], 15: [3, 0, 0xff, 0xff],
    16: [9, 0, 2, 0], 19: [1, 0, 1, 0], 20: [13, 2, 1, 0], 21: [10, 3, 0, 0], 22: [99, 0, 0, 0],
  });
  const labels = new Map((await keyboard.keys()).keys.map((key: any) => [key.col * 6 + key.row, key.label]));
  assert.deepEqual([7, 8, 13, 14, 15, 16, 19, 20, 21, 22].map((slot) => labels.get(slot)),
    ["LCtrl+C", "LWin+D", "Volume up", "Browser home", "Media", "Macro", "Mouse", "Light", "Special", "Special"]);
});

featureTest("the labels come from the keymap of the system the app runs on", async () => {
  const before = Object.getOwnPropertyDescriptor(globalThis, "navigator")!;
  try {
    for (const [userAgent, layer] of [["Windows", 0], ["Linux", 0], ["Macintosh", 1]] as const) {
      Object.defineProperty(globalThis, "navigator", { value: { userAgent }, configurable: true });
      const keyboard = board(X68, 0x0314);
      await keyboard.keys();
      assert.deepEqual([...new Set(keyboard.sent.filter((frame) => frame[0] === 0x8a).map((frame) => frame[4]))], [layer], userAgent);
    }
  } finally {
    Object.defineProperty(globalThis, "navigator", before);
  }
});

featureTest("a change is written in the keyboard's own steps and leaves other keys alone", async () => {
  for (const [model, firmware, values] of [
    [R82, 0x0507, [[0.1, 20], [0.285, 57], [1.335, 267], [2.3, 460], [3.3, 660]]],
    [X68, 0x0314, [[0.1, 10], [0.29, 29], [0.57, 57], [1.15, 115], [3.3, 330]]],
  ] as const) {
    for (const [mm, count] of values) {
      const keyboard = board(model, firmware);
      const [travel, release] = keyboard.columns.map((column) => [...column]);
      const done = await keyboard.set([[3, 1], [5, 6]], { travel: mm, release: mm });
      assert.deepEqual(done, [
        { row: 3, col: 1, actuation: { travel: mm, release: mm } },
        { row: 5, col: 6, actuation: { travel: mm, release: mm } },
      ]);
      for (const column of [travel!, release!]) column[9] = column[41] = count;
      assert.deepEqual(keyboard.columns, [travel, release]);
    }
  }
});

featureTest("changing only the release point leaves the actuation point alone", async () => {
  const keyboard = board(X68, 0x0314);
  const travel = [...keyboard.columns[0]!];
  assert.deepEqual(await keyboard.set([[3, 1]], { release: 0.8 }), [{ row: 3, col: 1, actuation: { travel: 1.09, release: 0.8 } }]);
  assert.deepEqual(keyboard.columns[0], travel);
  assert.equal(keyboard.columns[1]![9], 80);
  assert.ok(keyboard.writes().length > 0 && keyboard.writes().every((frame) => frame[1] === 1));
});

featureTest("keys and values the keyboard can't take are refused before anything is written", async () => {
  const good = { travel: 1 };
  const refused: [number, number, unknown, unknown][] = [
    [X68, 0x0314, [], good],
    [X68, 0x0314, undefined, good],
    [X68, 0x0314, [[0, 1]], good],
    [X68, 0x0314, [[2, 5]], good],
    [X68, 0x0314, [[3, 1], [9, 9]], good],
    [X68, 0x0314, [[3, 1], [3, 1]], good],
    [X68, 0x0314, [9], good],
    [R82, 0x0507, [[1, 15]], good],
    [X68, 0x0314, [[3, 1]], {}],
    [X68, 0x0314, [[3, 1]], undefined],
    [X68, 0x0314, [[3, 1]], { travel: 1, mode: 1 }],
    [X68, 0x0314, [[3, 1]], { travel: Number.NaN }],
    [X68, 0x0314, [[3, 1]], { travel: "1" }],
    [X68, 0x0314, [[3, 1]], { travel: 1, release: null }],
    [X68, 0x0314, [[3, 1]], { travel: 0.09 }],
    [X68, 0x0314, [[3, 1]], { travel: 3.31 }],
    [X68, 0x0314, [[3, 1]], { travel: 1, release: 1.005 }],
    [R82, 0x0507, [[3, 1]], { release: 1.002 }],
    [R82, 0x0507, [[3, 1]], { travel: 1, release: 3.305 }],
  ];
  for (const [model, firmware, keys, patch] of refused) {
    const keyboard = board(model, firmware);
    await assert.rejects(keyboard.set(keys, patch), RangeError, JSON.stringify([keys, patch]));
    assert.equal(keyboard.writes().length, 0);
  }
  await assert.rejects(board(X68, 0x0314).set([[3, 1]], { travel: 1.005 }), /Actuation point must be 0\.1 to 3\.3 mm in 0\.01 mm steps\./);
  await assert.rejects(board(R82, 0x0507).set([[3, 1]], { release: 4 }), /Release point must be 0\.1 to 3\.3 mm in 0\.005 mm steps\./);
});

featureTest("the page shows the settings on firmware that supports actuation", async () => {
  for (const model of [R82, X68]) {
    const { status } = await connectKeyboard(board(model, 0x0314).info) as any;
    assert.deepEqual(status.keyboardFeatures, { actuation: true });
    assert.equal(status.ui.settingsReady, true);
  }
});

featureTest("a keyboard is asked for its model once per action", async () => {
  for (const model of [R82, X68]) {
    const keyboard = board(model, 0x0314);
    await keyboard.keys();
    assert.equal(keyboard.sent.filter((frame) => frame[0] === 0x8f).length, 1);
  }
});

test("the page shows only where the settings can be changed", async () => {
  for (const model of [R82, X68]) {
    const old = board(model, 0x0200);
    assert.equal((await connectKeyboard(old.info) as any).status.keyboardFeatures, null);
    await assert.rejects(old.keys(), UNAVAILABLE);
    await assert.rejects(old.set([[3, 1]], { travel: 1 }), UNAVAILABLE);
    assert.ok(old.sent.every((frame) => frame[0] === 0x8f));
  }
});

test("the K85 has no page and nothing is sent to it", async () => {
  const readout: any = describeKeyboard("k85", "Attack Shark", { brand: "Attack Shark", name: "Attack Shark K85", ui: { settingsReady: true } });
  assert.equal(readout.status.keyboardFeatures, null);
  const keyboard = board(1466, 0x0201, 0x4015);
  await assert.rejects(keyboard.keys(), UNAVAILABLE);
  await assert.rejects(keyboard.set([[3, 1]], { travel: 1 }), UNAVAILABLE);
  assert.equal(keyboard.sent.length, 0);
});
