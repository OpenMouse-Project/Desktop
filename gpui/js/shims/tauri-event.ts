// Stands in for `@tauri-apps/api/event`. HID reports use a dedicated binary
// dispatch path so the native reader can filter them before queueing.

export type UnlistenFn = () => void;

interface TauriEvent<T> {
  event: string;
  payload: T;
}

export type InputProtocol = "all" | "hidpp" | "razer-dpi";
type InputListener = (reportId: number, data: Uint8Array) => void;
type InputRoute = [string, InputProtocol];
declare const __host:
  | { setInputListeners?: (routes: InputRoute[]) => void }
  | undefined;

const listeners = new Map<string, Set<(event: TauriEvent<any>) => void>>();

const inputs = new Map<InputListener, InputRoute>();

function syncInputs(): void {
  if (typeof __host !== "undefined") {
    __host.setInputListeners?.([...inputs.values()]);
  }
}

export function listenInputReport(key: string, protocol: InputProtocol, handler: InputListener): UnlistenFn {
  inputs.set(handler, [key, protocol]);
  syncInputs();
  return () => {
    if (inputs.delete(handler)) syncInputs();
  };
}

(globalThis as any).__dispatch = (event: string, payloadJson: string): void => {
  // The synthetic HID host also supplies reports through the JSON bridge.
  if (event === "hid-input-report") {
    const { key, reportId, data } = JSON.parse(payloadJson);
    dispatchInputReport(key, reportId, Uint8Array.from(data));
    return;
  }
  const set = listeners.get(event);
  if (!set || set.size === 0) return;
  const payload = JSON.parse(payloadJson);
  for (const listener of [...set]) listener({ event, payload });
};

function dispatchInputReport(
  key: string,
  reportId: number,
  data: Uint8Array,
): void {
  // A callback can replace a listener. New listeners start with the next report.
  for (const [listener, [deviceKey]] of [...inputs]) {
    if (deviceKey === key) listener(reportId, data);
  }
}

(globalThis as any).__dispatchInputReport = dispatchInputReport;

export async function listen<T>(
  event: string,
  handler: (event: TauriEvent<T>) => void,
): Promise<UnlistenFn> {
  let set = listeners.get(event);
  if (!set) listeners.set(event, (set = new Set()));
  set.add(handler);
  return () => {
    set!.delete(handler);
  };
}
