// Native HID driver for Razer Tartarus V2 (1532:022b).
// Protocol: 90-byte Razer HID feature reports on report ID 0, transaction ID 0x1F.
// Verified directly on hardware: firmware 0x00/0x81, serial 0x00/0x82,
// extended matrix brightness 0x0F/0x84 & 0x0F/0x04, extended matrix effects
// 0x0F/0x02, and side profile indicator LEDs 0x03/0x80 & 0x03/0x00 (0x0C/0x0D/0x0E).

import { TauriHidDevice, type HidInterfaceInfo } from "./native-hid/tauri-hid-device";
import { withHidOpenLock } from "./native-hid/hid-open-lock";
import {
  RAZER_VENDOR_ID,
  TARTARUS_CONTROL_PREFIX,
  TARTARUS_V2_PID,
  REPORT_ID,
  REPORT_LEN,
  TX_ID,
  brightnessByteToPct,
  brightnessPctToByte,
  decodeTartarusResponse,
  encodeTartarusRequest,
  isTartarusControl,
  isTartarusControlInterface,
  isTartarusV2Info,
  parseHexRgb,
} from "./razer-tartarus-protocol";

export {
  RAZER_VENDOR_ID,
  TARTARUS_V2_PID,
  brightnessByteToPct,
  brightnessPctToByte,
  decodeTartarusResponse,
  encodeTartarusRequest,
  isTartarusControl,
  isTartarusControlInterface,
  isTartarusV2Info,
  parseHexRgb,
};

const VARSTORE = 0x01;
const BACKLIGHT_LED = 0x05;
const LED_PROFILE_RED = 0x0c;
const LED_PROFILE_GREEN = 0x0d;
const LED_PROFILE_BLUE = 0x0e;
const RESPONSE_TIMEOUT_MS = 600;

export interface TartarusLightingState {
  mode: string;
  color: string;
  color2: string;
  speed: number;
  brightness: number; // 0..100
}

const TARTARUS_MODES = [
  "Off",
  "Static",
  "Breathing",
  "Dual Breathing",
  "Random Breathing",
  "Spectrum",
  "Wave Right",
  "Wave Left",
  "Reactive",
  "Starlight",
];
const TARTARUS_COLOR_MODES = ["Static", "Breathing", "Dual Breathing", "Reactive", "Starlight"];
const TARTARUS_DUAL_COLOR_MODES = ["Dual Breathing", "Starlight"];
const TARTARUS_SPEED_MODES = ["Reactive", "Starlight"];

// Remember the last lighting & side-LED state written in this session (Razer matrix effects are write-only).
const rememberedLighting = new Map<string, TartarusLightingState>();
const brightnessUnconfirmed = new Set<string>();
const rememberedLeds = new Map<string, { red: boolean | null; green: boolean | null; blue: boolean | null }>();

function defaultLighting(brightnessPct: number): TartarusLightingState {
  return {
    mode: "Static",
    color: "#0088ff",
    color2: "#00ff88",
    speed: 2,
    brightness: brightnessPct,
  };
}

export function buildTartarusLightingSpec(state: TartarusLightingState) {
  return {
    modes: TARTARUS_MODES,
    mode: state.mode,
    // Always keep color/color2/speed populated so switching from a non-color
    // mode (e.g. Spectrum) to Static/Breathing inside a Game Profile never
    // starts with a null color. The UI gates picker visibility on colorModes.
    color: state.color,
    color2: state.color2,
    colorModes: TARTARUS_COLOR_MODES,
    dualColorModes: TARTARUS_DUAL_COLOR_MODES,
    reactiveModes: TARTARUS_SPEED_MODES,
    speeds: [1, 2, 3],
    speed: state.speed,
    brightness: state.brightness,
    brightnessLevels: [],
    brightnessModes: [],
    writeOnly: false,
  };
}

export function encodeTartarusLightingEffect(state: TartarusLightingState): { dataSize: number; args: number[] } {
  const [r1, g1, b1] = parseHexRgb(state.color, [0, 136, 255]);
  const [r2, g2, b2] = parseHexRgb(state.color2, [0, 255, 136]);
  // Razer Reactive/Starlight speed: 1=fast, 2=medium, 3=slow (UI speed 1=slow..3=fast)
  const razerSpeed = state.speed === 3 ? 1 : state.speed === 1 ? 3 : 2;
  switch (state.mode) {
    case "Off":
      return { dataSize: 6, args: [VARSTORE, BACKLIGHT_LED, 0x00, 0x00, 0x00, 0x00] };
    case "Static":
      return { dataSize: 9, args: [VARSTORE, BACKLIGHT_LED, 0x01, 0x00, 0x00, 0x01, r1, g1, b1] };
    case "Breathing":
      return { dataSize: 9, args: [VARSTORE, BACKLIGHT_LED, 0x02, 0x01, 0x00, 0x01, r1, g1, b1] };
    case "Dual Breathing":
      return { dataSize: 12, args: [VARSTORE, BACKLIGHT_LED, 0x02, 0x02, 0x00, 0x02, r1, g1, b1, r2, g2, b2] };
    case "Random Breathing":
      return { dataSize: 6, args: [VARSTORE, BACKLIGHT_LED, 0x02, 0x00, 0x00, 0x00] };
    case "Spectrum":
      return { dataSize: 6, args: [VARSTORE, BACKLIGHT_LED, 0x03, 0x00, 0x00, 0x00] };
    case "Wave Right":
      return { dataSize: 6, args: [VARSTORE, BACKLIGHT_LED, 0x04, 0x01, 0x28, 0x00] };
    case "Wave Left":
      return { dataSize: 6, args: [VARSTORE, BACKLIGHT_LED, 0x04, 0x02, 0x28, 0x00] };
    case "Reactive":
      return { dataSize: 9, args: [VARSTORE, BACKLIGHT_LED, 0x05, 0x00, razerSpeed, 0x01, r1, g1, b1] };
    case "Starlight":
      return { dataSize: 12, args: [VARSTORE, BACKLIGHT_LED, 0x07, 0x00, razerSpeed, 0x02, r1, g1, b1, r2, g2, b2] };
    default:
      return { dataSize: 6, args: [VARSTORE, BACKLIGHT_LED, 0x03, 0x00, 0x00, 0x00] };
  }
}

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function transactOnce(
  device: TauriHidDevice,
  commandClass: number,
  commandId: number,
  dataSize: number,
  args: number[] = [],
): Promise<Uint8Array> {
  const req = encodeTartarusRequest(commandClass, commandId, dataSize, args);
  await device.sendFeatureReport(REPORT_ID, req);
  // Give the Tartarus V2 MCU time to overwrite the previous response before
  // polling, otherwise receiveFeatureReport can return the previous command's
  // stale 0x02 status frame.
  await delay(20);
  const deadline = Date.now() + RESPONSE_TIMEOUT_MS;
  let lastError: Error | null = null;
  while (Date.now() < deadline) {
    try {
      const reply = await device.receiveFeatureReport(REPORT_ID);
      const parsed = decodeTartarusResponse(new Uint8Array(reply.buffer, reply.byteOffset, reply.byteLength));
      if (!parsed) throw new Error("Malformed Razer Tartarus V2 reply.");
      if (parsed.commandClass !== (commandClass & 0xff) || parsed.commandId !== (commandId & 0xff)) {
        // Stale frame from an earlier command (or razerkbd); keep waiting.
        await delay(16);
        continue;
      }
      if (parsed.status === 0x02) return parsed.args;
      if (parsed.status === 0x01 || parsed.status === 0x00) {
        await delay(16);
        continue; // busy / still processing
      }
      if (parsed.status === 0x05) throw new Error("Unsupported Tartarus V2 command.");
      throw new Error(`Tartarus V2 rejected command 0x${commandClass.toString(16)}/0x${commandId.toString(16)} (status 0x${parsed.status.toString(16)}).`);
    } catch (err) {
      lastError = err instanceof Error ? err : new Error(String(err));
      if (lastError.message.includes("Unsupported") || lastError.message.includes("rejected")) throw lastError;
      await delay(16);
    }
  }
  throw lastError ?? new Error(`Razer Tartarus V2 did not answer command 0x${commandClass.toString(16)}/0x${commandId.toString(16)}.`);
}

async function transact(
  device: TauriHidDevice,
  commandClass: number,
  commandId: number,
  dataSize: number,
  args: number[] = [],
): Promise<Uint8Array> {
  try {
    return await transactOnce(device, commandClass, commandId, dataSize, args);
  } catch (firstErr) {
    const msg = firstErr instanceof Error ? firstErr.message : String(firstErr);
    if (msg.includes("Unsupported")) throw firstErr;
    console.warn(`[tartarus] retrying 0x${commandClass.toString(16)}/0x${commandId.toString(16)} after error: ${msg}`);
    await delay(30);
    return await transactOnce(device, commandClass, commandId, dataSize, args);
  }
}

async function withTartarus<T>(info: HidInterfaceInfo, work: (device: TauriHidDevice) => Promise<T>): Promise<T> {
  return withHidOpenLock(info.key, async () => {
    const device = new TauriHidDevice(info, { usagePage: 0x0001, usage: 0x0002 });
    await device.open();
    try {
      return await work(device);
    } finally {
      await device.close().catch(() => undefined);
    }
  });
}

async function readLedState(device: TauriHidDevice, ledId: number): Promise<boolean> {
  const args = await transact(device, 0x03, 0x80, 0x03, [VARSTORE, ledId, 0x00]);
  return args[2] === 1;
}

async function writeLedState(device: TauriHidDevice, ledId: number, on: boolean): Promise<void> {
  await transact(device, 0x03, 0x00, 0x03, [VARSTORE, ledId, on ? 1 : 0]);
}

function buildAdvancedSections(
  firmware: string | null,
  serial: string | null,
  leds: { red: boolean | null; green: boolean | null; blue: boolean | null },
) {
  const infoControls: any[] = [
    { id: "kb.info.model", label: "Model", kind: "info", current: "Razer Tartarus V2 (20-Key Keypad)" },
    { id: "kb.info.pid", label: "Product ID", kind: "info", current: "0x022B" },
  ];
  if (firmware) infoControls.push({ id: "kb.info.fw", label: "Firmware", kind: "info", current: firmware });
  if (serial) infoControls.push({ id: "kb.info.sn", label: "Serial number", kind: "info", current: serial });

  return [
    {
      title: "Side Profile LEDs",
      controls: [
        {
          id: `${TARTARUS_CONTROL_PREFIX}led.red`,
          label: "Profile LED · Red",
          kind: "toggle",
          current: leds.red,
          description: "Controls the physical red side indicator LED on the Tartarus V2.",
        },
        {
          id: `${TARTARUS_CONTROL_PREFIX}led.green`,
          label: "Profile LED · Green",
          kind: "toggle",
          current: leds.green,
          description: "Controls the physical green side indicator LED on the Tartarus V2.",
        },
        {
          id: `${TARTARUS_CONTROL_PREFIX}led.blue`,
          label: "Profile LED · Blue",
          kind: "toggle",
          current: leds.blue,
          description: "Controls the physical blue side indicator LED on the Tartarus V2.",
        },
      ],
    },
    {
      title: "Keypad",
      controls: infoControls,
    },
  ];
}

export async function connectTartarusV2(info: HidInterfaceInfo) {
  return withTartarus(info, async (device) => {
    const fwArgs = await transact(device, 0x00, 0x81, 0x02).catch(() => null);
    const firmware = fwArgs ? `v${fwArgs[0]}.${fwArgs[1]}` : null;

    const snArgs = await transact(device, 0x00, 0x82, 0x16).catch(() => null);
    let serial: string | null = null;
    if (snArgs) {
      let text = "";
      for (let i = 0; i < 22 && snArgs[i] !== 0; i++) {
        if (snArgs[i] >= 0x20 && snArgs[i] <= 0x7e) text += String.fromCharCode(snArgs[i]);
      }
      if (text.length > 0) serial = text;
    }

    const brArgs = await transact(device, 0x0f, 0x84, 0x03, [VARSTORE, BACKLIGHT_LED, 0x00]).catch(() => null);
    const brightnessPct = brArgs ? brightnessByteToPct(brArgs[2]) : 75;

    const prevLeds = rememberedLeds.get(info.key) ?? { red: null, green: null, blue: null };
    const red = await readLedState(device, LED_PROFILE_RED).catch(() => prevLeds.red);
    const green = await readLedState(device, LED_PROFILE_GREEN).catch(() => prevLeds.green);
    const blue = await readLedState(device, LED_PROFILE_BLUE).catch(() => prevLeds.blue);
    rememberedLeds.set(info.key, { red, green, blue });

    const prev = rememberedLighting.get(info.key) ?? defaultLighting(brightnessPct);
    const lightingState: TartarusLightingState = { ...prev, brightness: brightnessPct };
    rememberedLighting.set(info.key, lightingState);

    const lightingSpec = buildTartarusLightingSpec(lightingState);
    const advanced = buildAdvancedSections(firmware, serial, { red, green, blue });

    return {
      key: info.key,
      brand: "Razer",
      driver: "Razer Tartarus V2",
      displayBrand: "Razer",
      status: {
        name: "Razer Tartarus V2",
        brand: "Razer",
        connectionType: "Wired",
        connectionDetail: "USB",
        firmware: firmware ? [firmware] : [],
        firmwareVersion: firmware,
        serial,
        lighting: lightingSpec,
        keyboardFeatures: { actuation: false, remap: false, lighting: false },
        ui: { settingsReady: true },
      },
      controls: null,
      tabs: {
        performance: [],
        buttons: [],
        advanced,
        lighting: lightingSpec,
        macros: null,
      },
    };
  });
}

export async function writeTartarusV2(
  info: HidInterfaceInfo,
  action: string,
  value: any,
  forceBrightness = false,
): Promise<unknown> {
  if (action === "lighting") {
    return withTartarus(info, async (device) => {
      const prev = rememberedLighting.get(info.key) ?? defaultLighting(75);
      const next: TartarusLightingState = {
        mode: typeof value?.mode === "string" && TARTARUS_MODES.includes(value.mode) ? value.mode : prev.mode,
        color: typeof value?.color === "string" && value.color ? value.color : prev.color,
        color2: typeof value?.color2 === "string" && value.color2 ? value.color2 : prev.color2,
        speed: typeof value?.speed === "number" ? Math.max(1, Math.min(3, Math.round(value.speed))) : prev.speed,
        brightness: typeof value?.brightness === "number" ? Math.max(0, Math.min(100, Math.round(value.brightness))) : prev.brightness,
      };
      const eff = encodeTartarusLightingEffect(next);
      await transact(device, 0x0f, 0x02, eff.dataSize, eff.args);
      const needBrightness =
        next.mode !== "Off"
        && (forceBrightness
          || brightnessUnconfirmed.has(info.key)
          || next.mode !== prev.mode
          || prev.mode === "Off"
          || next.brightness !== prev.brightness);
      if (needBrightness) {
        await delay(25);
        try {
          await transact(device, 0x0f, 0x04, 0x03, [VARSTORE, BACKLIGHT_LED, brightnessPctToByte(next.brightness)]);
          brightnessUnconfirmed.delete(info.key);
        } catch (err) {
          brightnessUnconfirmed.add(info.key);
          throw err;
        }
      }
      rememberedLighting.set(info.key, next);
      console.log(`[tartarus] lighting applied: mode=${next.mode} color=${next.color} brightness=${next.brightness}%`);
      return buildTartarusLightingSpec(next);
    });
  }

  if (isTartarusControl(action)) {
    const id = action.slice(`control:${TARTARUS_CONTROL_PREFIX}`.length);
    const ledMap: Record<string, number> = {
      "led.red": LED_PROFILE_RED,
      "led.green": LED_PROFILE_GREEN,
      "led.blue": LED_PROFILE_BLUE,
    };
    const ledId = ledMap[id];
    if (ledId === undefined) throw new Error(`Unknown Tartarus V2 control ${id}.`);
    if (typeof value !== "boolean") throw new RangeError("Toggle value must be true or false.");
    return withTartarus(info, async (device) => {
      await writeLedState(device, ledId, value);
      const prevLeds = rememberedLeds.get(info.key) ?? { red: null, green: null, blue: null };
      const seeded = {
        red: ledId === LED_PROFILE_RED ? value : prevLeds.red,
        green: ledId === LED_PROFILE_GREEN ? value : prevLeds.green,
        blue: ledId === LED_PROFILE_BLUE ? value : prevLeds.blue,
      };
      const red = await readLedState(device, LED_PROFILE_RED).catch(() => seeded.red);
      const green = await readLedState(device, LED_PROFILE_GREEN).catch(() => seeded.green);
      const blue = await readLedState(device, LED_PROFILE_BLUE).catch(() => seeded.blue);
      rememberedLeds.set(info.key, { red, green, blue });
      const fwArgs = await transact(device, 0x00, 0x81, 0x02).catch(() => null);
      const firmware = fwArgs ? `v${fwArgs[0]}.${fwArgs[1]}` : null;
      const snArgs = await transact(device, 0x00, 0x82, 0x16).catch(() => null);
      let serial: string | null = null;
      if (snArgs) {
        let text = "";
        for (let i = 0; i < 22 && snArgs[i] !== 0; i++) {
          if (snArgs[i] >= 0x20 && snArgs[i] <= 0x7e) text += String.fromCharCode(snArgs[i]);
        }
        if (text.length > 0) serial = text;
      }
      return {
        value,
        tabs: {
          performance: [],
          buttons: [],
          advanced: buildAdvancedSections(firmware, serial, { red, green, blue }),
          lighting: buildTartarusLightingSpec(rememberedLighting.get(info.key) ?? defaultLighting(75)),
          macros: null,
        },
      };
    });
  }

  throw new Error(`Unsupported Razer Tartarus V2 action: ${action}`);
}
