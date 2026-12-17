import assert from "node:assert/strict";
import test from "node:test";

import { silentKeychronReceiverError } from "./keychron-receiver";

const VIA = { usagePage: 0xff60, usage: 0x61 };
const receiver = (extra: Record<string, unknown> = {}) =>
  ({ vendorId: 0x3434, productId: 0xd030, collections: [VIA], ...extra }) as any;
const silent = { ui: { settingsReady: false } } as any;

test("a silent receiver with a keyboard's VIA collection is not a mouse", () => {
  const error = silentKeychronReceiverError(receiver(), silent)!;
  // The two phrases device_io.rs looks for: hide the tile, then keep asking.
  assert.match(error, /is not a mouse/);
  assert.match(error, /Receiver/);
});

test("a mouse that answers behind the receiver is kept", () => {
  assert.equal(silentKeychronReceiverError(receiver(), { ui: { settingsReady: true } } as any), null);
  assert.equal(silentKeychronReceiverError(receiver(), {} as any), null);
});

test("a silent receiver without VIA, a mouse, or another vendor is left alone", () => {
  assert.equal(silentKeychronReceiverError(receiver({ collections: [{ usagePage: 0xffc1, usage: 0x01 }] }), silent), null);
  assert.equal(silentKeychronReceiverError(receiver({ productId: 0xd049 }), silent), null);
  assert.equal(silentKeychronReceiverError(receiver({ vendorId: 0x046d }), silent), null);
});
