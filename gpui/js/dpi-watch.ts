// DPI changes a mouse makes on its own (its DPI button), for the on-screen toast.
// The driver that just read a mouse stays subscribed instead of closing; only
// drivers that can report them qualify: onDpiChange hands the DPI itself
// (Razer), onDpiStageChange only the stage (Logitech in onboard mode), so that
// one costs a DPI read per press, under the device lock. Idle, it sends nothing.

import { withHidOpenLock } from "./native-hid/hid-open-lock";

export type DpiChange = { key: string; stage: number | null; dpi: number | null };

const watching = new Map<string, () => Promise<void>>();
const pending: DpiChange[] = [];
let wake: (() => void) | null = null;

function push(change: DpiChange): void {
  pending.push(change);
  if (pending.length > 16) pending.shift();
  wake?.();
}

/** Keeps `client` listening for `key` when it can report DPI changes, replacing the
 * previous one for that key. False when it cannot: the caller closes it as usual. */
export function watchDpi(key: string, client: any, stages: readonly number[] | undefined): boolean {
  let unsubscribe: () => void;
  if (typeof client?.onDpiChange === "function") {
    unsubscribe = client.onDpiChange((dpi: number) => push({ key, stage: null, dpi }));
  } else if (typeof client?.onDpiStageChange === "function") {
    unsubscribe = client.onDpiStageChange(async (stage: number) => {
      // The event names only the stage, so ask the mouse for the DPI itself.
      const dpi = typeof client.readCurrentDpi === "function"
        ? await withHidOpenLock<number>(key, () => client.readCurrentDpi()).catch(() => null)
        : stages?.[stage] ?? null;
      push({ key, stage, dpi });
    });
  } else {
    return false;
  }
  const previous = watching.get(key);
  watching.set(key, async () => {
    unsubscribe();
    await client.close().catch(() => undefined);
  });
  void previous?.();
  return true;
}

/** The next DPI change any watched mouse reports; waits until there is one. */
export async function nextDpiChange(): Promise<DpiChange> {
  while (pending.length === 0) await new Promise<void>((resolve) => { wake = resolve; });
  wake = null;
  return pending.shift()!;
}
