// Pure Razer Tartarus V2 (1532:022b) HID packet & metadata helpers (no Tauri runtime dependency).

export const RAZER_VENDOR_ID = 0x1532;
export const TARTARUS_V2_PID = 0x022b;
export const REPORT_ID = 0;
export const REPORT_LEN = 90;
export const TX_ID = 0x1f;

export interface TartarusHidInfoLike {
  vendorId: number;
  productId: number;
  collections?: ReadonlyArray<{ usagePage: number; usage: number }>;
}

export const TARTARUS_CONTROL_PREFIX = "tartarus.";
export const isTartarusControl = (action: string) => action.startsWith(`control:${TARTARUS_CONTROL_PREFIX}`);

export function isTartarusV2Info(info: Pick<TartarusHidInfoLike, "vendorId" | "productId">): boolean {
  return info.vendorId === RAZER_VENDOR_ID && info.productId === TARTARUS_V2_PID;
}

export function isTartarusControlInterface(info: TartarusHidInfoLike): boolean {
  if (!isTartarusV2Info(info)) return false;
  // Razer's 90-byte control interface is the mouse-protocol endpoint (0001:0002, IF 2).
  return (info.collections ?? []).some((c) => c.usagePage === 0x0001 && c.usage === 0x0002);
}

export function encodeTartarusRequest(
  commandClass: number,
  commandId: number,
  dataSize: number,
  args: number[] = [],
  txId = TX_ID,
): Uint8Array<ArrayBuffer> {
  const frame = new Uint8Array(new ArrayBuffer(REPORT_LEN));
  frame[0] = 0x00; // status = new command
  frame[1] = txId & 0xff;
  frame[5] = dataSize & 0xff;
  frame[6] = commandClass & 0xff;
  frame[7] = commandId & 0xff;
  for (let i = 0; i < args.length && i < 80; i++) {
    frame[8 + i] = args[i] & 0xff;
  }
  let crc = 0;
  for (let i = 2; i <= 87; i++) crc ^= frame[i];
  frame[88] = crc & 0xff;
  return frame;
}

export function decodeTartarusResponse(
  raw: Uint8Array,
): { status: number; commandClass: number; commandId: number; args: Uint8Array } | null {
  if (raw.length < REPORT_LEN) return null;
  const off = raw.length >= REPORT_LEN + 1 && raw[0] === 0 ? 1 : 0;
  const status = raw[off];
  const commandClass = raw[off + 6];
  const commandId = raw[off + 7];
  const args = raw.subarray(off + 8, off + 88);
  return { status, commandClass, commandId, args };
}

export function parseHexRgb(hex: string | null | undefined, fallback: [number, number, number]): [number, number, number] {
  if (!hex) return fallback;
  const clean = hex.trim().replace(/^#/, "");
  if (!/^[0-9a-fA-F]{6}$/.test(clean)) return fallback;
  return [
    parseInt(clean.slice(0, 2), 16),
    parseInt(clean.slice(2, 4), 16),
    parseInt(clean.slice(4, 6), 16),
  ];
}

export function brightnessPctToByte(pct: number): number {
  return Math.round(Math.max(0, Math.min(100, pct)) * 2.55);
}

export function brightnessByteToPct(byte: number): number {
  return Math.round((Math.max(0, Math.min(255, byte)) / 255) * 100);
}
