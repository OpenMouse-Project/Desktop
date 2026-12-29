import assert from "node:assert/strict";
import test, { type TestContext } from "node:test";
import { DEVICE_DRIVERS } from "@openmouse/keyboard-protocol/drivers/registry";
import { connectKeyboard, describeKeyboard, keyboardOp, writeKeyboard } from "./keyboards";

const receiver = { key: "receiver", vendorId: 0x3554, productId: 0xfa09, collections: [], productString: "", manufacturerString: "" };

// Exercise the registry and Desktop dispatch without opening a HID device.
function mockAula(t: TestContext, info: typeof receiver, status: any) {
  const driver = DEVICE_DRIVERS.find(d => d.brand === "AULA" && d.supports(info as any));
  assert.ok(driver);
  const client = {
    open: async () => {},
    close: async () => {},
    readStatus: async () => status,
    setLighting: t.mock.fn(async () => {}),
  };
  t.mock.method(driver, "create", () => client);
  return client;
}

test("only HERO status enables the AULA workspace", () => {
  const describe = (status: any) => describeKeyboard("aula", "AULA", status).status.keyboardFeatures;
  assert.deepEqual(describe({ aula: {} }), { actuation: true, remap: true, lighting: true });
  assert.equal(describe({}), null);
});

test("F99 Pro shows battery and lighting without HERO controls or operations", async t => {
  const client = mockAula(t, receiver, {
    aulaF99Pro: { batteryPercent: 0, effect: 2, brightness: 3, speed: 0, custom: false },
    batteryState: "Discharging", connectionDetail: "2.4 GHz receiver",
  });
  const { status, tabs } = await connectKeyboard(receiver);
  assert.equal(status.keyboardFeatures, null);
  assert.equal("keyboardLighting" in tabs, false);
  const facts = Object.fromEntries(tabs.advanced.flatMap(section => section.controls.map(c => [c.label, c.current])));
  assert.equal(facts.Battery, "0% · Discharging");
  assert.equal(facts["Lighting effect"], "Breathing");
  assert.equal(facts.Speed, "0");
  await assert.rejects(keyboardOp(receiver, "save", {}), /can't change/);
  await assert.rejects(writeKeyboard(receiver, "control:aula.kb.sideMode", 1), /HERO/);
  assert.equal(client.setLighting.mock.callCount(), 0);
});
