import assert from "node:assert/strict";
import test from "node:test";

import {
  RAZER_VENDOR_ID,
  TARTARUS_V2_PID,
  brightnessByteToPct,
  brightnessPctToByte,
  decodeTartarusResponse,
  encodeTartarusRequest,
  isTartarusControl,
  isTartarusControlInterface,
  isTartarusV2Info,
  parseHexRgb,
} from "./razer-tartarus-protocol.ts";

test("identifies Tartarus V2 VID/PID and control interface (IF 2, 0001:0002)", () => {
  const info = {
    vendorId: RAZER_VENDOR_ID,
    productId: TARTARUS_V2_PID,
    collections: [{ usagePage: 0x0001, usage: 0x0002 }],
  };
  assert.equal(isTartarusV2Info(info), true);
  assert.equal(isTartarusControlInterface(info), true);

  const kbdOnly = { ...info, collections: [{ usagePage: 0x0001, usage: 0x0006 }] };
  assert.equal(isTartarusControlInterface(kbdOnly), false);

  const otherRazer = { ...info, productId: 0x0084 };
  assert.equal(isTartarusV2Info(otherRazer), false);
});

test("encodes 90-byte Razer HID frames with valid XOR CRC", () => {
  const frame = encodeTartarusRequest(0x0f, 0x04, 0x03, [0x01, 0x05, 0x80]);
  assert.equal(frame.length, 90);
  assert.equal(frame[0], 0x00); // status = new command
  assert.equal(frame[1], 0x1f); // tx id
  assert.equal(frame[5], 0x03); // data size
  assert.equal(frame[6], 0x0f); // command class
  assert.equal(frame[7], 0x04); // command id
  assert.equal(frame[8], 0x01); // varstore
  assert.equal(frame[9], 0x05); // backlight LED
  assert.equal(frame[10], 0x80); // brightness

  let crc = 0;
  for (let i = 2; i <= 87; i++) crc ^= frame[i];
  assert.equal(frame[88], crc);
  assert.equal(frame[89], 0x00);
});

test("decodes both 90-byte raw and 91-byte report-ID-prefixed replies", () => {
  const raw = new Uint8Array(90);
  raw[0] = 0x02;
  raw[6] = 0x00;
  raw[7] = 0x81;
  raw[8] = 0x01;
  raw[9] = 0x00;
  const dec90 = decodeTartarusResponse(raw);
  assert.ok(dec90);
  assert.equal(dec90.status, 0x02);
  assert.equal(dec90.commandClass, 0x00);
  assert.equal(dec90.commandId, 0x81);
  assert.equal(dec90.args[0], 0x01);

  const prefixed = new Uint8Array(91);
  prefixed[0] = 0x00;
  prefixed.set(raw, 1);
  const dec91 = decodeTartarusResponse(prefixed);
  assert.ok(dec91);
  assert.equal(dec91.status, 0x02);
  assert.equal(dec91.commandId, 0x81);
  assert.equal(dec91.args[0], 0x01);

  assert.equal(decodeTartarusResponse(new Uint8Array(10)), null);
});

test("parses hex colors, brightness percentages, and control prefixes", () => {
  assert.deepEqual(parseHexRgb("#1122aa", [0, 0, 0]), [0x11, 0x22, 0xaa]);
  assert.deepEqual(parseHexRgb("invalid", [1, 2, 3]), [1, 2, 3]);
  assert.equal(brightnessPctToByte(0), 0);
  assert.equal(brightnessPctToByte(100), 255);
  assert.equal(brightnessByteToPct(255), 100);
  assert.equal(brightnessByteToPct(0), 0);
  assert.equal(isTartarusControl("control:tartarus.ledRed"), true);
  assert.equal(isTartarusControl("control:other.x"), false);
});
