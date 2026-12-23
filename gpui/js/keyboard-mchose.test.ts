import assert from "node:assert/strict";
import test from "node:test";

import { MCHOSE_COMMAND, MCHOSE_CONFIG_USAGE, MCHOSE_CONFIG_USAGE_PAGE, MCHOSE_KEYBOARD_VENDOR_ID, MCHOSE_REPLY_FLAG, mchoseChecksum } from "@openmouse/keyboard-protocol/mchose";
import { MchoseKeyboardHidClient } from "@openmouse/keyboard-protocol/drivers/mchose/hid";
import { mchoseOp, writeMchoseKeyboard } from "./keyboard-mchose";

function keyboard() {
  const config = new Uint8Array(64);
  const failOnce = new Set<number>();
  const accepted: number[] = [];
  const connect = () => {
    let listener = (_event: any) => {};
    const device: any = {
      vendorId: MCHOSE_KEYBOARD_VENDOR_ID,
      productId: 0x2132,
      collections: [{ usagePage: MCHOSE_CONFIG_USAGE_PAGE, usage: MCHOSE_CONFIG_USAGE }],
      opened: false,
      open: async () => { device.opened = true; },
      close: async () => { device.opened = false; },
      addEventListener: (_type: string, added: any) => { listener = added; },
      removeEventListener: () => { listener = () => {}; },
      sendReport: async (reportId: number, frame: Uint8Array) => {
        const [, command, , , size, low, high] = frame;
        const offset = low | (high << 8);
        const reply = frame.slice();
        reply[0] = MCHOSE_REPLY_FLAG;
        if (failOnce.delete(command)) {
          reply[8] ^= 0xff;
        } else {
          accepted.push(command);
          if (command === MCHOSE_COMMAND.getBase) reply.set([0, 1, 0, 1, 2, 3], 8);
          if (command === MCHOSE_COMMAND.getFuncConfig) reply.set(config.slice(offset, offset + size), 8);
          if (command === MCHOSE_COMMAND.setFuncConfig) config.set(frame.slice(8, 8 + size), offset);
        }
        reply[3] = mchoseChecksum(reply, size);
        listener({ device, reportId, data: new DataView(reply.buffer) });
      },
    };
    return new MchoseKeyboardHidClient(device);
  };
  return {
    failOnce,
    ended: () => accepted.includes(MCHOSE_COMMAND.endCalibration),
    debugMode: () => (config[7] & 8) !== 0,
    calibrate: (step: number) => writeMchoseKeyboard(connect(), "control:mchose.kb.calibrate", step),
  };
}

const running = async () => ((await mchoseOp(null, "calibrationStatus", {})) as any).options.length === 3;

test("finishing a calibration ends it and turns debug mode off", async () => {
  const board = keyboard();
  await board.calibrate(0);
  assert.equal(board.debugMode(), true);
  assert.equal(await running(), true);
  await board.calibrate(1);
  assert.equal(board.ended(), true);
  assert.equal(board.debugMode(), false);
  assert.equal(await running(), false);
});

for (const [name, command] of [["ending it", MCHOSE_COMMAND.endCalibration], ["turning debug mode off", MCHOSE_COMMAND.setFuncConfig]] as const) {
  test(`a calibration still finishes when ${name} fails the first time`, async () => {
    const board = keyboard();
    await board.calibrate(0);
    board.failOnce.add(command);
    await board.calibrate(1);
    assert.equal(board.ended(), true);
    assert.equal(board.debugMode(), false);
    assert.equal(await running(), false);
  });
}

test("a calibration still finishes after starting over failed", async () => {
  const board = keyboard();
  await board.calibrate(0);
  board.failOnce.add(MCHOSE_COMMAND.restartCalibration);
  await assert.rejects(board.calibrate(2), /did not echo/);
  await board.calibrate(1);
  assert.equal(board.ended(), true);
  assert.equal(board.debugMode(), false);
  assert.equal(await running(), false);
});
