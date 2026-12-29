import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import { LogitechHidppClient } from "@openmouse/protocol/drivers/logitech/hidpp";
import { dpiWatcherFor, dpiWatchLost, syncDpiConnections, type DpiChange } from "./dpi-watch";
import { withHidOpenLock } from "./native-hid/hid-open-lock";
import { connectToInterface, listCandidateInterfaces } from "./native-hid/scan";

const connected = new Map([["mouse", "usb1"], ["other", "usb2"]]);
const sent: DpiChange[] = [];
let arrived = () => {};
const host: any = { dpiChanged: (json: string) => { sent.push(JSON.parse(json)); arrived(); } };
(globalThis as any).__host = host;
afterEach(() => {
  syncDpiConnections(new Map());
  sent.length = 0;
});

async function nextDpiChange(): Promise<DpiChange> {
  while (!sent.length) await new Promise<void>((resolve) => { arrived = resolve; });
  return sent.shift()!;
}

function directMouse(key = "mouse", token = "usb1") {
  let press!: (dpi: number) => void;
  const state = { closed: false, unsubscribed: false };
  assert.ok(dpiWatcherFor(key, token)({
    onDpiChange(listener) {
      press = listener;
      return () => { state.unsubscribed = true; };
    },
    async close() { state.closed = true; },
  }));
  return { press, state };
}

function stageMouse(readCurrentDpi: () => Promise<number>) {
  let press!: (stage: number) => void;
  assert.ok(dpiWatcherFor("mouse", "usb1")({
    onDpiStageChange(listener) { press = listener; return () => {}; },
    readCurrentDpi,
    async close() {},
  }));
  return press;
}

test("a newer press supersedes an in-flight read and read errors still recover", async () => {
  syncDpiConnections(connected);
  const first = Promise.withResolvers<number>();
  let reads = 0;
  const press = stageMouse(async () => {
    reads++;
    if (reads === 1) return first.promise;
    if (reads === 2) throw new Error("read failed");
    return 3200;
  });
  press(0);
  press(1);
  press(2);
  await new Promise(setImmediate);
  assert.equal(reads, 1);
  first.resolve(3200);
  assert.deepEqual(await nextDpiChange(), { key: "mouse", stage: 2, dpi: null });
  press(3);
  assert.deepEqual(await nextDpiChange(), { key: "mouse", stage: 3, dpi: 3200 });
});

test("a stalled read coalesces a burst into one follow-up read", async () => {
  syncDpiConnections(connected);
  const first = Promise.withResolvers<number>();
  let reads = 0;
  const press = stageMouse(async () => ++reads === 1 ? first.promise : 800);
  for (let stage = 0; stage <= 20; stage++) press(stage);
  first.resolve(400);
  await new Promise(setImmediate);
  assert.equal(reads, 2);
  assert.deepEqual(await nextDpiChange(), { key: "mouse", stage: 20, dpi: 800 });
});

test("only the latest stage uses the sensor value after lock contention", async () => {
  syncDpiConnections(connected);
  let reads = 0;
  const press = stageMouse(async () => { reads++; return 1600; });
  await withHidOpenLock("mouse", async () => {
    press(0);
    press(1);
  });
  assert.deepEqual(await nextDpiChange(), { key: "mouse", stage: 1, dpi: 1600 });
  assert.equal(reads, 1);
});

test("split axes use one live pair or a stage-only event if incomplete", async () => {
  syncDpiConnections(connected);
  let press!: (stage: number) => void;
  let status: { dpi: number; dpiY?: number } = { dpi: 800, dpiY: 900 };
  assert.ok(dpiWatcherFor("mouse", "usb1")({
    onDpiStageChange(listener) { press = listener; return () => {}; },
    async readStatus() { return status; },
    async close() {},
  }, true));
  press(1);
  assert.deepEqual(await nextDpiChange(), { key: "mouse", stage: 1, dpi: 800, dpiY: 900 });
  status = { dpi: 1600 };
  press(2);
  assert.deepEqual(await nextDpiChange(), { key: "mouse", stage: 2, dpi: null });
});

test("split axes on a Logitech mouse cost one request instead of a full status read", async () => {
  syncDpiConnections(connected);
  const client: any = new LogitechHidppClient({ addEventListener() {}, removeEventListener() {} } as any);
  const requests: unknown[][] = [];
  let extended = 9;
  let statusReads = 0;
  client.getFeature = async (id: number) => ({ index: id === 0x2202 ? extended : 5 });
  client.request = async (...request: unknown[]) => {
    requests.push(request);
    return Uint8Array.of(0, 0, 0, 0, 0x03, 0x20, 0, 0, 0x03, 0x84, 0, 0, 0);
  };
  client.readStatus = async () => { statusReads++; return { dpi: 400, dpiY: 450 }; };
  client.close = async () => {};
  assert.ok(dpiWatcherFor("mouse", "usb1")(client, true));
  const press = (stage: number) => client.dpiStageListeners.forEach((listener: (stage: number) => void) => listener(stage));
  press(1);
  assert.deepEqual(await nextDpiChange(), { key: "mouse", stage: 1, dpi: 800, dpiY: 900 });
  assert.deepEqual(requests, [[9, 0x50]]);
  assert.equal(statusReads, 0);
  extended = 0;
  client.dpiFeatureResolved = null;
  press(2);
  assert.deepEqual(await nextDpiChange(), { key: "mouse", stage: 2, dpi: 400, dpiY: 450 });
  assert.equal(statusReads, 1);
});

test("a stage read retries a busy mouse without blocking another device", async () => {
  syncDpiConnections(connected);
  const press = stageMouse(async () => 800);
  const other = directMouse("other", "usb2");
  await withHidOpenLock("mouse", async () => {
    press(1);
    await new Promise(setImmediate);
    other.press(1600);
    assert.deepEqual(await nextDpiChange(), { key: "other", stage: null, dpi: 1600 });
  });
  assert.deepEqual(await nextDpiChange(), { key: "mouse", stage: 1, dpi: 800 });
});

test("a rescan loses no press and ignores late callbacks", async () => {
  syncDpiConnections(connected);
  const old = directMouse();
  const other = directMouse("other", "usb2");
  old.press(400);
  other.press(800);
  syncDpiConnections(connected);
  const current = directMouse();
  assert.deepEqual(old.state, { closed: true, unsubscribed: true });
  old.press(600);
  current.press(1600);
  assert.deepEqual(await nextDpiChange(), { key: "mouse", stage: null, dpi: 400 });
  assert.deepEqual(await nextDpiChange(), { key: "other", stage: null, dpi: 800 });
  assert.deepEqual(await nextDpiChange(), { key: "mouse", stage: null, dpi: 1600 });
});

test("disconnect retires pending scans, in-flight reads and queued work even on same-token reconnect", async () => {
  syncDpiConnections(connected);
  const scan = dpiWatcherFor("mouse", "usb1");
  const first = Promise.withResolvers<number>();
  let reads = 0;
  const press = stageMouse(() => { reads++; return first.promise; });
  press(0);
  press(1);
  await new Promise(setImmediate);
  syncDpiConnections(new Map());
  syncDpiConnections(connected);
  const current = directMouse();
  assert.equal(scan({ onDpiChange() { return () => {}; }, async close() {} }), false);
  first.resolve(400);
  await new Promise(setImmediate);
  assert.equal(reads, 1);
  current.press(1600);
  assert.deepEqual(await nextDpiChange(), { key: "mouse", stage: null, dpi: 1600 });
});

test("a changed connection token closes the old client even without an empty scan", () => {
  syncDpiConnections(connected);
  const old = directMouse();
  syncDpiConnections(new Map([["mouse", "usb3"]]));
  assert.deepEqual(old.state, { closed: true, unsubscribed: true });
  assert.equal(dpiWatcherFor("mouse", "usb3")({ async close() {} }), false);
});

test("a replugged mouse asks for one new read and only if it was watched", () => {
  const moved = new Map([["mouse", "usb3"], ["other", "usb2"]]);
  syncDpiConnections(connected);
  directMouse();
  syncDpiConnections(connected);
  assert.equal(dpiWatchLost("mouse"), false);
  syncDpiConnections(moved, new Set(["other"]));
  assert.equal(dpiWatchLost("mouse"), true);
  assert.equal(dpiWatchLost("other"), false);
  syncDpiConnections(moved);
  assert.equal(dpiWatchLost("mouse"), true);
  dpiWatcherFor("mouse", "usb3");
  syncDpiConnections(moved);
  assert.equal(dpiWatchLost("mouse"), false);

  const current = directMouse("mouse", "usb3");
  syncDpiConnections(moved, new Set(["mouse"]));
  assert.equal(dpiWatchLost("mouse"), true);
  assert.equal(current.state.closed, false);
  dpiWatcherFor("mouse", "usb3");
  syncDpiConnections(moved);
  assert.equal(dpiWatchLost("mouse"), false);
  syncDpiConnections(moved, new Set(["mouse"]));
  assert.equal(dpiWatchLost("mouse"), true);
});

test("a scan flags the replugged mouse until one attempt was made", async (t) => {
  const info = {
    key: "1532:007c", vendorId: 0x1532, productId: 0x007c, productString: "Razer", manufacturerString: "Razer", connectionToken: "usb1",
    collections: [{ usagePage: 1, usage: 2, type: 1, children: [], inputReports: [], outputReports: [], featureReports: [] }],
  };
  let ended: string[] = [];
  let opens = 0;
  host.invoke = async (command: string) => {
    if (command === "hid_list_interfaces") return JSON.stringify([info]);
    if (command === "hid_take_ended") return JSON.stringify(ended.splice(0));
    if (command === "hid_open") { opens++; throw new Error("not ready"); }
    return "";
  };
  t.after(() => { delete host.invoke; });
  const lost = async () => (await listCandidateInterfaces()).map((candidate) => candidate.dpiLost);
  assert.deepEqual(await lost(), [false]);
  directMouse(info.key);
  assert.deepEqual(await lost(), [false]);
  ended = [info.key];
  assert.deepEqual(await lost(), [true]);
  assert.deepEqual(await lost(), [true]);
  await assert.rejects(connectToInterface(info, { configuration: false }));
  assert.ok(opens > 0);
  assert.deepEqual(await lost(), [false]);
  info.connectionToken = "usb2";
  assert.deepEqual(await lost(), [true]);
  await assert.rejects(connectToInterface(info, { configuration: false }));
  assert.deepEqual(await lost(), [false]);
});
