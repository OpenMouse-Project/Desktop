import assert from "node:assert/strict";
import test from "node:test";

import { batteryFeature } from "./native-hid/logitech-actions";

const mouse = (features: Record<number, number>) => ({ getFeature: async (id: number) => ({ index: features[id] ?? 0, version: 0 }) });

test("the battery feature watched for charging is the one the driver reads", async () => {
  assert.deepEqual(await batteryFeature(mouse({ 0x1004: 8, 0x1000: 6, 0x1001: 7 })), { id: 0x1004, index: 8 });
  assert.deepEqual(await batteryFeature(mouse({ 0x1000: 6, 0x1001: 7 })), { id: 0x1000, index: 6 });
  assert.deepEqual(await batteryFeature(mouse({ 0x1001: 7 })), { id: 0x1001, index: 7 });
  assert.equal(await batteryFeature(mouse({})), null);
});
