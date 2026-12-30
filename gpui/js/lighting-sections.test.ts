import assert from "node:assert/strict";
import test from "node:test";

import { describeControls } from "./controls";
import { writeStage } from "./dpi-stages";
import type { DeviceCapabilities } from "./native-hid/write";

const caps = { sleepTimeouts: null, lowPowerThresholds: null, debounceMaxMs: null, debounceOptions: null } as unknown as DeviceCapabilities;
const v2Air = (more: object = {}) => ({
  brand: "Attack Shark", ui: { dpiLighting: { modes: [0, 1, 2], brightness: [1, 2, 3, 4, 5], speed: [1, 2, 3, 4, 5] } },
  dpiLedMode: 2, dpiLedBrightness: 4, dpiLedSpeed: 3, performanceDuration: 6, receiverLedModes: [3, 2, 1],
  sensorMode: "High", sensorModeEditable: true, methods: ["setSensorMode"], ...more,
});
const ids = (sections: any[]) => sections.flatMap((section) => section.controls.map((control: any) => control.id));
const all = (tabs: any) => [...tabs.performance, ...tabs.buttons, ...tabs.advanced, ...tabs.lightingSections].flatMap((section: any) => section.controls);

test("the DPI light is on the Lighting tab only, with the settings its effect uses", () => {
  const shown = { 0: ["tee.dpiLed"], 1: ["tee.dpiLed", "tee.dpiBrightness"], 2: ["tee.dpiLed", "tee.dpiBrightness", "tee.dpiSpeed"] };
  for (const [mode, expected] of Object.entries(shown)) {
    const tabs: any = describeControls("Attack Shark", v2Air({ dpiLedMode: Number(mode) }), caps);
    assert.deepEqual(ids(tabs.lightingSections).filter((id) => id.startsWith("tee.")), expected);
    assert.deepEqual(ids(tabs.advanced).filter((id) => id.startsWith("tee.dpi")), []);
    assert.ok(ids(tabs.advanced).includes("tee.duration"));
  }
});

test("the receiver lights are numbered from left to right", () => {
  const tabs: any = describeControls("Attack Shark", v2Air(), caps);
  const leds = tabs.lightingSections.find((section: any) => section.title === "Dongle LED").controls;
  assert.deepEqual(leds.map((led: any) => [led.id, led.current]), [["dongle.receiverLed.1", 1], ["dongle.receiverLed.2", 2], ["dongle.receiverLed.3", 3]]);
});

test("an Attack Shark is only offered the sensor modes it accepts", () => {
  const mode = (brand: string, more: object) => all(describeControls(brand, { ...v2Air(more), brand }, caps)).find((control: any) => control.id === "perf.x.sensorMode");
  assert.deepEqual(mode("Attack Shark", {}).options.map((option: any) => option.label), ["LP", "HP"]);
  assert.deepEqual([mode("Attack Shark", { sensorMode: "Ultra", sensorModeEditable: false })].map((row) => [row.kind, row.current]), [["info", "Corded"]]);
  assert.equal(mode("Teevolution", { sensorModeEditable: false }), undefined);
  assert.deepEqual(mode("Teevolution", {}).options.map((option: any) => option.value), ["Eco", "High", "Ultra"]);
});

test("a saved Y is left out on a mouse with one DPI per stage", async () => {
  const status = { dpiStages: [800, 1600], dpiLimits: { min: 50, max: 26000, step: 50 }, stageSupport: { stages: true, axes: null } };
  await writeStage({} as any, status, "perf.stage.y.1", 1000);
  assert.deepEqual(status.dpiStages, [800, 1600]);
  assert.ok(!("dpiStagesY" in status));
});
