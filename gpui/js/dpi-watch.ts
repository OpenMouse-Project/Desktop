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

interface AxesClient {
  resolveDpiFeature(): Promise<{ index: number; legacy: boolean }>;
  readDpi(featureIndex: number): Promise<{ dpi: number; dpiY: number }>;
}

declare const __host: { dpiChanged?: (json: string) => void } | undefined;

type Connection = { token: string; stop?: () => void; lost?: boolean };
const connections = new Map<string, Connection>();

function push(change: DpiChange): void {
  if (typeof __host !== "undefined") __host.dpiChanged?.(JSON.stringify(change));
}

function readsAxes(client: object): client is AxesClient {
  const { resolveDpiFeature, readDpi } = client as Partial<AxesClient>;
  return typeof resolveDpiFeature === "function" && typeof readDpi === "function";
}

async function readAxes(client: DpiClient): Promise<{ dpi?: number | null; dpiY?: number | null } | undefined> {
  if (readsAxes(client)) {
    const { index, legacy } = await client.resolveDpiFeature();
    if (!legacy) return client.readDpi(index);
  }
  return client.readStatus?.();
}

/** A key can survive a physical reconnect. Invalidate both installed watchers
 * and scans still waiting for their status read on the old connection. */
export function syncDpiConnections(tokens: ReadonlyMap<string, string>, ended: ReadonlySet<string> = new Set()): void {
  const lost = new Set<string>();
  for (const [key, connection] of connections) {
    if (connection.stop && ended.has(key)) connection.lost = true;
    if (tokens.get(key) !== connection.token) {
      if (connection.stop || connection.lost) lost.add(key);
      connections.delete(key);
      connection.stop?.();
    }
  }
  for (const [key, token] of tokens) {
    if (!connections.has(key)) connections.set(key, { token, lost: lost.has(key) });
  }
}

export function dpiWatchLost(key: string): boolean {
  return connections.get(key)?.lost === true;
}

/** Capture the connection before scanning. The caller closes clients we decline. */
export function dpiWatcherFor(key: string, token: string) {
  const connection = connections.get(key);
  if (connection?.token === token) connection.lost = false;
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
            // values from the same read, even after a profile switch.
            if (separateAxes) {
              const axes = await readAxes(client);
              if (axes?.dpi == null || axes.dpiY == null) return null;
              return { dpi: axes.dpi, dpiY: axes.dpiY };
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
      void client.close().catch(() => undefined);
    };
    return true;
  };
}
