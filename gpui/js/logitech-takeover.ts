import { isHidBusyError, isHidOpenLocked, msSinceHidRelease, withHidOpenLock, withHidOpenLockRetrying } from "./native-hid/hid-open-lock";

export type TakeoverPlan = { controls: number[]; hostButtons: number[]; fromHost?: boolean };
export type TakeoverEvent = { control: number; down: boolean; ageMs: number; stored?: number[] };
type Mode = "Onboard" | "Host";
export interface TakeoverClient {
  readButtons(): Promise<Array<{ controlId: number; diverted: boolean }>>;
  divertButtons(controlIds: number[]): Promise<unknown>;
  clearButtonDiversion(): Promise<unknown>;
  onDivertedButtons(listener: (held: number[]) => void): () => void;
  setOnboardMode(mode: Mode): Promise<unknown>;
  readMode(): Promise<string>;
  readOnboardProfiles(): Promise<Array<{ sector: number; isCurrent: boolean; buttonAssignments: Array<{ button: number; raw?: number[] }> }>>;
  startButtonListener(): Promise<unknown>;
  stopButtonListener(): Promise<unknown>;
  onButtonChange(listener: (buttons: number) => void): () => void;
  close(): Promise<void>;
}
type Queued = { control: number; down: boolean; time: number; stored?: number[] };
type Session = { touched: number; release: () => void; ready: Promise<void>; done: Promise<void> };

const HOST_BITS = [0x08, 0x10];
const G502_X_HOST_BITS = [0x08, 0x20];
const SIDE_ROWS = [3, 4];
const G502_X_SIDE_ROWS = [3, 5];
const IDLE_MS = 1500;
const WAIT_MS = 100;
const QUIET_MS = 300;
const MAX_AGE_MS = 30000;

export type TakeoverOptions = {
  connected?: (key: string) => boolean;
  modelOf?: (key: string) => string | undefined;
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
  private held = new Map<string, Set<number>>();
  private listening = new Map<string, { client: TakeoverClient; close: () => Promise<void> }>();
  private stale = new Set<string>();
  private stored = new Map<string, { sector?: number; raw: Array<number[] | undefined>; fresh: boolean }>();

  constructor(private open: (key: string) => Promise<TakeoverClient>, private options: TakeoverOptions = {}) {}

  private isG502X(key: string): boolean {
    return /G502\s*X/i.test(this.options.modelOf?.(key) ?? "");
  }

  private async setMode(client: TakeoverClient, key: string, mode: Mode) {
    await client.setOnboardMode(mode);
    this.options.modeChanged?.(key, mode);
  }

  async sync(key: string, plan: TakeoverPlan, mode: Mode = "Onboard"): Promise<TakeoverPlan & { hostFrom: Mode | null }> {
    const before = this.plans.get(key);
    this.plans.set(key, plan);
    if (plan.hostButtons.length && (plan.fromHost || !this.hostFrom.has(key))) this.hostFrom.set(key, plan.fromHost ? "Host" : mode);
    if (JSON.stringify(before) !== JSON.stringify(plan)) {
      this.stale.add(key);
      await this.end(key);
    }
    return { ...plan, hostFrom: this.hostFrom.get(key) ?? null };
  }

  async drain(key: string): Promise<TakeoverEvent[]> {
    const plan = this.plans.get(key);
    if (!plan && !this.queues.get(key)?.length) {
      await wait(WAIT_MS);
      return [];
    }
    if (plan && this.options.connected && !this.options.connected(key)) {
      await this.end(key);
      throw new Error("The mouse isn't connected.");
    }
    if (plan) {
      if (!this.sessions.has(key) && (isHidOpenLocked(key) || msSinceHidRelease(key) < (this.options.quietMs ?? QUIET_MS))) {
        await wait(WAIT_MS);
        return this.take(key);
      }
      const session = this.sessions.get(key) ?? this.start(key, plan);
      session.touched = Date.now();
      try {
        await session.ready;
      } catch (error) {
        if (isHidBusyError(error)) {
          await wait(WAIT_MS);
          return this.take(key);
        }
        throw error;
      }
    }
    if (!this.queue(key).length && plan) {
      await new Promise<void>((resolve) => {
        const timer = setTimeout(resolve, WAIT_MS);
        this.arrived.set(key, () => { clearTimeout(timer); resolve(); });
      });
      this.arrived.delete(key);
    }
    return this.take(key);
  }

  async pause(key: string): Promise<void> {
    const session = this.sessions.get(key);
    if (!session) return;
    session.release();
    await session.done.catch(() => undefined);
  }

  assignmentsChanged(key: string) {
    this.stale.add(key);
    const stored = this.stored.get(key);
    if (stored) stored.fresh = false;
  }

  listenerLost(key: string) {
    if (!this.plans.get(key)?.hostButtons.length) return;
    this.stale.add(key);
    this.releaseHeld(key);
    this.sessions.get(key)?.release();
  }

  async stop(key: string, restore?: Mode): Promise<void> {
    await this.end(key);
    this.plans.delete(key);
    const from = restore ?? this.hostFrom.get(key);
    if (from === "Host") this.hostFrom.delete(key);
    await withHidOpenLockRetrying(key, async () => {
      const client = await this.open(key);
      try {
        await client.clearButtonDiversion().catch(() => undefined);
        const unlistened = client.stopButtonListener();
        await (from === "Onboard" ? unlistened.catch(() => undefined) : unlistened);
        if (from && from !== "Host") await this.setMode(client, key, from);
      } finally {
        await client.close().catch(() => undefined);
      }
    });
    this.hostFrom.delete(key);
    this.stored.delete(key);
  }

  async leaveHost(key: string): Promise<TakeoverPlan | undefined> {
    const plan = this.plans.get(key);
    if (!plan?.fromHost) return undefined;
    this.plans.delete(key);
    await this.end(key);
    this.hostFrom.delete(key);
    this.stored.delete(key);
    await withHidOpenLockRetrying(key, async () => {
      const client = await this.open(key);
      try {
        await client.stopButtonListener();
      } finally {
        await client.close().catch(() => undefined);
      }
    }).catch(() => undefined);
    return plan;
  }

  async restore(key: string, mode: Mode): Promise<void> {
    await this.pause(key);
    this.stale.add(key);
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

  private take(key: string): TakeoverEvent[] {
    const now = Date.now();
    return this.queue(key).splice(0).map(({ time, ...event }) => ({ ...event, ageMs: now - time }));
  }

  private push(key: string, control: number, down: boolean, stored?: number[]) {
    this.queue(key).push({ control, down, time: Date.now(), ...(stored && { stored }) });
    this.arrived.get(key)?.();
  }

  private heldOn(key: string): Set<number> {
    return this.held.get(key) ?? this.held.set(key, new Set()).get(key)!;
  }

  private releaseHeld(key: string) {
    const held = this.heldOn(key);
    for (const control of held) this.push(key, control, false);
    held.clear();
  }

  private async end(key: string): Promise<void> {
    await this.pause(key);
    this.releaseHeld(key);
    await this.stopListening(key);
  }

  private async stopListening(key: string): Promise<void> {
    const listening = this.listening.get(key);
    this.listening.delete(key);
    await listening?.close();
  }

  private async takenOver(client: TakeoverClient, plan: TakeoverPlan): Promise<boolean> {
    if (plan.hostButtons.length && (await client.readMode()) !== "Host") return false;
    if (!plan.controls.length) return true;
    const buttons = await client.readButtons();
    return plan.controls.every((control) => buttons.some((b) => b.controlId === control && b.diverted));
  }

  private async readStored(client: TakeoverClient, key: string): Promise<void> {
    const profiles = await client.readOnboardProfiles();
    const before = this.stored.get(key)?.sector;
    const running = profiles.find((profile) => profile.isCurrent) ?? profiles.find((profile) => profile.sector === before);
    const rows = this.isG502X(key) ? G502_X_SIDE_ROWS : SIDE_ROWS;
    const raw = HOST_BITS.map((_, i) => running?.buttonAssignments.find((b) => b.button === rows[i])?.raw);
    this.stored.set(key, { sector: running?.sector, raw, fresh: true });
  }

  private async takeOver(key: string, plan: TakeoverPlan): Promise<TakeoverClient> {
    this.stale.delete(key);
    const client = await this.open(key);
    const unsubscribe: Array<() => void> = [];
    const held = this.heldOn(key);
    const close = async () => {
      unsubscribe.forEach((stop) => stop());
      await client.close().catch(() => undefined);
    };
    try {
      if (held.size && !(await this.takenOver(client, plan))) this.releaseHeld(key);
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
        const unassigned = HOST_BITS.some((bit) => !plan.hostButtons.includes(bit));
        if (unassigned && this.hostFrom.get(key) === "Onboard" && !this.stored.get(key)?.fresh) {
          await this.readStored(client, key).catch(() => this.readStored(client, key)).catch(() => undefined);
        }
        await this.setMode(client, key, "Host");
        await client.startButtonListener();
        unsubscribe.push(client.onButtonChange((buttons) => {
          const sent = this.isG502X(key) ? G502_X_HOST_BITS : HOST_BITS;
          HOST_BITS.forEach((bit, i) => {
            const down = (buttons & sent[i]!) !== 0;
            if (down === held.has(bit)) return;
            if (down) held.add(bit); else held.delete(bit);
            this.push(key, bit, down, plan.hostButtons.includes(bit) ? undefined : this.stored.get(key)?.raw[i]);
          });
        }));
      } else if (this.hostFrom.has(key)) {
        await client.stopButtonListener().catch(() => undefined);
        await this.setMode(client, key, this.hostFrom.get(key)!);
        this.hostFrom.delete(key);
        this.stored.delete(key);
      }
    } catch (error) {
      await close();
      throw error;
    }
    await this.stopListening(key);
    this.listening.set(key, { client, close });
    return client;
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
      const kept = this.stale.has(key) ? undefined : this.listening.get(key)?.client;
      const client = kept && (await this.takenOver(kept, plan))
        ? kept
        : await this.takeOver(key, plan).catch((error) => { this.stale.add(key); throw error; });
      ready();
      let checked = Date.now();
      let lost = false;
      let checking: Promise<void> | undefined;
      const maxAge = this.options.maxAgeMs ?? MAX_AGE_MS;
      const watchdog = setInterval(() => {
        if (checking) return;
        if (Date.now() - session.touched > IDLE_MS) release();
        else if (Date.now() - checked > maxAge) {
          checking = this.takenOver(client, plan).catch(() => false).then((still) => {
            checking = undefined;
            checked = Date.now();
            lost = !still;
            if (lost) release();
          });
        }
      }, Math.min(500, maxAge / 2));
      await released;
      clearInterval(watchdog);
      await checking;
      if (lost) {
        this.releaseHeld(key);
        await this.stopListening(key);
      }
    })
      .catch(async (error) => {
        if (!isHidBusyError(error)) {
          this.releaseHeld(key);
          await this.stopListening(key);
        }
        this.options.onError?.(key);
        reject(error);
      })
      .finally(() => { if (this.sessions.get(key) === session) this.sessions.delete(key); });
    return session;
  }
}
