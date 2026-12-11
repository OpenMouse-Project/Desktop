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

/**
 * Scope key for a physical mouse connection: pairs `deviceKey` (VID/PID) with
 * `connectionToken` (OS paths + serials) so swapping in a different mouse of
 * the same model does not inherit the previous mouse's session writes.
 */
export function razerSessionScope(deviceKey: string, connectionToken?: string): string {
  return connectionToken ? `${deviceKey}\0${connectionToken}` : deviceKey;
}

export function rememberRazerWrite(scope: string, control: string, value: string): void {
  written.set(scope, { ...(written.get(scope) ?? {}), [control]: value });
}

export function razerWrites(scope: string): Record<string, string> {
  return written.get(scope) ?? {};
}

export function forgetRazerWrite(scope: string, control: string): void {
  const existing = written.get(scope);
  if (!existing || !(control in existing)) return;
  const { [control]: _dropped, ...rest } = existing;
  if (Object.keys(rest).length > 0) written.set(scope, rest);
  else written.delete(scope);
}

export function forgetRazerWrites(scope: string): void {
  written.delete(scope);
}

/** Drop session entries for mice that are no longer connected (or whose connection token changed). */
export function syncRazerSessions(activeScopes: Iterable<string>): void {
  const active = new Set(activeScopes);
  for (const scope of written.keys()) {
    if (!active.has(scope)) written.delete(scope);
  }
}
