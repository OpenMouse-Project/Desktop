import assert from "node:assert/strict";
import test from "node:test";

import { resetAttackSharkX11RuntimeState } from "@openmouse/protocol/drivers/attackshark/hid";
import { connectToInterface } from "./native-hid/scan";
import type { HidInterfaceInfo } from "./native-hid/tauri-hid-device";

const mouse = (productId: number) => ({
  key: `1d57:${productId.toString(16)}`, vendorId: 0x1d57, productId, productString: "2.4G Wireless Device", manufacturerString: "", collections: [],
}) as unknown as HidInterfaceInfo;

async function whileItSends<T>(info: HidInterfaceInfo, packet: number[] | null, action: () => Promise<T>): Promise<T> {
  resetAttackSharkX11RuntimeState();
  (globalThis as any).__host = { invoke: async (command: string) => (command === "hid_get_feature_report" ? JSON.stringify(Array(8).fill(0)) : "") };
  const speak = packet && setInterval(() => (globalThis as any).__dispatchInputReport(info.key, 0x03, Uint8Array.from(packet)), 50);
  try {
    return await action();
  } finally {
    if (speak) clearInterval(speak);
  }
}

async function read(productId: number, packet: number[] | null) {
  const info = mouse(productId);
  const { status } = await whileItSends(info, packet, () => connectToInterface(info, { configuration: false }));
  return [status.batteryPercent, (status as any).awaitsBattery === true];
}

test("an Attack Shark mouse that sleeps while it connects still awaits its battery", async () => {
  assert.deepEqual(await read(0xfa60, null), [null, true]);
  assert.deepEqual(await read(0xfa60, [0x85, 0x40, 0x01, 0x06]), [60, false]);
});

test("a mouse that never sends a battery level is not asked again", async () => {
  assert.deepEqual(await read(0xfa60, [0x01, 0x40, 0x01, 0x06]), [null, false]);
  assert.deepEqual(await read(0xfa61, null), [null, false]);
});

test("reconnecting waits for a battery read that is still running", async () => {
  const info = mouse(0xfa60);
  const levels = await whileItSends(info, [0x85, 0x40, 0x01, 0x06], () => Promise.all([
    connectToInterface(info, { configuration: false }),
    connectToInterface(info),
  ]));
  assert.deepEqual(levels.map(({ status }) => status.batteryPercent), [60, 60]);
});
