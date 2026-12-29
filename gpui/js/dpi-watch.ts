// Razer reports the actual DPI. Logitech in onboard mode reports a stage,
// then needs a sensor read under the same lock as a configuration change.
import { withHidOpenLockRetrying } from "./native-hid/hid-open-lock";

export type DpiChange = { key: string; stage: number | null; dpi: number | null };

interface DpiClient {
  close(): Promise<void>;
  onDpiChange?(listener: (dpi: number) => void): () => void;
  onDpiStageChange?(listener: (stage: number) => void): () => void;
  readCurrentDpi?(): Promise<number>;
}

type Connection = { token: string; stop?: () => void };
const connections = new Map<string, Connection>();
const MAX_PENDING = 16;
const pending: DpiChange[] = [];
let wake: (() => void) | null = null;

function push(change: DpiChange): void {
  pending.push(change);
  if (pending.length > MAX_PENDING) pending.shift();
  wake?.();
}

/** A key can survive a physical reconnect. Invalidate both installed watchers
 * and scans still waiting for their status read on the old connection. */
export function syncDpiConnections(tokens: ReadonlyMap<string, string>): void {
  for (const [key, connection] of connections) {
    if (tokens.get(key) !== connection.token) {
      connections.delete(key);
      connection.stop?.();
    }
  }
  for (const [key, token] of tokens) {
    if (!connections.has(key)) connections.set(key, { token });
  }
}

/** Capture the connection before scanning. The caller closes clients we decline. */
export function dpiWatcherFor(key: string, token: string) {
  const connection = connections.get(key);
  return (client: DpiClient, stages?: readonly number[]): boolean => {
    if (!connection || connection.token !== token || connections.get(key) !== connection) return false;
    connection.stop?.();
    connection.stop = undefined;
    let active = true;
    let unsubscribe: () => void;
    if (typeof client.onDpiChange === "function") {
      unsubscribe = client.onDpiChange((dpi) => {
        if (active) push({ key, stage: null, dpi });
      });
    } else if (typeof client.onDpiStageChange === "function") {
      // Keep rapid presses ordered per mouse, bounding work while the device is busy.
      const queued: number[] = [];
      const read = client.readCurrentDpi?.bind(client);
      let reading = false;
      async function drain() {
        reading = true;
        while (active && queued.length) {
          const stage = queued.shift()!;
          const dpi = read
            ? await withHidOpenLockRetrying(key, async () => active ? read() : null, {
                intervalMs: 50, timeoutMs: 500,
              }).catch(() => null)
            : stages?.[stage] ?? null;
          if (active) push({ key, stage, dpi });
        }
        reading = false;
      }
      unsubscribe = client.onDpiStageChange((stage) => {
        if (!active) return;
        queued.push(stage);
        if (queued.length > MAX_PENDING) queued.shift();
        if (!reading) void drain();
      });
    } else {
      return false;
    }
    connection.stop = () => {
      active = false;
      unsubscribe();
      for (let i = pending.length - 1; i >= 0; i--) {
        if (pending[i].key === key) pending.splice(i, 1);
      }
      void client.close().catch(() => undefined);
    };
    return true;
  };
}

/** The next DPI change any watched mouse reports; waits until there is one. */
export async function nextDpiChange(): Promise<DpiChange> {
  while (pending.length === 0) await new Promise<void>((resolve) => { wake = resolve; });
  wake = null;
  return pending.shift()!;
}
