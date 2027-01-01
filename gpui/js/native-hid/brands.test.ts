import assert from "node:assert/strict";
import test from "node:test";

import { candidatesForDevice, createCandidateClient } from "./brands";
import type { HidInterfaceInfo } from "./tauri-hid-device";

const collection = (usagePage: number, usage: number) =>
  ({ usagePage, usage, children: [], inputReports: [], outputReports: [], featureReports: [] }) as any;
const dongle = (collections: any[]): HidInterfaceInfo => ({
  key: "1532:007b",
  vendorId: 0x1532,
  productId: 0x007b,
  productString: "Razer Viper Ultimate Dongle",
  manufacturerString: "Razer",
  collections,
});
const drivers = (info: HidInterfaceInfo) =>
  candidatesForDevice(info).map((candidate) => createCandidateClient(info, candidate)?.constructor.name);

test("a native-only Razer receiver is offered the Razer driver", () => {
  assert.deepEqual(drivers(dongle([collection(0x01, 0x02), collection(0x01, 0x06)])), ["RazerHidClient"]);
});

test("a native-only Razer receiver without a mouse collection is not offered", () => {
  assert.deepEqual(drivers(dongle([collection(0x01, 0x06)])), []);
});
