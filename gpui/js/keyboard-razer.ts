import {
  RAZER_GAME_MODE_LED_SUPPORT,
  RAZER_POLLING_RATE_EXTENDED,
  RAZER_POLLING_RATE_STANDARD,
  type RazerMatrixEffect,
} from "@openmouse/keyboard-protocol/razer";

const PREFIX = "razer.kb.";
export const isRazerKeyboardControl = (action: string) => action.startsWith(`control:${PREFIX}`);

const EFFECTS: readonly { value: string; label: string; effect: RazerMatrixEffect }[] = [
  { value: "off", label: "Lights off", effect: { kind: "off" } },
  { value: "spectrum", label: "Spectrum", effect: { kind: "spectrum" } },
  { value: "waveLeft", label: "Wave left", effect: { kind: "wave", direction: 1 } },
  { value: "waveRight", label: "Wave right", effect: { kind: "wave", direction: 2 } },
  { value: "breathing", label: "Breathing", effect: { kind: "breathing" } },
  { value: "static", label: "Static white", effect: { kind: "static", red: 255, green: 255, blue: 255 } },
  { value: "reactive", label: "Reactive white", effect: { kind: "reactive", speed: 1, red: 255, green: 255, blue: 255 } },
];

export function razerPollingRates(status: any): { pollingRateHz: number | null; supportedPollingRates: number[] } {
  const razer = status.razer;
  const rates = razer?.pollingStyle === "extended" ? RAZER_POLLING_RATE_EXTENDED
    : razer?.pollingStyle === "standard" ? RAZER_POLLING_RATE_STANDARD : null;
  return {
    pollingRateHz: razer?.pollingRateHz ?? null,
    supportedPollingRates: rates ? [...rates.keys()].sort((a, b) => a - b) : [],
  };
}

async function readGameMode(client: any, productId: number): Promise<boolean | null> {
  if (!RAZER_GAME_MODE_LED_SUPPORT.has(productId)) return null;
  try {
    return await client.readGameModeLed();
  } catch {
    return null;
  }
}

export async function razerSections(client: any, status: any) {
  const razer = status.razer;
  if (!razer) return [];
  const lighting: any[] = [];
  if (razer.brightness != null) {
    lighting.push({ id: `${PREFIX}brightness`, label: "Brightness", kind: "number", min: 0, max: 255, step: 1, current: razer.brightness });
  }
  lighting.push({
    id: `${PREFIX}effect`,
    label: "Effect",
    kind: "choice",
    current: null,
    options: EFFECTS.map(({ value, label }) => ({ value, label })),
    description: "Effects are write-only. The keyboard does not report which effect is active.",
  });
  const gameMode = await readGameMode(client, razer.productId);
  if (gameMode !== null) lighting.push({ id: `${PREFIX}gameMode`, label: "Game mode indicator", kind: "toggle", current: gameMode });
  const sections: any[] = [{ title: "Lighting", controls: lighting }];
  if (!razer.verified) {
    sections.push({
      title: "Notice",
      controls: [{ id: `${PREFIX}unverified`, label: "Support", kind: "info", current: "Protocol support for this model has not been verified on hardware." }],
    });
  }
  return sections;
}

export async function writeRazerKeyboard(client: any, action: string, value: unknown): Promise<void> {
  const id = action.slice(`control:${PREFIX}`.length);
  if (id === "brightness") {
    if (!Number.isInteger(value)) throw new RangeError("Pick a brightness from 0 to 255.");
    await client.setBrightness(value);
    return;
  }
  if (id === "effect") {
    const preset = EFFECTS.find((entry) => entry.value === value);
    if (!preset) throw new RangeError("Pick an effect.");
    await client.setMatrixEffect(preset.effect);
    return;
  }
  if (id === "gameMode") {
    if (typeof value !== "boolean") throw new RangeError("Turn the game mode indicator on or off.");
    await client.setGameModeLed(value);
    return;
  }
  throw new Error(`Unknown Razer keyboard control ${id}.`);
}
