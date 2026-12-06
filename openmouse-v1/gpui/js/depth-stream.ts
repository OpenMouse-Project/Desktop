// Live travel of a mouse's magnetic buttons. One driver is held open while the
// page polls; it is closed as soon as polling stops, or before anything else
// opens the device.

import { candidatesForDevice } from "./native-hid/brands";
import { withHidOpenLock } from "./native-hid/hid-open-lock";
import { TauriHidDevice, type HidInterfaceInfo } from "./native-hid/tauri-hid-device";

export type Depths = [number, number];
type Sample = { time: number; depths: Depths };
type Session = {
  key: string;
  samples: Sample[];
  touched: number;
  /** Resolves the call waiting for the next reading. */
  arrived?: () => void;
  release: () => void;
  ready: Promise<void>;
  done: Promise<void>;
};
type Open = (key: string, sample: (left: number, right: number) => void) => Promise<() => Promise<void>>;

/** A session nobody has asked about for this long is closed. */
const IDLE_MS = 1500;
/** The longest a call waits for a reading before returning none. */
const WAIT_MS = 100;

export class DepthStream {
  private session?: Session;
  constructor(private open: Open) {}

  /** The samples since the last call, as soon as there is at least one,
   * opening the device if need be. */
  async drain(key: string): Promise<Array<{ ageMs: number; depths: Depths }>> {
    if (this.session && this.session.key !== key) await this.stop();
    if (!this.session) this.start(key);
    const session = this.session!;
    session.touched = Date.now();
    await session.ready;
    if (!session.samples.length) {
      await new Promise<void>((resolve) => {
        const timer = setTimeout(resolve, WAIT_MS);
        session.arrived = () => { clearTimeout(timer); resolve(); };
      });
      session.arrived = undefined;
    }
    const now = Date.now();
    return session.samples.splice(0).map((s) => ({ ageMs: now - s.time, depths: s.depths }));
  }

  private start(key: string) {
    let release!: () => void, ready!: () => void, reject!: (error: unknown) => void;
    const released = new Promise<void>((resolve) => { release = resolve; });
    const session: Session = {
      key, samples: [], touched: Date.now(), release,
      ready: new Promise<void>((resolve, fail) => { ready = resolve; reject = fail; }),
      done: Promise.resolve(),
    };
    this.session = session;
    session.done = withHidOpenLock(key, async () => {
      let close: (() => Promise<void>) | undefined;
      let watchdog: ReturnType<typeof setInterval> | undefined;
      try {
        close = await this.open(key, (left, right) => {
          if (!Number.isFinite(left) || !Number.isFinite(right)) return;
          session.samples.push({ time: Date.now(), depths: [left, right] });
          if (session.samples.length > 256) session.samples.shift();
          session.arrived?.();
        });
        ready();
        watchdog = setInterval(() => { if (Date.now() - session.touched > IDLE_MS) release(); }, 500);
        await released;
      } finally {
        if (watchdog !== undefined) clearInterval(watchdog);
        await close?.();
      }
    })
      .catch(reject)
      .finally(() => { if (this.session === session) this.session = undefined; });
  }

  /** Closes the running session, if it is for `key` (any, without one). */
  async stop(key?: string): Promise<void> {
    const session = this.session;
    if (!session || (key !== undefined && session.key !== key)) return;
    session.release();
    await session.done;
  }
}

/** Opens the first driver for the device that reports button travel. */
export function openTravel(info: HidInterfaceInfo): (sample: (left: number, right: number) => void) => Promise<() => Promise<void>> {
  return async (sample) => {
    for (const candidate of candidatesForDevice(info)) {
      const client = candidate.create(new TauriHidDevice(info, candidate.preferredCollection)) as any;
      const analog = typeof client?.onAnalogPress === "function" && typeof client?.startAnalogPressStream === "function";
      if (typeof client?.onButtonDepth !== "function" && !analog) continue;
      try {
        await client.open();
        if (analog) {
          if (typeof client.resolveDeviceIndex === "function") await client.resolveDeviceIndex();
          const unsubscribe = client.onAnalogPress((left: number, right: number) => sample(left * 10, right * 10));
          await client.startAnalogPressStream();
          return async () => {
            unsubscribe();
            await client.stopAnalogPressStream().catch(() => undefined);
            await client.close().catch(() => undefined);
          };
        }
        const unsubscribe = client.onButtonDepth(sample);
        return async () => {
          unsubscribe();
          await client.close().catch(() => undefined);
        };
      } catch (error) {
        await client.close().catch(() => undefined);
        throw error;
      }
    }
    throw new Error("Live button travel is not supported by this driver");
  };
}
