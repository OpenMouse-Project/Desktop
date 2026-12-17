// A Keychron Link receiver pairs with a keyboard or a mouse, and the Keychron
// mouse drivers claim it either way. With a keyboard behind it nothing answers
// their reads, and it was listed as a "Keychron mouse" at 0 Hz.

import type { MouseStatus } from "@openmouse/protocol/drivers/mouse-types";
import { KEYCHRON_RECEIVERS, KEYCHRON_VENDOR_ID } from "@openmouse/protocol/keychron";
import type { HidInterfaceInfo } from "./tauri-hid-device";

/**
 * The error for a receiver that no mouse answered behind and that also has a
 * keyboard's VIA collection, or null when the status is a mouse's to show.
 * "is not a mouse" hides the tile and "Receiver" keeps it being asked again, so
 * a mouse that was only asleep comes back (see gpui/src/app/device_io.rs).
 */
export function silentKeychronReceiverError(info: HidInterfaceInfo, status: MouseStatus): string | null {
  if (info.vendorId !== KEYCHRON_VENDOR_ID || !KEYCHRON_RECEIVERS.has(info.productId)) return null;
  if (status.ui?.settingsReady !== false) return null;
  const via = (info.collections ?? []).some((c) => c.usagePage === 0xff60 && c.usage === 0x61);
  if (!via) return null;
  const pid = info.productId.toString(16).toUpperCase().padStart(4, "0");
  return `Keychron Receiver 3434:${pid} is not a mouse: no mouse answered behind it, and it has a keyboard's VIA interface.`;
}
