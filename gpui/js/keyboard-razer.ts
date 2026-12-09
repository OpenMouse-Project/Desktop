import { RAZER_GAME_MODE_LED_SUPPORT } from "@openmouse/keyboard-protocol/razer";

const PREFIX = "razer.kb.";
export const isRazerKeyboardControl = (action: string) => action.startsWith(`control:${PREFIX}`);

export async function razerSections(client: any, status: any) {
  const productId = status.razer?.productId;
  if (productId == null || !RAZER_GAME_MODE_LED_SUPPORT.has(productId)) return [];
  const enabled = await client.readGameModeLed().catch(() => null);
  if (typeof enabled !== "boolean") return [];
  return [{ title: "Game mode", controls: [{ id: `${PREFIX}gameMode`, label: "Game mode indicator", kind: "toggle", current: enabled }] }];
}

export async function writeRazerKeyboard(client: any, action: string, value: unknown): Promise<void> {
  const id = action.slice(`control:${PREFIX}`.length);
  if (id !== "gameMode") throw new Error(`Unknown Razer keyboard control ${id}.`);
  if (typeof value !== "boolean") throw new RangeError("Turn the game mode indicator on or off.");
  await client.setGameModeLed(value);
}
