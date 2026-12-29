import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import { dpiWatcherFor, nextDpiChange, syncDpiConnections } from "./dpi-watch";
import { withHidOpenLock } from "./native-hid/hid-open-lock";

const connected = new Map([["mouse", "usb1"], ["other", "usb2"]]);
afterEach(() => syncDpiConnections(new Map()));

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

test("rapid stage changes wait for earlier reads and recover after a read error", async () => {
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
  first.resolve(800);
  for (const [stage, dpi] of [800, null, 3200].entries()) {
    assert.deepEqual(await nextDpiChange(), { key: "mouse", stage, dpi });
  }
});

test("a stalled read keeps only the last 16 waiting presses", async () => {
  syncDpiConnections(connected);
  const first = Promise.withResolvers<number>();
  let reads = 0;
  const press = stageMouse(async () => ++reads === 1 ? first.promise : 800);
  for (let stage = 0; stage <= 20; stage++) press(stage);
  first.resolve(400);
  await new Promise(setImmediate);
  assert.equal(reads, 17);
  for (let stage = 5; stage <= 20; stage++) {
    assert.deepEqual(await nextDpiChange(), { key: "mouse", stage, dpi: 800 });
  }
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

test("rescan purges only the replaced mouse's pending events and ignores late callbacks", async () => {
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
