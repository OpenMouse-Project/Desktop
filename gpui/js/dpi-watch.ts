// Razer reports the actual DPI. Logitech in onboard mode reports a stage,
// then needs a sensor read under the same lock as a configuration change.
import { withHidOpenLockRetrying } from "./native-hid/hid-open-lock";

export type DpiChange = { key: string; stage: number | null; dpi: number | null; dpiY?: number };

interface DpiClient {
  close(): Promise<void>;
  onDpiChange?(listener: (dpi: number) => void): () => void;
  onDpiStageChange?(listener: (stage: number) => void): () => void;
  readCurrentDpi?(): Promise<number>;
  readStatus?(): Promise<{ dpi?: number | null; dpiY?: number | null }>;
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
  return (client: DpiClient, separateAxes = false): boolean => {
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
      // The sensor reports only its current value. Coalesce presses while
      // waiting for the lock and discard any read overtaken on the wire.
      let latest: number | undefined;
      let reading = false;
      async function drain() {
        reading = true;
        while (active && latest !== undefined) {
          let stage = latest;
          latest = undefined;
          const axes = await withHidOpenLockRetrying(key, async () => {
            if (!active) return null;
            stage = latest ?? stage;
            latest = undefined;
            // readCurrentDpi exposes X only. A split-axis sensor needs both
            // values from the same status read, even after a profile switch.
            if (separateAxes) {
              const status = await client.readStatus?.();
              if (status?.dpi == null || status.dpiY == null) return null;
              return { dpi: status.dpi, dpiY: status.dpiY };
            }
            return { dpi: await client.readCurrentDpi?.() ?? null };
          }, { intervalMs: 50, timeoutMs: 500 }).catch(() => null);
          if (active && latest === undefined) push({ key, stage, ...(axes ?? { dpi: null }) });
        }
        reading = false;
      }
      unsubscribe = client.onDpiStageChange((stage) => {
        if (!active) return;
        latest = stage;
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
