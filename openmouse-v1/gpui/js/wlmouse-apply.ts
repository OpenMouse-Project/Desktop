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
