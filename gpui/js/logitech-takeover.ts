import { isHidBusyError, isHidOpenLocked, msSinceHidRelease, withHidOpenLock, withHidOpenLockRetrying } from "./native-hid/hid-open-lock";

export type TakeoverPlan = { controls: number[]; hostButtons: number[] };
export type TakeoverEvent = { control: number; down: boolean; ageMs: number };
type Mode = "Onboard" | "Host";
export interface TakeoverClient {
  readButtons(): Promise<Array<{ controlId: number; diverted: boolean }>>;
  divertButtons(controlIds: number[]): Promise<unknown>;
  clearButtonDiversion(): Promise<unknown>;
  onDivertedButtons(listener: (held: number[]) => void): () => void;
  setOnboardMode(mode: Mode): Promise<unknown>;
  startButtonListener(): Promise<unknown>;
  stopButtonListener(): Promise<unknown>;
  onButtonChange(listener: (buttons: number) => void): () => void;
  close(): Promise<void>;
}
type Queued = { control: number; down: boolean; time: number };
type Session = { touched: number; release: () => void; ready: Promise<void>; done: Promise<void> };

const HOST_BITS = [0x08, 0x10];
const IDLE_MS = 1500;
const WAIT_MS = 100;
const QUIET_MS = 300;
const MAX_AGE_MS = 30000;

export type TakeoverOptions = {
  connected?: (key: string) => boolean;
  modeChanged?: (key: string, mode: Mode) => void;
  onError?: (key: string) => void;
  quietMs?: number;
  maxAgeMs?: number;
};

const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

export class Takeover {
  private plans = new Map<string, TakeoverPlan>();
  private hostFrom = new Map<string, Mode>();
  private sessions = new Map<string, Session>();
  private queues = new Map<string, Queued[]>();
  private arrived = new Map<string, () => void>();

  constructor(private open: (key: string) => Promise<TakeoverClient>, private options: TakeoverOptions = {}) {}

  private async setMode(client: TakeoverClient, key: string, mode: Mode) {
    await client.setOnboardMode(mode);
    this.options.modeChanged?.(key, mode);
  }

  async sync(key: string, plan: TakeoverPlan, mode: Mode = "Onboard"): Promise<TakeoverPlan & { hostFrom: Mode | null }> {
    const before = this.plans.get(key);
    this.plans.set(key, plan);
    if (plan.hostButtons.length && !this.hostFrom.has(key)) this.hostFrom.set(key, mode);
    if (JSON.stringify(before) !== JSON.stringify(plan)) await this.pause(key);
    return { ...plan, hostFrom: this.hostFrom.get(key) ?? null };
  }

  async drain(key: string): Promise<TakeoverEvent[]> {
    const plan = this.plans.get(key);
    if (!plan && !this.queues.get(key)?.length) return [];
    if (plan && this.options.connected && !this.options.connected(key)) {
      await this.pause(key);
      throw new Error("The mouse isn't connected.");
    }
    if (plan) {
      if (!this.sessions.has(key) && (isHidOpenLocked(key) || msSinceHidRelease(key) < (this.options.quietMs ?? QUIET_MS))) {
        await wait(WAIT_MS);
        return [];
      }
      const session = this.sessions.get(key) ?? this.start(key, plan);
      session.touched = Date.now();
      try {
        await session.ready;
      } catch (error) {
        if (isHidBusyError(error)) {
          await wait(WAIT_MS);
          return [];
        }
        throw error;
      }
    }
    const queue = this.queue(key);
    if (!queue.length && plan) {
      await new Promise<void>((resolve) => {
        const timer = setTimeout(resolve, WAIT_MS);
        this.arrived.set(key, () => { clearTimeout(timer); resolve(); });
      });
      this.arrived.delete(key);
    }
    const now = Date.now();
    return queue.splice(0).map(({ control, down, time }) => ({ control, down, ageMs: now - time }));
  }

  async pause(key: string): Promise<void> {
    const session = this.sessions.get(key);
    if (!session) return;
    session.release();
    await session.done.catch(() => undefined);
  }

  async stop(key: string, restore?: Mode): Promise<void> {
    await this.pause(key);
    this.plans.delete(key);
    const from = restore ?? this.hostFrom.get(key);
    await withHidOpenLockRetrying(key, async () => {
      const client = await this.open(key);
      try {
        await client.clearButtonDiversion().catch(() => undefined);
        if (from) {
          await client.stopButtonListener().catch(() => undefined);
          await this.setMode(client, key, from);
        }
      } finally {
        await client.close().catch(() => undefined);
      }
    });
    this.hostFrom.delete(key);
  }

  async restore(key: string, mode: Mode): Promise<void> {
    await this.pause(key);
    await withHidOpenLockRetrying(key, async () => {
      const client = await this.open(key);
      try {
        await client.stopButtonListener().catch(() => undefined);
        await this.setMode(client, key, mode);
      } finally {
        await client.close().catch(() => undefined);
      }
    });
  }

  private queue(key: string): Queued[] {
    return this.queues.get(key) ?? this.queues.set(key, []).get(key)!;
  }

  private push(key: string, control: number, down: boolean) {
    this.queue(key).push({ control, down, time: Date.now() });
    this.arrived.get(key)?.();
  }

  private start(key: string, plan: TakeoverPlan): Session {
    let release!: () => void, ready!: () => void, reject!: (error: unknown) => void;
    const released = new Promise<void>((resolve) => { release = resolve; });
    const session: Session = {
      touched: Date.now(), release,
      ready: new Promise<void>((resolve, fail) => { ready = resolve; reject = fail; }),
      done: Promise.resolve(),
    };
    this.sessions.set(key, session);
    session.done = withHidOpenLock(key, async () => {
      let client: TakeoverClient | undefined;
      let watchdog: ReturnType<typeof setInterval> | undefined;
      const unsubscribe: Array<() => void> = [];
      const held = new Set<number>();
      try {
        client = await this.open(key);
        const stale = (await client.readButtons()).filter((b) => b.diverted && !plan.controls.includes(b.controlId));
        if (stale.length) await client.clearButtonDiversion();
        if (plan.controls.length) {
          try {
            await client.divertButtons(plan.controls);
          } catch (error) {
            await client.clearButtonDiversion().catch(() => undefined);
            throw error;
          }
        }
        unsubscribe.push(client.onDivertedButtons((now) => {
          for (const control of [...held]) if (!now.includes(control)) { held.delete(control); this.push(key, control, false); }
          for (const control of now) if (!held.has(control)) { held.add(control); this.push(key, control, true); }
        }));
        if (plan.hostButtons.length) {
          await this.setMode(client, key, "Host");
          await client.startButtonListener();
          unsubscribe.push(client.onButtonChange((buttons) => {
            for (const bit of HOST_BITS) {
              if (!plan.hostButtons.includes(bit)) continue;
              const down = (buttons & bit) !== 0;
              if (down === held.has(bit)) continue;
              if (down) held.add(bit); else held.delete(bit);
              this.push(key, bit, down);
            }
          }));
        } else if (this.hostFrom.has(key)) {
          await client.stopButtonListener().catch(() => undefined);
          await this.setMode(client, key, this.hostFrom.get(key)!);
          this.hostFrom.delete(key);
        }
        ready();
        const opened = Date.now();
        const maxAge = this.options.maxAgeMs ?? MAX_AGE_MS;
        watchdog = setInterval(() => {
          if (Date.now() - session.touched > IDLE_MS || Date.now() - opened > maxAge) release();
        }, Math.min(500, maxAge / 2));
        await released;
      } finally {
        if (watchdog !== undefined) clearInterval(watchdog);
        unsubscribe.forEach((stop) => stop());
        for (const control of held) this.push(key, control, false);
        await client?.close().catch(() => undefined);
      }
    })
      .catch((error) => {
        this.options.onError?.(key);
        reject(error);
      })
      .finally(() => { if (this.sessions.get(key) === session) this.sessions.delete(key); });
    return session;
  }
}
