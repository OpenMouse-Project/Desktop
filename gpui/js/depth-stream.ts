// Live readings from a mouse: its magnetic buttons' travel, or its status as
// it changes. One driver is held open while the page polls; it is closed as
// soon as polling stops, or before anything else opens the device.

import { candidatesForDevice, createCandidateClient } from "./native-hid/brands";
import { withHidOpenLock } from "./native-hid/hid-open-lock";
import { TauriHidDevice, type HidInterfaceInfo } from "./native-hid/tauri-hid-device";

export type Depths = [number, number];
type Sample<T> = { time: number; value: T };
type Session<T> = {
  key: string;
  samples: Sample<T>[];
  touched: number;
  /** Resolves the call waiting for the next reading. */
  arrived?: () => void;
  release: () => void;
  ready: Promise<void>;
  done: Promise<void>;
};
type Open<T> = (key: string, sample: (value: T) => void) => Promise<() => Promise<void>>;

/** A session nobody has asked about for this long is closed. */
const IDLE_MS = 1500;
/** The longest a call waits for a reading before returning none. */
const WAIT_MS = 100;

export class LiveStream<T> {
  private session?: Session<T>;
  constructor(private open: Open<T>) {}

  /** The samples since the last call, as soon as there is at least one,
   * opening the device if need be. */
  async drain(key: string): Promise<Array<{ ageMs: number; value: T }>> {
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
    return session.samples.splice(0).map((s) => ({ ageMs: now - s.time, value: s.value }));
  }

  private start(key: string) {
    let release!: () => void, ready!: () => void, reject!: (error: unknown) => void;
    const released = new Promise<void>((resolve) => { release = resolve; });
    const session: Session<T> = {
      key, samples: [], touched: Date.now(), release,
      ready: new Promise<void>((resolve, fail) => { ready = resolve; reject = fail; }),
      done: Promise.resolve(),
    };
    this.session = session;
    session.done = withHidOpenLock(key, async () => {
      let close: (() => Promise<void>) | undefined;
      let watchdog: ReturnType<typeof setInterval> | undefined;
      try {
        close = await this.open(key, (value) => {
          session.samples.push({ time: Date.now(), value });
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
export function openTravel(info: HidInterfaceInfo): (sample: (depths: Depths) => void) => Promise<() => Promise<void>> {
  return async (emit) => {
    const sample = (left: number, right: number) => {
      if (Number.isFinite(left) && Number.isFinite(right)) emit([left, right]);
    };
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

/**
 * Opens the device's driver and hands over its status each time the driver says
 * it changed, for drivers that announce changes themselves (a DPI-button press,
 * a pairing change). Only drivers known to tolerate staying open are used.
 */
export function openStatus(info: HidInterfaceInfo, driver: string): (sample: (status: unknown) => void) => Promise<() => Promise<void>> {
  return async (sample) => {
    const client = LIVE_STATUS_DRIVERS.has(driver)
      ? candidatesForDevice(info).map((c) => createCandidateClient(info, c) as any).find((c) => c?.constructor.name === driver)
      : undefined;
    if (typeof client?.startNotifications !== "function") throw new Error("Live status is not supported by this driver");
    try {
      const live = await client.startNotifications(() => {
        client.readStatus().then(sample, () => undefined);
      });
      if (!live) throw new Error("Live status is not supported by this mouse");
    } catch (error) {
      await client.close().catch(() => undefined);
      throw error;
    }
    return async () => { await client.close().catch(() => undefined); };
  };
}

/**
 * Drivers whose `startNotifications` only listens, verified on hardware to
 * leave the mouse working while held open (scan.ts explains why that is not a
 * given). ponytail: allowlist; add a driver once it has been checked on its mouse.
 */
export const LIVE_STATUS_DRIVERS = new Set(["AmketteXsFlowHidClient"]);
