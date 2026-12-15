// Stands in for `@tauri-apps/api/event`. Rust pushes events (the HID reader
// threads' `hid-input-report`) through `globalThis.__dispatch`.

export type UnlistenFn = () => void;

interface TauriEvent<T> {
  event: string;
  payload: T;
}

declare const __host:
  | { setInputListenerCount?: (count: number) => void }
  | undefined;

const listeners = new Map<string, Set<(event: TauriEvent<any>) => void>>();

function syncInputListenerCount(event: string): void {
  if (event !== "hid-input-report") return;
  const count = listeners.get(event)?.size ?? 0;
  if (typeof __host !== "undefined") {
    __host.setInputListenerCount?.(count);
  }
}

(globalThis as any).__dispatch = (event: string, payloadJson: string): void => {
  const set = listeners.get(event);
  if (!set || set.size === 0) return;
  const payload = JSON.parse(payloadJson);
  for (const listener of [...set]) listener({ event, payload });
};

(globalThis as any).__dispatchInputReport = (
  key: string,
  reportId: number,
  data: Uint8Array,
): void => {
  const set = listeners.get("hid-input-report");
  if (!set || set.size === 0) return;
  const event = { event: "hid-input-report", payload: { key, reportId, data } };
  for (const listener of [...set]) listener(event);
};

export async function listen<T>(
  event: string,
  handler: (event: TauriEvent<T>) => void,
): Promise<UnlistenFn> {
  let set = listeners.get(event);
  if (!set) listeners.set(event, (set = new Set()));
  set.add(handler);
  syncInputListenerCount(event);
  return () => {
    set!.delete(handler);
    syncInputListenerCount(event);
  };
}
