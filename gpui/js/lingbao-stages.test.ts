import assert from "node:assert/strict";
import test from "node:test";

import { LINGBAO_M1_PRO_CMD, LINGBAO_M1_PRO_DPI_VALUES, LINGBAO_M1_PRO_REPORT_ID, LINGBAO_M1_PRO_VENDOR_ID, LINGBAO_M1_PRO_WIRED_PID } from "@openmouse/protocol/gearhub/sprime";

const key = "lingbao";
const device = { active: 1, stages: [600, 1200, 2400, 4800] };
let reply = Array<number>(33).fill(0);

function receive(body: number[]) {
  const [command, payload] = [body[1], body.slice(6)];
  reply = Array<number>(33).fill(0);
  reply[0] = LINGBAO_M1_PRO_REPORT_ID;
  if (command === LINGBAO_M1_PRO_CMD.SET_DPI) {
    device.active = (payload[0]! >> 4) - 1;
    device.stages = Array.from({ length: payload[0]! & 0x0f }, (_, i) => LINGBAO_M1_PRO_DPI_VALUES[(payload[2 + i * 2]! | (payload[3 + i * 2]! << 8)) - 1]!);
  } else {
    reply.splice(7, 15, 0x4d, 0x35, 0x33, 0x36, 1, 6, 0, 0, 0x25, (device.active + 1) << 4, 2, 90, 0, 0, 1);
  }
}

const info = {
  key, vendorId: LINGBAO_M1_PRO_VENDOR_ID, productId: LINGBAO_M1_PRO_WIRED_PID, productString: "Lingbao M1 Pro", manufacturerString: "",
  collections: [{ usagePage: 0xff00, usage: 1, inputReports: [], outputReports: [], featureReports: [{ reportId: LINGBAO_M1_PRO_REPORT_ID }] }],
};
(globalThis as any).__host = {
  invoke: async (command: string, args: string) => {
    if (command === "hid_list_interfaces") return JSON.stringify(JSON.parse(args).vendorIds.includes(info.vendorId) ? [info] : []);
    if (command === "hid_send_feature_report") receive(JSON.parse(args).data);
    return JSON.stringify(command === "hid_get_feature_report" ? reply : []);
  },
};
await import("./entry");
const api = (globalThis as any).__api;

async function page() {
  const { status, tabs } = JSON.parse(await api.connect(key));
  const shown = (id: string) => tabs.performance.flatMap((s: any) => s.controls).find((c: any) => c.id === id)?.current;
  return { dpi: status.dpi, verified: status.ui.valuesVerified, active: shown("perf.dpiStage"), stages: device.stages.map((_, i) => shown(`perf.info.stage${i}`)) };
}
const write = async (id: string, value: number) => JSON.parse(await api.write(JSON.stringify({ key, brand: "Lingbao", action: `control:${id}`, value })));

test("a Lingbao mouse is read back with the DPI stage that was picked", async () => {
  await api.listCandidates();
  const first = await page();
  assert.deepEqual([first.dpi, first.verified, first.active], [1200, false, 1]);
  assert.equal(await write("perf.dpiStage", 2), 2);
  const second = await page();
  assert.deepEqual([second.dpi, second.active, device.active], [2400, 2, 2]);
  assert.deepEqual(second.stages, ["600 DPI", "1200 DPI", "2400 DPI", "4800 DPI"]);
});
