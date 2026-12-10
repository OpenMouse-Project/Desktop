/**
 * What this app session has written to a Razer mouse's Hypershift layer.
 *
 * The mouse cannot be asked: a class `0x02` read answers with whichever layer
 * was written last, so reading "Hypershift" returns the Standard value. The
 * protocol client remembers its own writes, but the desktop app creates a client
 * per write, so that memory dies with the client — hence this map, keyed by
 * device, so the card can show what was written instead of an empty row.
 *
 * Session-scoped and deliberately not persisted: after a restart the layer's
 * contents are unknown again, and showing yesterday's guess as a reading would
 * be worse than showing nothing.
 */
const written = new Map<string, Record<string, string>>();

export function rememberRazerWrite(deviceKey: string, control: string, value: string): void {
  written.set(deviceKey, { ...(written.get(deviceKey) ?? {}), [control]: value });
}

export function razerWrites(deviceKey: string): Record<string, string> {
  return written.get(deviceKey) ?? {};
}

export function forgetRazerWrites(deviceKey: string): void {
  written.delete(deviceKey);
}
