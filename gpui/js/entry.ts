// Entry for the JS bundle embedded in the GPUI app (see build.mjs). Exposes
// the same list/connect flow the Tauri app runs (src/native-hid/scan.ts),
// bundled unmodified, behind two JSON-in/JSON-out functions for Rust.

import { snapDpi } from "@openmouse/protocol/logitech";
import "./globals";
import "./wlmouse-apply";
import { macroOp } from "./macros";
import { callClientMethod as genericCall } from "./generic-write";
import { connectKeyboard, describeKeyboard, discoverKeyboardReceiver, listKeyboards, keyboardMacroOp, keyboardOp, writeKeyboard } from "./keyboards";
import { isTartarusV2Info, writeTartarusV2 } from "./razer-tartarus";
import { DepthStream, openTravel } from "./depth-stream";
import { napeEditedLayer, readNapeLayer } from "./nape-controls";
import { ALL_STAGE_SUPPORT, driverSetters, stageSupport } from "./dpi-stages";
import { isMockKey, mockBrand, mockKeyboard, mockKeyboardOp, mockMchoseSections, mockMchoseWrite, mockCandidates, mockDepths, mockOnboard, mockOnboardAction, mockStatus } from "./mock";
import { artBounds, deviceImageCandidates } from "./native-hid/device-images";
import * as logitechWrite from "./native-hid/logitech-actions";
import * as genericWrite from "./native-hid/write";
import { deviceCapabilities, dpiBounds } from "./native-hid/write";
import { DPI_MAX, DPI_MIN, DPI_PRESETS, DPI_STEP, GAMING_SURFACE_MODES, presetsOnGrid } from "./lib/logitech-controls";
import { batteryFeature, invalidateLogitechIndex, openLogitechClient, withLogitechClient } from "./native-hid/logitech-actions";
import { Takeover, type TakeoverClient, type TakeoverPlan } from "./logitech-takeover";
import { LOGITECH_BUTTON_ACTIONS, capabilitiesForFormat, factoryDirectoryForFormat } from "@openmouse/protocol/drivers/logitech/onboard-profiles";
import { dpiStageIndicesToEdit, readActiveDpiIndex, readLiveDpi, readProfileMode, reloadProfileAndVerify, runsProfile, stageAfterEdit } from "./native-hid/logitech-onboard";
import { LOGITECH_COMMANDS, commandFor } from "./lib/logitech-commands";
import { applyGameProfile } from "./lib/game-profiles";
import { currentStage, isStoredButton, isStoredSetting, liveSettings, runsOnboard, sameMouse, takeHomeMode, unitOf, withoutLiftOff, writeStoredProfile } from "./logitech-buttons";
import { applyX11DpiEdits, type X11DpiEdits } from "./native-hid/write";

/** Controls the batched X11 edit in write.ts can carry in one report write. */
const batchableControl = (id: string) =>
  /^perf\.stage\.x\.\d+$/.test(id)
  || id === "perf.dpiStage"
  || id === "perf.angleSnapping"
  || id === "perf.rippleControl"
  || id === "perf.motionSync";

/**
 * The `status` field a live write maintains for a control, where one
 * exists. Controls with no entry here keep a possibly-stale descriptor
 * value, so applyProfile must not skip them on that cache (see its
 * unchanged filter). Keep in sync with controls.ts writeControl /
 * dpi-stages.ts writeStage.
 */
function maintainedStatusField(id: string): string | undefined {
  if (/^perf\.stage\.x\.\d+$/.test(id)) return "dpiStages";
  switch (id) {
    case "perf.dpiStage": return "activeDpiStage";
    case "perf.angleSnapping": return "angleSnapping";
    case "perf.rippleControl": return "rippleControl";
    case "perf.motionSync": return "motionSync";
    case "perf.angleTuning": return "angleTuning";
    default: return undefined;
  }
}
import { describeControls, profileLighting, setPrefs, writeControl, writeLighting } from "./controls";
import { razerSessionScope, syncRazerSessions } from "./razer-session";
import { connectToInterface, listCandidateInterfaces, type CandidateInterface } from "./native-hid/scan";

let lastList = new Map<string, CandidateInterface>();
const lastStatus = new Map<string, any>();
const lastCaps = new Map<string, any>();
/** What this app has set on each device, for settings a mouse cannot report. */
const written = new Map<string, Record<string, unknown>>();
const writtenTo = (key: string) => written.get(key) ?? written.set(key, {}).get(key)!;
let leaving = false;
const travel = new DepthStream(async (key, sample) => {
  const info = lastList.get(key)?.info;
  if (!info) throw new Error("The mouse isn't connected.");
  return openTravel(info)(sample);
});
const takeover = new Takeover(async (key) => {
  const info = lastList.get(key)?.info;
  if (!info) throw new Error("The mouse isn't connected.");
  const client: any = await openLogitechClient(info);
  client.readMode = async () => (await client.readProfileState((await client.getFeature(0x8100)).index)).deviceMode;
  client.device.addEventListener("inputreport", ({ data }: HIDInputReportEvent) => {
    const [slot, feature, call = 0] = new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
    if (feature === client.buttonListenerFeatureIndex && slot === client.deviceIndex && call >> 4 === 2) takeover.listenerLost(key);
  });
  return client as TakeoverClient;
}, {
  connected: (key) => lastList.has(key),
  modelOf: (key) => lastStatus.get(key)?.name,
  modeChanged: (key, mode) => {
    const status = lastStatus.get(key);
    if (status) status.deviceMode = mode;
  },
  onError: (key) => {
    invalidateLogitechIndex(key);
  },
});
async function quiet(key: string, writes = false): Promise<void> {
  await travel.stop(key);
  await takeover.pause(lastList.get(key)?.info.receiverKey ?? key);
  if (writes) takeover.assignmentsChanged(key);
}
const mockWanted = (): string => String((globalThis as any).__mock ?? "");

/**
 * Resolves a candidate interface by key, re-listing once if missing so a device
 * that briefly dropped off USB and re-enumerated recovers without requiring a
 * manual rescan (#85).
 */
async function resolveCandidate(key: string): Promise<CandidateInterface> {
  const cached = lastList.get(key);
  if (cached) return cached;
  await (globalThis as any).__api.listCandidates();
  const refreshed = lastList.get(key);
  if (refreshed) return refreshed;
  throw new Error(`Unknown interface ${key}; list candidates first.`);
}

(globalThis as any).__api = {
  async listCandidates(): Promise<string> {
    // A trailing "!" on OPENMOUSE_MOCK (e.g. "ulx!") lists only the fakes.
    const rawCandidates = mockWanted().endsWith("!") ? [] : await listCandidateInterfaces();
    // Reserve Razer Tartarus V2 (1532:022b) for the keyboard route even if HID
    // collection metadata is empty, so mouse vendor fallback cannot claim it.
    const candidates = rawCandidates.filter((candidate) => !isTartarusV2Info(candidate.info));
    if (!mockWanted().endsWith("!")) {
      // Mice come first, and a failure to look for keyboards leaves them listed.
      const mice = new Set(candidates.map((candidate) => candidate.info.key));
      const keyboards = await listKeyboards(mice, lastList).catch((error) => {
        console.error("listing keyboards failed:", String(error));
        return [];
      });
      candidates.push(...(keyboards as any[]));
    }
    candidates.push(...(mockCandidates(mockWanted()) as any[]));
    lastList = new Map(candidates.map((candidate) => [candidate.info.key, candidate]));
    syncRazerSessions(candidates.map((candidate) => razerSessionScope(candidate.info.key, candidate.info.connectionToken)));
    return JSON.stringify(candidates);
  },
  async setPrefs(argsJson: string): Promise<string> {
    setPrefs(JSON.parse(argsJson));
    return "{}";
  },
  /** Artwork for a device: URL plus the box-relative placement `deviceArtStyle` computes in the Tauri app, and ordered slug fallbacks. */
  async deviceImage(argsJson: string): Promise<string> {
    const [key, name] = JSON.parse(argsJson) as [string, string];
    const candidates = deviceImageCandidates(key, name);
    const primary = candidates[0];
    const filename = primary.filename;
    const bounds = artBounds(filename);
    let art = null;
    if (bounds) {
      // Same math as deviceArtStyle() in device-images.ts (target 0.5, cap 50).
      const linear = Math.sqrt(bounds.w * bounds.h * bounds.aspect);
      if (linear > 0) {
        const height = Math.min(
          (100 * 0.5) / linear,
          50 / Math.max(bounds.aspect * bounds.w, 0.01),
          50 / Math.max(bounds.h, 0.01),
        );
        art = {
          height,
          aspect: bounds.aspect,
          offsetX: (0.5 - (bounds.x + bounds.w / 2)) * 100,
          offsetY: (0.5 - (bounds.y + bounds.h / 2)) * 100,
        };
      }
    }
    return JSON.stringify({
      filename,
      url: primary.url,
      art,
      fallbacks: candidates.slice(1),
    });
  },
  /** Magnetic button travel since the last call; keeps the stream alive. */
  async buttonDepth(key: string): Promise<string> {
    if (isMockKey(key)) return JSON.stringify(mockDepths());
    const s = lastStatus.get(key);
    if (!s?.magneticButtons?.liveDepth && !s?.analogButtonTuning?.buttons?.length) return "[]";
    await takeover.pause(key);
    return JSON.stringify(await travel.drain(key));
  },
  async takeoverSync(argsJson: string): Promise<string> {
    const { key, plan } = JSON.parse(argsJson) as { key: string; plan: TakeoverPlan };
    if (isMockKey(key)) return JSON.stringify(plan);
    const mode = lastStatus.get(key)?.deviceMode === "Host" ? "Host" : "Onboard";
    return JSON.stringify(await takeover.sync(key, plan, mode));
  },
  async takeoverDrain(key: string): Promise<string> {
    if (isMockKey(key)) return "[]";
    return JSON.stringify(await takeover.drain(key));
  },
  async takeoverWoke(key: string): Promise<string> {
    takeover.listenerLost(key);
    return "{}";
  },
  async takeoverRestore(argsJson: string): Promise<string> {
    const { key, mode } = JSON.parse(argsJson) as { key: string; mode: "Onboard" | "Host" };
    if (!isMockKey(key)) await takeover.restore(key, mode);
    return "{}";
  },
  async takeoverStop(argsJson: string): Promise<string> {
    const { key, restore } = JSON.parse(argsJson) as { key: string; restore?: "Onboard" | "Host" };
    if (!isMockKey(key)) await takeover.stop(key, restore);
    return "{}";
  },
  async stopButtonDepth(): Promise<string> {
    await travel.stop();
    return "{}";
  },
  /** Reads or saves one of a mouse's on-board macros. */
  async macros(argsJson: string): Promise<string> {
    const { key, action, args } = JSON.parse(argsJson) as { key: string; action: string; args: any };
    const candidate = await resolveCandidate(key);
    await quiet(key, true);
    if (isMockKey(key)) return JSON.stringify(action === "read" ? [] : true);
    if ((candidate as any).kind === "keyboard") return JSON.stringify(await keyboardMacroOp(candidate.info, action, args));
    return JSON.stringify(await macroOp(candidate.info, lastStatus.get(key) ?? {}, action, args));
  },
  /** Keys, actuation and lighting of a keyboard. */
  async keyboard(argsJson: string): Promise<string> {
    const { key, action, args } = JSON.parse(argsJson) as { key: string; action: string; args: any };
    const candidate = await resolveCandidate(key);
    if (isMockKey(key)) return JSON.stringify(mockKeyboardOp(action, args, key));
    await takeover.pause(candidate.info.receiverKey ?? key);
    return JSON.stringify(await keyboardOp(candidate.info, action, args));
  },
  async connect(key: string, light = false): Promise<string> {
    await quiet(key);
    const candidate = await resolveCandidate(key);
    const mock = isMockKey(key);
    if ((candidate as any).kind === "keyboard") {
      if (!mock) return JSON.stringify(await connectKeyboard(candidate.info));
      const mocked = describeKeyboard(key, mockKeyboard(key).brand, mockKeyboard(key));
      if (key === "mock:mchose") mocked.tabs.advanced.unshift(...(mockMchoseSections() as any[]));
      return JSON.stringify(mocked);
    }
    const device = mock ? { key, brand: mockBrand(key), driver: "Mock", status: mockStatus(key) as any }
      : await connectToInterface(candidate.info, light ? { configuration: false } : undefined).catch(async (error: unknown) => {
        if (await discoverKeyboardReceiver(candidate.info, error)) {
          const listed = lastList.get(`${key}/keyboard`)?.info;
          if (!listed || listed.connectionToken !== candidate.info.connectionToken) {
            const message = error instanceof Error ? error.message : String(error);
            throw new Error(`${message}\nKeyboard discovered; rescan needed.`);
          }
        }
        throw error;
      });
    const caps = mock ? ({ sleepTimeouts: null, lowPowerThresholds: null, debounceMaxMs: null, debounceOptions: null, dpiMax: 26000 } as any) : deviceCapabilities(candidate.info);
    // Fallback DPI limits and presets per brand, as DevicePerformanceTab.tsx has
    // them: the device's own limits win (dpiBounds), these cover drivers that
    // publish none.
    const razer = device.brand === "Razer";
    const attackShark = device.brand === "Attack Shark";
    const listed: number[] = Array.isArray((device.status as any).dpiOptions) ? [...(device.status as any).dpiOptions].sort((a, b) => a - b) : [];
    const bounds = dpiBounds(device.status, caps, {
      min: Math.max(listed[0] ?? 0, attackShark ? 50 : razer ? 100 : DPI_MIN),
      max: listed[listed.length - 1] ?? (attackShark ? 22000 : razer ? 8500 : DPI_MAX),
      step: attackShark ? 50 : razer ? 100 : DPI_STEP,
    });
    if (!light && !mock && device.brand === "Logitech") {
      const status = device.status as any;
      const needButtons = status.onboardProfileFormat?.supported !== true;
      const needMacroSupport = status.onboardProfileFormat?.supported === true;
      const needPersistent = status.logitechPersistentButtonsSupported === true;
      await withLogitechClient(candidate.info, "connectExtras", async (client: any) => {
        let failed = false;
        const capture = <T>(p: Promise<T>): Promise<T | null> => p.catch(() => {
          failed = true;
          return null;
        });
        const options = await capture(client.getDpiOptions()) as number[] | null;
        status.hidppIndex = client.deviceIndex;
        if (!failed) status.wirelessStatusIndex = (await client.getFeature(0x1d4b).catch(() => null))?.index ?? 0;
        if (!failed) status.batteryFeature = await batteryFeature(client).catch(() => null);
        if (options && options.length > 1) {
          const sorted = [...options].sort((a, b) => a - b);
          status.dpiOptions = sorted;
          const gaps = sorted.slice(1).map((v, i) => v - sorted[i]).filter((gap) => gap > 0);
          Object.assign(bounds, { min: sorted[0], max: sorted[sorted.length - 1], step: Math.min(...gaps), options: sorted });
        }
        if (needButtons) {
          status.logitechButtons = await capture(client.readButtons());
        }
        if (needMacroSupport) {
          status.logitechMacroSupport = await capture(client.readOnboardMacroSupport());
        }
        if (needPersistent) {
          status.logitechPersistentButtons = await capture(client.readPersistentButtons());
        }
        if (failed) invalidateLogitechIndex(key);
      }).catch(() => null);
      if (status.onboardProfileFormat) status.onboardProfileFormat.factory = factoryDirectoryForFormat(status.onboardProfileFormat.id, 255) !== null;
    } else if (Array.isArray((device.status as any).dpiOptions)) {
      const status = device.status as any;
      status.dpiOptions = listed.filter((dpi) => dpi >= bounds.min && dpi <= bounds.max);
      Object.assign(bounds, { options: status.dpiOptions });
    }
    const presets = presetsOnGrid(attackShark ? [400, 800, 1600, 3200, 6400, 12800, 22000] : razer ? [400, 800, 1600, 3200, 6400, 8000] : DPI_PRESETS, (device.status as any).dpiOptions ?? []);
    // What the stage editor needs to know about this device (see dpi-stages.ts).
    Object.assign(device.status, {
      stageSupport: mock ? ALL_STAGE_SUPPORT : stageSupport(candidate.info, device.driver),
      dpiLimits: bounds,
      driverName: device.driver,
      methods: mock ? [] : driverSetters(candidate.info, device.driver),
      written: writtenTo(key),
    });
    // The Nape layer being edited, which reading the status does not include.
    const methods: string[] = (device.status as any).methods;
    if (!light && methods.includes("readLayerKeymap")) {
      const layer = napeEditedLayer(device.status, writtenTo(key));
      (device.status as any).napeKeymap = await readNapeLayer(candidate.info, layer).catch(() => null);
    }
    // Razer mice with a structured class 0x02 button layout (Basilisk, Naga,
    // DeathAdder, Viper, Cobra, Orochi) read their live assignments on connect
    // when they are not already using the legacy `razerButtonMappings` picker.
    if (!light && !mock && device.brand === "Razer" && (device.status as any).razerButtonLayout && !(device.status as any).razerButtonMappings) {
      (device.status as any).razerLayoutButtons = await genericCall(
        candidate.info,
        "readLayoutButtonActions",
      ).catch(() => null);
    }
    // A light battery re-read skips the per-brand extra reads above; don't let
    // it evict cached metadata that other controls read from this status cache.
    if (light) {
      const prior = lastStatus.get(key) as any;
      for (const field of [
        "dpiOptions",
        "napeKeymap",
        "logitechButtons",
        "logitechMacroSupport",
        "logitechPersistentButtons",
        "razerLayoutButtons",
      ]) {
        if (prior?.[field] !== undefined && (device.status as any)[field] === undefined) {
          (device.status as any)[field] = prior[field];
        }
      }
    }
    lastStatus.set(key, device.status);
    lastCaps.set(key, caps);
    return JSON.stringify({
      ...device,
      // `brand` is the registry's label for the driver that answered and what the
      // app's own gating compares against; a product can carry its own brand (an
      // Attack Shark R5 Ultra is driven by the Lamzu driver and says so), which is
      // what a person should be shown.
      displayBrand: device.status.brand || device.brand,
      controls: { dpi: bounds, dpiPresets: presets, surfaceModes: GAMING_SURFACE_MODES },
      tabs: describeControls(device.brand, device.status, caps, razerSessionScope(candidate.info.key, candidate.info.connectionToken)),
    });
  },
  /**
   * Battery-only re-read for the periodic tray/history poll: the same status
   * shape `connect` returns, but without the X11 configuration scan or the
   * per-brand extra reads (see ConnectOptions in scan.ts). Opening the
   * device and waiting for its push-only battery packet is all that poll
   * needs, and it must not pay seconds of gap-spaced feature exchanges on
   * the receiver while the mouse is in use.
   */
  async connectBattery(key: string): Promise<string> {
    return (globalThis as any).__api.connect(key, true);
  },
  /** Logitech onboard profiles, read on demand (a full pass is ~80 round trips). */
  async onboardProfiles(argsJson: string): Promise<string> {
    const { key } = JSON.parse(argsJson) as { key: string };
    await quiet(key);
    if (isMockKey(key)) return JSON.stringify({ ...mockOnboard(LOGITECH_BUTTON_ACTIONS as string[], key), commands: LOGITECH_COMMANDS });
    const candidate = await resolveCandidate(key);
    let unitId: string | null = null;
    const profiles: any[] = await withLogitechClient(candidate.info, "readOnboardProfiles", async (client: any) => {
      unitId = await unitOf(client).catch(() => null);
      const all: any[] = await client.readOnboardProfiles();
      const running = all.find((profile) => profile.isCurrent);
      if (running) running.dpiIndex = await currentStage(client).catch(() => undefined);
      return all;
    });
    // `raw` is a Uint8Array kept for maintainers' captures; the page has no use for it.
    // Each button's `action` becomes the page's command value (a shortcut or media
    // key reads as one, not as "Custom").
    const asCommands = (list: any[] = []) => list.map((a) => ({ ...a, action: commandFor(a.action, a.raw ?? []) }));
    return JSON.stringify({
      unitId,
      profiles: profiles.map(({ raw, ...rest }) => ({ ...rest, buttonAssignments: asCommands(rest.buttonAssignments), gShiftAssignments: asCommands(rest.gShiftAssignments) })),
      actions: LOGITECH_BUTTON_ACTIONS,
      commands: LOGITECH_COMMANDS,
    });
  },
  /** Switch the running onboard profile (volatile, no flash write) or Onboard/Host mode. */
  async onboardAction(argsJson: string): Promise<string> {
    const { key, action, value } = JSON.parse(argsJson) as { key: string; action: "useProfile" | "mode" | "stages" | "rename" | "factory" | "enable"; value: any };
    await quiet(key, true);
    if (isMockKey(key)) return JSON.stringify(mockOnboardAction(action, value));
    const candidate = await resolveCandidate(key);
    const toOnboard = action === "useProfile" || action === "factory" || (action === "mode" && value === "Onboard");
    const left = toOnboard ? await takeover.leaveHost(key) : undefined;
    return JSON.stringify(
      await withLogitechClient(candidate.info, `onboard ${action}`, async (client: any) => {
        try {
          if (action === "useProfile") {
            // A stored profile only runs while the mouse is in Onboard mode.
            await client.setOnboardMode("Onboard");
            await client.setCurrentProfile(Number(value));
            if (lastStatus.get(key)) lastStatus.get(key).deviceMode = "Onboard";
            return value;
          }
          if (action === "enable") {
            await client.setProfileEnabled(Number(value.sector), Boolean(value.enabled));
            return value.enabled;
          }
          if (action === "rename") {
            const name = String(value.name ?? "").trim();
            if (!name) throw new Error("A profile name can't be empty.");
            await client.writeActiveProfile({ sector: Number(value.sector), name });
            return name;
          }
          if (action === "factory") {
            const profiles = await client.readOnboardProfiles();
            if (profiles.length === 0) await client.initializeBlankOnboardProfiles();
            else await client.resetAllOnboardProfiles();
            if (lastStatus.get(key)) lastStatus.get(key).deviceMode = "Onboard";
            return "Onboard";
          }
          if (action === "stages") {
            const { sector, ...plan } = value;
            const options: number[] | null = lastStatus.get(key)?.dpiOptions ?? await client.getDpiOptions().catch(() => null);
            if (options?.length) plan.stages = plan.stages.map((stage: any) => ({ ...stage, x: snapDpi(options, stage.x), y: snapDpi(options, stage.y) }));
            const previous = (await client.readOnboardProfiles()).find((profile: any) => profile.sector === Number(sector));
            const activeBefore = await readActiveDpiIndex(client);
            const target = stageAfterEdit(previous?.dpiStages ?? [], previous?.defaultDpiIndex, { stages: value.stages, defaultIndex: Number(plan.defaultIndex) }, activeBefore);
            const running = await runsProfile(client, Number(sector));
            await client.writeActiveProfile({ sector, dpiStages: plan });
            if (!running) return value;
            const expected = target !== null ? plan.stages[target] : null;
            let actual: { x: number; y: number } | null = null;
            const ok = await reloadProfileAndVerify(client, Number(sector), {
              activeDpiIndex: target,
              verify: expected ? async () => {
                const live = await readLiveDpi(client, lastStatus.get(key)?.supportsSeparateDpiAxes);
                actual = { x: live.x, y: live.y };
                return live.x === expected.x && live.y === expected.y;
              } : undefined,
            });
            if (expected && !ok) {
              const confirmed = actual as { x: number; y: number } | null;
              throw new Error(`The mouse kept ${confirmed ? `${confirmed.x}/${confirmed.y}` : "a different"} DPI instead of ${expected.x}/${expected.y} DPI.`);
            }
            const confirmed = actual as { x: number; y: number } | null;
            if (confirmed && lastStatus.get(key)) {
              lastStatus.get(key).dpi = confirmed.x;
              lastStatus.get(key).dpiY = confirmed.y;
            }
            return value;
          }
          const mode = await client.setOnboardMode(value === "Onboard" ? "Onboard" : "Host");
          if (lastStatus.get(key)) lastStatus.get(key).deviceMode = mode;
          return mode;
        } catch (error) {
          // Log sector/mode + HID++ feature versions so field rejections (e.g. #53)
          // are diagnosable from a single user log without a custom build.
          const diag: Record<string, unknown> = {
            action,
            value,
            vid: candidate.info.vendorId.toString(16).padStart(4, "0"),
            pid: candidate.info.productId.toString(16).padStart(4, "0"),
            deviceIndex: client.deviceIndex,
          };
          if (typeof client.getFeature === "function") {
            const f8100 = await client.getFeature(0x8100).catch(() => null);
            const f2201 = await client.getFeature(0x2201).catch(() => null);
            if (f8100) diag.f8100 = { index: f8100.index, version: f8100.version };
            if (f2201) diag.f2201 = { index: f2201.index, version: f2201.version };
          }
          console.warn(`[onboard] ${action} failed: ${error instanceof Error ? error.message : String(error)} diag=${JSON.stringify(diag)}`);
          throw error;
        }
      }).catch(async (error: unknown) => {
        if (left) await takeover.sync(key, left, "Host");
        throw error;
      }),
    );
  },
  /** A game profile, applied in one device session (the Tauri app's own applyGameProfile), plus any extra control and lighting overrides. Resolves to the values that were applied. */
  async applyProfile(argsJson: string): Promise<string> {
    const { key, profile } = JSON.parse(argsJson) as { key: string; profile: any };
    leaving ||= profile.leaving === true;
    await quiet(key, true);
    const candidate = await resolveCandidate(key);
    if (isMockKey(key)) return "{}";
    if (isTartarusV2Info(candidate.info)) {
      const tartarusApplied: Record<string, unknown> = {};
      const tartarusControls: Record<string, unknown> = {};
      const tartarusErrors: string[] = [];
      if (profile.lighting && typeof profile.lighting === "object") {
        try {
          tartarusApplied.lighting = await writeTartarusV2(candidate.info, "lighting", profile.lighting, true);
        } catch (error) {
          const msg = error instanceof Error ? error.message : String(error);
          console.warn(`[tartarus] profile lighting failed: ${msg}`);
          tartarusErrors.push(`Lighting: ${msg}`);
        }
      }
      if (profile.controls && typeof profile.controls === "object") {
        for (const [id, val] of Object.entries(profile.controls)) {
          try {
            await writeTartarusV2(candidate.info, `control:${id}`, val);
            if (typeof val === "string" || typeof val === "number" || typeof val === "boolean") {
              tartarusControls[id] = val;
            }
          } catch (error) {
            tartarusErrors.push(`${id}: ${error instanceof Error ? error.message : String(error)}`);
          }
        }
      }
      if (tartarusErrors.length > 0) throw new Error(tartarusErrors.join("; "));
      return JSON.stringify({
        ...tartarusApplied,
        ...(Object.keys(tartarusControls).length ? { controls: tartarusControls } : {}),
      });
    }
    const applied: Record<string, unknown> = {};
    // Confirmed per-control values (control id -> applied value), returned
    // to Rust under `controls` so it can patch the tile readout from them.
    // On the X11 that replaces the post-apply full read-back scan — a second
    // multi-second round of receiver queries after the write already
    // confirmed — which is what left input dead for seconds after a profile
    // landed. Only scalars are recorded: a setter's object return (a fresh
    // tab layout, a button list) is not a control value the tile can show.
    const appliedControls: Record<string, unknown> = {};
    const recordConfirmed = (id: string, confirmed: unknown, requested: unknown) => {
      const scalar = (v: unknown) => typeof v === "string" || typeof v === "number" || typeof v === "boolean";
      if (scalar(confirmed)) appliedControls[id] = confirmed;
      else if (scalar(requested)) appliedControls[id] = requested;
    };
    const errors: string[] = [];
    // Confirmations must land in the cache entry that is current when each
    // value is confirmed, not the object captured here: a reconnect during
    // the (multi-second) apply replaces lastStatus, and writes to the old
    // object would leave the live cache stale for the next apply.
    const liveStatus = () => {
      let s = lastStatus.get(key) as Record<string, unknown> | undefined;
      if (!s) {
        s = {};
        lastStatus.set(key, s);
      }
      return s;
    };
    let status = liveStatus();
    const confirmInto = (target: Record<string, unknown>, patch: Record<string, unknown>) => {
      const live = liveStatus();
      Object.assign(live, patch);
      if (live !== target) Object.assign(target, patch);
      // A DPI write (setDpi) updates the ACTIVE stage, so sync both stage
      // caches before descriptors are collected below - otherwise the
      // unchanged filter reads a stale stage value and can drop a required
      // perf.stage.x.N override.
      if (patch.dpi !== undefined) {
        for (const s of [live, target]) {
          const stages = (s as any).dpiStages;
          const active = typeof (s as any).activeDpiStage === "number" ? (s as any).activeDpiStage : 0;
          if (Array.isArray(stages) && active >= 0 && active < stages.length) {
            stages[active] = patch.dpi;
          }
        }
      }
    };
    const options = status.dpiOptions as number[] | undefined;
    if (options?.length && typeof profile.dpi === "number") {
      profile.dpi = snapDpi(options, profile.dpi);
      if (typeof profile.dpiY === "number") profile.dpiY = snapDpi(options, profile.dpiY);
    }
    if (options?.length) {
      for (const [id, value] of Object.entries(profile.controls ?? {})) {
        if (typeof value === "number" && /^perf\.(stage|cpi)\.[xy]\.\d+$/.test(id)) profile.controls[id] = snapDpi(options, value);
      }
    }
    if (profile.hostMode && candidate.info.vendorId === 0x046d) {
      await withLogitechClient(candidate.info, "setOnboardMode", (client: any) => client.setOnboardMode("Host"));
      liveStatus().deviceMode = "Host";
    }
    const homeMode = takeHomeMode(profile.controls);
    const skipped: string[] = [];
    if (profile.stayOnboard) {
      for (const field of ["dpi", "dpiY", "pollingRateHz", "liftOffDistance"]) {
        if (profile[field] === undefined) continue;
        delete profile[field];
        if (field !== "dpiY") errors.push(`${field}: the profile the mouse is running could not be read`);
      }
    }
    try {
      await applyGameProfile(candidate.info, profile, (patch) => {
        Object.assign(applied, patch);
        confirmInto(status, patch as Record<string, unknown>);
      }, status);
    } catch (error) {
      errors.push(error instanceof Error ? error.message : String(error));
    }
    if (applied.dpi !== undefined && typeof profile.dpiY === "number") applied.dpiY = profile.dpiY;
    if (profile.controls && typeof profile.controls === "object") {
      // A profile apply (or the restore on focus loss) replays every saved
      // control. Rewriting a value the device already holds costs a full
      // config round trip - on the X11 receiver that is a live read plus a
      // gap-spaced confirmed write per field, several per transition, which
      // stalls input visibly. Skip controls whose target already matches
      // the value the tab descriptors report; batch what remains on a
      // confirmed X11 into one DPI-report write. DPI-stage and processing
      // controls are the ones that pile up here, so those are the ones
      // compared and batched; everything else writes as before.
      const currents = new Map<string, unknown>();
      try {
        const tabs = describeControls(candidate.brands[0] ?? "", status, lastCaps.get(key), razerSessionScope(candidate.info.key, candidate.info.connectionToken));
        for (const section of [...(tabs.performance ?? []), ...(tabs.advanced ?? [])]) {
          for (const control of section.controls ?? []) {
            // Record the control's step so the unchanged check below can use
            // a tolerance derived from its own precision (see `same`).
            currents.set(control.id, { current: control.current, step: (control as any).step });
          }
        }
      } catch { /* descriptors unavailable - write everything, as before */ }
      // Unchanged means equal at the control's own precision: a step-sized
      // tolerance for stepped controls, exact equality otherwise. A flat
      // 0.5 would swallow real changes on fine controls (actuation points
      // step 0.01 mm, lift-off 0.1 mm, curve gains 0.01).
      const same = (meta: { current: unknown; step?: unknown } | undefined, b: unknown) => {
        if (!meta) return false;
        const a = meta.current;
        if (typeof a === "number" && typeof b === "number") {
          const step = typeof meta.step === "number" && meta.step > 0 ? meta.step : 0;
          return step > 0 ? Math.abs(a - b) < step / 2 : a === b;
        }
        return a === b;
      };
      // Only replay controls the skip can prove: a DPI-report control is in
      // the batched set below; anything else is skipped only when
      // writeControl maintains its status field (see maintainedStatusField).
      // An unmaintained cache would suppress a required restore when it has
      // gone stale since the last connect.
      const pending = Object.entries(profile.controls as Record<string, unknown>)
        .filter(([id, value]) => !(currents.has(id) && same(currents.get(id) as { current: unknown; step?: unknown }, value)
          && (batchableControl(id) || maintainedStatusField(id) !== undefined)));
      // Controls just skipped were proven already at their target value:
      // record the descriptor's current value as confirmed too. Without
      // this, any already-matching control (e.g. an unchanged active
      // stage) defeats the caller's all-recorded check and forces the
      // post-apply read-back scan this return exists to replace.
      const pendingIds = new Set(pending.map(([id]) => id));
      for (const [id, value] of Object.entries(profile.controls as Record<string, unknown>)) {
        if (pendingIds.has(id)) continue;
        const meta = currents.get(id) as { current: unknown } | undefined;
        if (meta) recordConfirmed(id, meta.current, value);
      }
      const edits: X11DpiEdits = {};
      const preStageRest: [string, unknown][] = [];
      const rest: [string, unknown][] = [];
      for (const [id, value] of pending) {
        const stageX = /^perf\.stage\.x\.(\d+)$/.exec(id);
        if (stageX) { (edits.stageValues ??= {})[Number(stageX[1])] = Number(value); }
        else if (id === "perf.dpiStage") edits.activeStage = Number(value);
        else if (id === "perf.angleSnapping") edits.angleSnap = Boolean(value);
        else if (id === "perf.rippleControl") edits.rippleControl = Boolean(value);
        else if (id === "perf.motionSync") edits.motionSync = Boolean(value);
        else if (id === "perf.stageCount") preStageRest.push([id, value]);
        else rest.push([id, value]);
      }
      // Apply stage-count changes before dependent stage edits so newly enabled
      // stage indices are accepted by setDpiStageValue.
      for (const [id, value] of preStageRest) {
        try {
          recordConfirmed(id, await writeControl(candidate.info, status, id, value), value);
        } catch (error) {
          errors.push(`${id}: ${error instanceof Error ? error.message : String(error)}`);
        }
      }
      const batched = edits.stageValues || edits.activeStage !== undefined
        || edits.angleSnap !== undefined || edits.rippleControl !== undefined || edits.motionSync !== undefined;
      if (batched) {
        try {
          const done = await applyX11DpiEdits(candidate.info, edits);
          if (done) {
            const live = liveStatus() ?? status;
            if (done.stageValues && Array.isArray(live.dpiStages)) {
              for (const [index, dpi] of Object.entries(done.stageValues)) live.dpiStages[Number(index)] = dpi;
            }
            if (done.activeStage !== undefined) {
              live.activeDpiStage = done.activeStage;
              delete live.dpi;
              delete live.dpiY;
            }
            if (done.angleSnap !== undefined) live.angleSnapping = done.angleSnap;
            if (done.rippleControl !== undefined) live.rippleControl = done.rippleControl;
            if (done.motionSync !== undefined) live.motionSync = done.motionSync;
            if (done.stageValues) {
              for (const [index, dpi] of Object.entries(done.stageValues)) appliedControls[`perf.stage.x.${index}`] = dpi;
            }
            if (done.activeStage !== undefined) appliedControls["perf.dpiStage"] = done.activeStage;
            if (done.angleSnap !== undefined) appliedControls["perf.angleSnapping"] = done.angleSnap;
            if (done.rippleControl !== undefined) appliedControls["perf.rippleControl"] = done.rippleControl;
            if (done.motionSync !== undefined) appliedControls["perf.motionSync"] = done.motionSync;
            // Keep the working copy in step for the writes below.
            if (live !== status) {
              if (Array.isArray(live.dpiStages)) status.dpiStages = live.dpiStages;
              for (const f of ["activeDpiStage", "angleSnapping", "rippleControl", "motionSync"] as const) {
                if (live[f] !== undefined) status[f] = live[f];
              }
            }
          } else {
            // Not a confirmed X11: replay the batchable controls one by one.
            for (const [id, value] of pending) {
              if (preStageRest.some(([pId]) => pId === id) || rest.some(([restId]) => restId === id)) continue;
              try {
                recordConfirmed(id, await writeControl(candidate.info, status, id, value), value);
                // writeControl does not maintain these status fields (the
                // generic setters patch the driver's own lastStatus, not
                // this object), so patch the confirmed value here -
                // otherwise the descriptor cache keeps the stale one and a
                // later profile can skip a needed restore on it.
                const live = liveStatus();
                if (id === "perf.motionSync") { live.motionSync = Boolean(value); status.motionSync = Boolean(value); }
                else if (id === "perf.angleSnapping") { live.angleSnapping = Boolean(value); status.angleSnapping = Boolean(value); }
                else if (id === "perf.rippleControl") { live.rippleControl = Boolean(value); status.rippleControl = Boolean(value); }
                else if (id === "perf.dpiStage") {
                  live.activeDpiStage = Number(value);
                  status.activeDpiStage = Number(value);
                  delete live.dpi;
                  delete live.dpiY;
                  delete status.dpi;
                  delete status.dpiY;
                }
              }
              catch (error) { errors.push(`${id}: ${error instanceof Error ? error.message : String(error)}`); }
            }
          }
        } catch (error) {
          errors.push(`DPI settings: ${error instanceof Error ? error.message : String(error)}`);
        }
      }
      let stored = rest.filter(([id]) => isStoredButton(id) || isStoredSetting(id));
      if ((status.supportedLiftOffDistances as unknown[] | undefined)?.length === 0 && stored.some(([, value]: [string, any]) => value?.lod !== undefined)) {
        stored = withoutLiftOff(stored);
        (profile.stayOnboard ? skipped : errors).push("This mouse has no lift-off distance setting.");
      }
      if (stored.length > 0) {
        const done = await withLogitechClient(candidate.info, "set buttons", async (client: any) => {
          if (leaving && !profile.leaving) throw new Error("OpenMouse is closing.");
          return writeStoredProfile(client, stored, profile.unit);
        })
          .catch((error: unknown) => ({ failed: new Map(stored.map(([id]) => [id, error instanceof Error ? error.message : String(error)])), skipped: new Map<string, string>(), applied: {} }));
        for (const [id, value] of stored) {
          if (done.failed.has(id)) errors.push(`${id}: ${done.failed.get(id)}`);
          else if (!done.skipped.has(id)) recordConfirmed(id, true, value);
        }
        const took = (patch: Record<string, unknown>) => {
          Object.assign(applied, patch);
          confirmInto(status, patch);
        };
        took(done.applied as Record<string, unknown>);
        if (done.skipped.size && !profile.stayOnboard) {
          console.warn(`[profiles] set live instead of stored: ${[...done.skipped.values()].join("; ")}`);
          const live: any = liveSettings(stored);
          if (options?.length && live.dpi !== undefined) Object.assign(live, { dpi: snapDpi(options, live.dpi), dpiY: snapDpi(options, live.dpiY) });
          await applyGameProfile(candidate.info, live, took, status).catch((error: unknown) => { errors.push(error instanceof Error ? error.message : String(error)); });
          if (applied.dpi !== undefined && live.dpiY !== undefined) applied.dpiY = live.dpiY;
        } else {
          skipped.push(...done.skipped.values());
        }
      }
      for (const [id, value] of rest) {
        if (isStoredButton(id) || isStoredSetting(id)) continue;
        try {
          recordConfirmed(id, await writeControl(candidate.info, status, id, value), value);
        } catch (error) {
          errors.push(`${id}: ${error instanceof Error ? error.message : String(error)}`);
        }
      }
    }
    const lightingNeedsHost = Boolean(profile.stayOnboard && profile.lighting) && candidate.info.vendorId === 0x046d
      && await withLogitechClient(candidate.info, "lighting", async (client: any) => Boolean((await client.getFeature(0x8071)).index)).catch(() => true);
    if (lightingNeedsHost) {
      console.warn("[profiles] the lighting stays as it is: changing it would switch off the buttons");
      applied.lightingKept = true;
    } else if (profile.lighting && typeof profile.lighting === "object") {
      try {
        await writeLighting(candidate.info, liveStatus() ?? status, profileLighting(candidate.info, profile.lighting));
      } catch (error) {
        errors.push(`Lighting: ${error instanceof Error ? error.message : String(error)}`);
      }
    }
    if (homeMode && candidate.info.vendorId === 0x046d) {
      try {
        await withLogitechClient(candidate.info, "setOnboardMode", async (client: any) => {
          await sameMouse(client, profile.unit);
          if (!(await runsOnboard(client)).onboard) await client.setOnboardMode("Onboard");
        });
        liveStatus().deviceMode = "Onboard";
      } catch (error) {
        errors.push(`Onboard mode: ${error instanceof Error ? error.message : String(error)}`);
      }
    }
    if (errors.length > 0) throw new Error(errors.join("; "));
    return JSON.stringify({ ...applied, ...(Object.keys(appliedControls).length && { controls: appliedControls }), ...(skipped.length && { skipped }) });
  },
  /**
   * One live setting. Logitech goes through its receiver-aware module, every
   * other brand through the generic one - the same split DevicePerformanceTab
   * makes. Resolves to the value the device actually applied.
   */
  async write(argsJson: string): Promise<string> {
    const { key, action } = JSON.parse(argsJson) as { key: string; action: string };
    const status = lastStatus.get(key);
    const before = status && { dpi: status.dpi, dpiY: status.dpiY };
    try {
      return await (globalThis as any).__api.writeOnce(argsJson);
    } catch (error) {
      if (action === "dpi" && before) Object.assign(status, before);
      throw error;
    }
  },
  async writeOnce(argsJson: string): Promise<string> {
    let { key, brand, action, value } = JSON.parse(argsJson) as {
      key: string;
      brand: string;
      action: string;
      value: any;
    };
    const candidate = await resolveCandidate(key);
    await quiet(key, true);
    if ((candidate as any).kind === "keyboard") {
      if (key === "mock:mchose") return JSON.stringify(mockMchoseWrite(action, value));
      return JSON.stringify(isMockKey(key) ? value : await writeKeyboard(candidate.info, action, value));
    }
    const w = brand === "Logitech" ? logitechWrite : genericWrite;
    const info = candidate.info;
    if (isMockKey(key) && !action.startsWith("control:")) return JSON.stringify(value);
    // Buttons / Advanced tab controls ("control:<id>") and the Lighting tab.
    if (action.startsWith("control:")) {
      const status = lastStatus.get(key) ?? {};
      const id = action.slice("control:".length);
      await writeControl(info, status, id, value);
      // writeControl maintains `status` for only a few controls (see
      // maintainedStatusField); patch the rest here from the confirmed
      // write so a later profile apply's unchanged check reads the value
      // the device actually holds, not the one from connect time. Stage
      // values are already patched by writeStage into dpiStages.
      const field = maintainedStatusField(id);
      if (field && field !== "dpiStages") {
        status[field] = field === "activeDpiStage" || field === "angleTuning"
          ? Number(value)
          : Boolean(value);
      }
      // A few controls decide which others are shown (a Starlight X switch in
      // TMR mode gains its analog settings, a magnetic button's rapid trigger its
      // sensitivity); their write returns the new layout.
      if (id.startsWith("slx.mode") || id === "slx.link" || id === "hits.link" || id === "perf.stageCount" || id.startsWith("logi.remap.") || id.startsWith("mag.") || id.startsWith("x.nape.") || id.startsWith("x.xm.") || id.startsWith("x.fmp.name.") || id === "x.lg.name" || id === "x.lg.restoreButtons" || id.startsWith("x.lg.persist.") || id.startsWith("x.rzbtn.") || id.startsWith("razer.hypershift.") || id.startsWith("razer.hskey.") || id.endsWith(".curve") || id.endsWith("/mode")) return JSON.stringify({ tabs: describeControls(brand, status, lastCaps.get(key), razerSessionScope(info.key, info.connectionToken)) });
      return JSON.stringify(value);
    }
    if (action === "lighting") {
      return JSON.stringify(await writeLighting(info, lastStatus.get(key) ?? {}, value));
    }
    const onboard = lastStatus.get(key);
    const options: number[] | undefined = onboard?.dpiOptions;
    if (action === "dpi" && options?.length) {
      const snap = (v: number, from: unknown) => snapDpi(options, v, typeof from === "number" ? from : undefined);
      value = typeof value === "number" ? snap(value, onboard.dpi) : { ...value, x: snap(value.x, onboard.dpi), y: snap(value.y, onboard.dpiY ?? onboard.dpi) };
      onboard.dpi = typeof value === "number" ? value : value.x;
      if (typeof value !== "number") onboard.dpiY = value.y;
    }
    // Manual writes (below) confirm their result but nothing wrote it into
    // lastStatus, so a later profile apply compared against connect-time
    // values and could skip a needed setter (game-profiles.ts). Patch the
    // confirmed fields here, on both the Logitech-onboard return and the
    // generic switch below. DPI clears dpiY: setDpi confirms only X.
    const patchManual = (applied: unknown) => {
      const s = lastStatus.get(key);
      if (!s) return;
      if (action === "dpi") {
        const x = typeof applied === "number" ? applied : Number((applied as any)?.x ?? applied);
        s.dpi = x;
        // setDpi updates the ACTIVE stage (protocol 0.83 behavior), so keep
        // the stage cache in step or a later perf.stage.x.N apply could be
        // filtered out as unchanged.
        const active = typeof s.activeDpiStage === "number" ? s.activeDpiStage : 0;
        if (Array.isArray(s.dpiStages) && active >= 0 && active < s.dpiStages.length) {
          s.dpiStages[active] = x;
        }
        // The Logitech-onboard path confirms {x, y}; retain its Y (it is the
        // snap hint for the next Y adjustment). The generic path confirms
        // only X, so clear there.
        const y = applied != null && typeof applied === "object" ? Number((applied as any).y) : NaN;
        s.dpiY = Number.isFinite(y) ? y : undefined;
      } else if (action === "pollingRate") {
        s.pollingRateHz = Number(applied);
      } else if (action === "liftOff") {
        s.liftOffDistance = applied;
      } else if (action === "surface") {
        s.gamingSurfaceMode = applied;
      }
    };
    if (brand === "Logitech" && (action === "dpi" || action === "pollingRate" || action === "liftOff") && onboard?.deviceMode === "Onboard" && onboard?.onboardProfileFormat?.writable) {
      const applied = await withLogitechClient(info, `profile ${action}`, async (client: any) => {
        if ((await readProfileMode(client).catch(() => "Unknown")) === "Host") {
          onboard.deviceMode = "Host";
          return undefined;
        }
        const profiles = await client.readOnboardProfiles();
        const profile = profiles.find((p: any) => p.isCurrent);
        if (!profile && profiles.length) throw new Error("Couldn't find the profile the mouse is running.");
        if (!profile) return undefined;
        const activeIndex = await readActiveDpiIndex(client);
        if (action === "liftOff") {
          const formatId = onboard.onboardProfileFormat?.id ?? null;
          const lod = (capabilitiesForFormat(formatId).lodEncoding as Record<string, number>)[String(value)];
          if (!lod || !profile.dpiStages.some((stage: any) => stage.lod > 0)) {
            throw new Error("This profile doesn't store a lift-off distance. Switch the mouse to host mode to change it.");
          }
          const stages = profile.dpiStages.map((stage: any) => ({ ...stage, lod }));
          const defaultIndex = Math.min(profile.defaultDpiIndex ?? 0, stages.length - 1);
          await client.writeActiveProfile({ sector: profile.sector, dpiStages: { stages, defaultIndex } });
          await reloadProfileAndVerify(client, profile.sector, { activeDpiIndex: activeIndex !== null && activeIndex < stages.length ? activeIndex : null });
          profile.dpiStages = stages;
          return value;
        }
        if (action === "pollingRate") {
          const wired = onboard.connectionType === "Wired";
          await client.writeActiveProfile({ sector: profile.sector, [wired ? "reportRateWiredHz" : "reportRateWirelessHz"]: value });
          await reloadProfileAndVerify(client, profile.sector, { activeDpiIndex: activeIndex !== null && activeIndex < profile.dpiStages.length ? activeIndex : null });
          return value;
        }
        const requestedX = Math.round(typeof value === "number" ? value : value.x);
        const requestedY = Math.round(typeof value === "number" ? value : value.y);
        const stages = profile.dpiStages;
        if (!Array.isArray(stages) || stages.length === 0) throw new Error("This profile has no DPI stages.");
        const separateAxes = lastStatus.get(key)?.supportsSeparateDpiAxes;
        const liveBefore = await readLiveDpi(client, separateAxes);
        const targets = dpiStageIndicesToEdit(stages, activeIndex, liveBefore, profile.defaultDpiIndex);
        const nextStages = stages.map((stage: any, index: number) => targets.includes(index)
          ? { ...stage, x: requestedX, y: requestedY }
          : stage);
        const defaultIndex = Math.min(Math.max(profile.defaultDpiIndex ?? 0, 0), nextStages.length - 1);
        await client.writeActiveProfile({ sector: profile.sector, dpiStages: { stages: nextStages, defaultIndex } });
        let actual: { x: number; y: number } | null = null;
        const requireY = typeof value !== "number";
        const reloadIndex = targets.length === 1 ? targets[0] : null;
        const ok = await reloadProfileAndVerify(client, profile.sector, {
          activeDpiIndex: reloadIndex,
          verify: async () => {
            const live = await readLiveDpi(client, separateAxes);
            actual = { x: live.x, y: live.y };
            return live.x === requestedX && (!requireY || live.y === requestedY);
          },
        });
        const confirmed = actual as { x: number; y: number } | null;
        if (!ok) {
          throw new Error(`The mouse kept ${confirmed ? `${confirmed.x}/${confirmed.y}` : "a different"} DPI instead of ${requestedX}/${requestedY} DPI.`);
        }
        profile.dpiStages = nextStages;
        return { x: confirmed?.x ?? requestedX, y: confirmed?.y ?? requestedY, stageIndices: targets };
      });
      if (applied !== undefined) {
        patchManual(applied);
        return JSON.stringify(applied);
      }
    }
    switch (action) {
      case "dpi": {
        const has = (method: string) => (lastStatus.get(key)?.methods ?? []).includes(method);
        // Incott keeps the axes apart only through its own setter.
        if (typeof value !== "number" && has("setAxisDpi")) {
          await genericCall(info, "setAxisDpi", Math.round(value.x), Math.round(value.y));
          patchManual(Math.round(value.x));
          return JSON.stringify(Math.round(value.x));
        }
        // The Instant A825 has no ordinary DPI setter.
        if (has("setLiveDpi") && !has("setDpi")) {
          const dpi = Math.round(typeof value === "number" ? value : value.x);
          await genericCall(info, "setLiveDpi", dpi);
          patchManual(dpi);
          return JSON.stringify(dpi);
        }
        // A number moves both axes; {x, y} sets them apart (mice that report
        // separate axes, with X and Y unlinked).
        const dpi = typeof value === "number"
          ? await w.setDpi(info, Math.round(value))
          : await w.setDpi(info, Math.round(value.x), Math.round(value.y));
        patchManual(dpi);
        return JSON.stringify(dpi);
      }
      case "pollingRate": {
        const applied = await w.setPollingRate(info, value);
        patchManual(applied);
        return JSON.stringify(applied);
      }
      case "liftOff": {
        const applied = await w.setLiftOffDistance(info, value);
        patchManual(applied);
        return JSON.stringify(applied);
      }
      case "surface": {
        const applied = await w.setGamingSurfaceMode(info, value);
        patchManual(applied);
        return JSON.stringify(applied);
      }
      default:
        throw new Error(`Unknown action ${action}`);
    }
  },
};
