// WLMouse mice store a new DPI table without starting to use it (seen on a Beast
// G 8K: the value reads back, the pointer speed does not change) until a stage
// is selected again. So after any change to the table, re-select the active one.
// `@openmouse/protocol`'s driver does not do this yet.

import { WLMouseHidClient } from "@openmouse/protocol/drivers/wlmouse/hid";

const TARGET_MOUSE = 0x02;
const PROFILE_PAGE = 0x01;
const WRITE_ACTIVE_STAGE = 0x02;
const READ_ACTIVE_STAGE = 0x82;

const driver = WLMouseHidClient.prototype as any;
const writeStages = driver.writeStages;
if (typeof writeStages !== "function") {
  throw new Error("wlmouse-apply: the driver no longer has writeStages; check whether this fix is still needed");
}

driver.writeStages = async function (this: any, profile: number, stages: unknown[]) {
  const confirmed = await writeStages.call(this, profile, stages);
  const reply = await this.request({
    target: TARGET_MOUSE, page: PROFILE_PAGE, command: READ_ACTIVE_STAGE, length: 0x02, args: [profile],
  });
  // Counted from 1; a table that just shrank may leave it past the end.
  const active = Math.min(Math.max(reply[1], 1), Math.max(confirmed.length, 1));
  await this.write(PROFILE_PAGE, WRITE_ACTIVE_STAGE, profile, [active]);
  return confirmed;
};

// WLMouse dongle LCD (page 0x05) writes cross 16 KB SPI flash sector
// boundaries (first seen at offset 0x3FF9), where the dongle answers with
// COMPX_STATUS.pending (0xa0) while erasing/programming flash.
// `@openmouse/protocol`'s `exchangeOnDevice` re-sent `sendFeatureReport` on
// every retry instead of polling `receiveFeatureReport`, resetting the pending
// flash write until all 12 attempts failed. Poll `receiveFeatureReport` while
// status is pending (0xa0) or busy (0xa3) without re-sending the write packet.
const LCD_PAGE = 0x05;
const LCD_REPORT_ID = 0x00;
const LCD_HEADER_LENGTH = 6;
const LCD_PACKET_LENGTH = 64;
const LCD_STATUS_PENDING = 0xa0;
const LCD_STATUS_OK = 0xa1;
const LCD_STATUS_UNSUPPORTED = 0xa2;
const LCD_STATUS_BUSY = 0xa3;
const LCD_FRAME_OFFSETS = [0, 1];
const LCD_PENDING_POLLS = 300;
const LCD_PENDING_DELAY_MS = 10;

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

const origExchangeOnDevice = driver.exchangeOnDevice;
if (typeof origExchangeOnDevice === "function") {
  driver.exchangeOnDevice = async function (
    this: any,
    targetDevice: any,
    packet: Uint8Array,
    page: number,
    command: number,
    attemptsOverride?: number,
  ) {
    if (page !== LCD_PAGE) {
      return origExchangeOnDevice.call(this, targetDevice, packet, page, command, attemptsOverride);
    }
    if (!targetDevice.opened) {
      await targetDevice.open();
    }
    const attempts = attemptsOverride ?? 12;
    const reportLimit = packet.length;
    let lastReply: Uint8Array | null = null;

    for (let attempt = 0; attempt < attempts; attempt += 1) {
      await targetDevice.sendFeatureReport(LCD_REPORT_ID, packet);

      // Poll immediately without sleeping first: on Windows, any non-zero
      // timer sleep rounds up to a 15.6 ms system tick, which adds ~30s per
      // 2,000 packets. Only sleep when the dongle actually replies pending.
      for (let poll = 0; poll < LCD_PENDING_POLLS; poll += 1) {
        const dv: DataView = await targetDevice.receiveFeatureReport(LCD_REPORT_ID);
        const reply = new Uint8Array(dv.buffer, dv.byteOffset, dv.byteLength);
        lastReply = reply;

        let pending = false;
        for (const offset of LCD_FRAME_OFFSETS) {
          if (reply[4 + offset] !== page || reply[5 + offset] !== command) {
            continue;
          }
          const status = reply[offset];
          if (status === LCD_STATUS_UNSUPPORTED) {
            throw new Error(`Page 0x05 command 0x${command.toString(16).padStart(2, "0")} is not supported by this mouse.`);
          }
          if (status === LCD_STATUS_OK || status === 0x02) {
            const start = LCD_HEADER_LENGTH + offset;
            const reportedLength = reply[3 + offset];
            const sliceLength =
              reportLimit > LCD_PACKET_LENGTH && reportedLength === 0xff
                ? Math.max(0, reply.length - start)
                : Math.min(reportedLength, reply.length - start);
            return reply.slice(start, start + sliceLength);
          }
          if (status === LCD_STATUS_PENDING || status === LCD_STATUS_BUSY) {
            pending = true;
          }
        }
        if (!pending) {
          break;
        }
        await sleep(LCD_PENDING_DELAY_MS);
      }
      await sleep(attempt < 3 ? 30 : 300);
    }

    const hex = (bytes: Uint8Array) =>
      Array.from(bytes.subarray(0, 24), (b) => b.toString(16).padStart(2, "0")).join(" ");
    console.warn(
      `[wlmouse-lcd] page=0x${page.toString(16)} cmd=0x${command.toString(16)} ` +
        `sentLen=${packet.length} sent=[${hex(packet)}] ` +
        `replyLen=${lastReply?.length ?? 0} reply=[${lastReply ? hex(lastReply) : "none"}]`,
    );
    throw new Error(
      `Page 0x${page.toString(16).padStart(2, "0")} command 0x${command.toString(16).padStart(2, "0")} got no answer, the mouse may be asleep or out of range.`,
    );
  };
}
