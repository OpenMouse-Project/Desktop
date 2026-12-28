import assert from "node:assert/strict";
import test from "node:test";

import { AttackSharkHidClient, resetAttackSharkX11DpiState, resetAttackSharkX11RuntimeState } from "@openmouse/protocol/drivers/attackshark/hid";
import { deviceImageFilename } from "./native-hid/device-images";
import { TauriHidDevice, type HidInterfaceInfo } from "./native-hid/tauri-hid-device";
import { applyX11DpiEdits } from "./native-hid/write";

const bytes = (text: string) => text.trim().split(/\s+/).map((byte) => parseInt(byte, 16));
const repeat = (text: string, count: number) => Array<string>(count).fill(text).join(" ");
const COLORS = "ff 00 00 00 ff 00 00 00 ff ff ff 00 00 ff ff ff 00 ff ff 40 00 ff ff ff";
const R1 = {
  0x04: `04 3a 01 00 00 3f 20 20 12 25 38 4b 75 d3 ${repeat("00", 10)} 03 ${COLORS} 02 0f b9 00 00 00 00`,
  0x05: "05 11 01 00 03 a8 00 ff 00 0a 02 01 b6 00 00",
  0x06: "06 0b 01 01 fe 00 00 00 00",
  0x08: `08 3d 01 02 00 00 03 00 00 04 00 00 0d 00 00 3c 00 00 0f 00 00 06 00 00 05 00 00 ${repeat("01 00 00", 8)} 09 00 00 0a 00 00 00 87`,
};
const X3 = {
  0x04: `04 3a 01 00 00 3f 00 00 0f 1f 2f 3f 63 07 00 00 00 00 00 00 00 02 00 00 02 ${COLORS} 03 0e 7f 00 00 00 00`,
  0x05: "05 11 01 00 03 18 00 00 ff 02 02 01 1e 00 00",
  0x06: "06 0b 01 02 fd 00 00 00 00",
  0x08: `08 3d 01 02 00 00 03 00 00 04 00 00 0d 00 00 3c 00 00 0f 00 00 06 00 00 05 00 00 3c 00 00 ${repeat("00 00 00", 7)} 0a 00 00 09 00 00 00 bb`,
  0x0b: "0b 0a 01 10 00 83 01 01",
};

const collection = (usagePage: number, input: number[], feature: Array<[number, number]> = []) => ({
  usagePage, usage: 1, type: 1, children: [], outputReports: [],
  inputReports: input.map((reportId) => ({ reportId, items: [] })),
  featureReports: feature.map(([reportId, size]) => ({ reportId, items: [{ reportSize: 8, reportCount: size }] })),
});
const info = {
  key: "1d57:fa60", vendorId: 0x1d57, productId: 0xfa60, productString: "2.4G Wireless Device", manufacturerString: "",
  collections: [
    collection(0x0c, [2]),
    collection(0x0a, [3]),
    collection(0x0b, [], [[0x04, 55], [0x05, 14], [0x06, 8], [0x08, 58], [0xa0, 7]]),
  ],
} as unknown as HidInterfaceInfo;

async function plugIn(blocks: Record<number, string>, model = 0x10) {
  resetAttackSharkX11DpiState();
  resetAttackSharkX11RuntimeState();
  const reports = new Map(Object.entries(blocks).map(([id, text]) => [Number(id), bytes(text)]));
  const writes: number[] = [];
  let staged = 0;
  const move = () => (globalThis as any).__dispatchInputReport(info.key, 0x03, Uint8Array.of(model, 0x40, 0x01, 0x06));
  (globalThis as any).__host = {
    async invoke(command: string, argsJson: string) {
      const { reportId, data } = JSON.parse(argsJson);
      if (command === "hid_send_feature_report") {
        if (reportId === 0xa0) staged = data[0];
        else {
          writes.push(reportId);
          if (reports.has(reportId)) reports.set(reportId, [reportId, ...data]);
        }
        move();
      }
      if (command !== "hid_get_feature_report") return "";
      return JSON.stringify(reportId === 0xa0 ? [0xa0, reports.has(staged) ? 1 : 0, 0, 0, 0, 0, 0, 0] : reports.get(reportId) ?? Array(8).fill(0));
    },
  };
  const client = new AttackSharkHidClient(new TauriHidDevice(info), { batteryWaitMs: 0, receiverWriteGapMs: 0, x3BurstGapMs: 0, x11QueryWaitMs: 0 });
  await client.open();
  move();
  const { name } = await (model === 0x10 ? client.readX11Configuration() : client.readStatus());
  await client.close();
  writes.length = 0;
  return { name, writes, client };
}

test("a game profile's DPI settings reach an X3 in its own format and in one write", async () => {
  const { name, writes, client } = await plugIn(X3);
  assert.equal(name, "Attack Shark X3");
  const edits = { stageValues: { 0: 1650, 2: 3000 }, activeStage: 0, angleSnap: true, rippleControl: false, motionSync: true };
  assert.deepEqual(await applyX11DpiEdits(info, edits), edits);
  assert.equal(writes.filter((reportId) => reportId === 0x04).length, 1);
  await client.open();
  const status = await client.readX11Configuration();
  await client.close();
  assert.deepEqual(status.dpiStages, [1650, 1600, 3000, 3200, 5000, 26000]);
  assert.equal(status.activeDpiStage, 0);
  assert.deepEqual([status.angleSnapping, status.rippleControl, status.motionSync], [true, false, true]);
});

test("an X3 without that DPI stage is left alone", async () => {
  const { writes } = await plugIn(X3);
  await assert.rejects(applyX11DpiEdits(info, { stageValues: { 6: 800 } }), /no DPI stage 7/);
  assert.deepEqual(writes, []);
});

test("a game profile's DPI settings go one by one to another brand's mouse on this receiver", async () => {
  const { name, writes } = await plugIn(X3, 0xbc);
  assert.match(name, /IGNIX F3 Pro/);
  assert.equal(await applyX11DpiEdits(info, { activeStage: 1 }), null);
  assert.deepEqual(writes, []);
});

test("a game profile's DPI stages stop at the R1's highest DPI", async () => {
  const { name, writes } = await plugIn(R1);
  assert.equal(name, "Attack Shark R1");
  assert.deepEqual(await applyX11DpiEdits(info, { stageValues: { 0: 22000 } }), { stageValues: { 0: 18000 } });
  assert.deepEqual([...new Set(writes)], [0x04]);
});

test("the shared receiver shows the picture of the mouse it reports", () => {
  assert.equal(deviceImageFilename("1d57:fa60", "Attack Shark X11"), "attackshark-x11.png");
  for (const name of ["Attack Shark R1", "Attack Shark X3", "Attack Shark X6", "Attack Shark mouse (2.4 GHz receiver)"]) {
    assert.notEqual(deviceImageFilename("1d57:fa60", name), "attackshark-x11.png");
  }
});
