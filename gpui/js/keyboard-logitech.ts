// Native controls for Logitech keyboards. The shared driver owns the protocol and
// verifies writes. The Desktop view exposes settings using its normal controls.
import type { LogitechKeyboardHidClient } from "@openmouse/keyboard-protocol/drivers/logitech/hid";
import * as protocol from "@openmouse/keyboard-protocol/logitech";
import type {
  LogitechKeyboardState, LogitechOnboardLightingChange, LogitechOnboardLightingTarget,
  LogitechOnboardMemory, LogitechOnboardProfileChanges, LogitechRgbColor, LogitechRgbMode,
} from "@openmouse/keyboard-protocol/logitech";
import {
  capabilitiesForFormat, decodeOnboardProfile, encodeButtonAssignment, encodeProfileName,
} from "@openmouse/protocol/drivers/logitech/onboard-profiles";
import { logitechHidKeyName } from "@openmouse/protocol/logitech";
import { hidUsage, MODIFIER_BITS, NAMED } from "./keys";

const PREFIX = "logi.keyboard.";
const targets = { keys: "Keys", logo: "Logo", idleKeys: "Keys at idle", idleLogo: "Logo at idle" } as const;
const effects = { off: "Off", static: "Static", breathing: "Breathing single", cycle: "Cycling", wave: "Wave", ripple: "Ripple" } as const;
const fields = ["dimAfterSeconds", "offAfterSeconds"] as const;
const disabledKeyLabels: Record<string, string> = {
  capsLock: "Caps Lock",
  numLock: "Num Lock",
  scrollLock: "Scroll Lock",
  insert: "Insert",
  windows: "Windows key",
};
const selected = new Map<string, number>();
const liveGameKeys = new Map<string, string>();
const liveEffects = new Map<string, Map<number, string>>();

export const isLogitechKeyboardControl = (action: string) => action.startsWith(`control:${PREFIX}`);

export function forgetLogitechEffects(scope: string) {
  liveEffects.delete(scope);
}

export function forgetLogitechConnections(active: ReadonlySet<string>) {
  for (const scope of liveEffects.keys()) if (!active.has(scope)) liveEffects.delete(scope);
}

const text = (id: string, label: string, current: string, description?: string) => ({ id: PREFIX + id, label, kind: "text" as const, current, description });
const info = (id: string, label: string, current: string) => ({ id: PREFIX + id, label, kind: "info" as const, current });
const toggle = (id: string, label: string, current: boolean, description?: string) => ({ id: PREFIX + id, label, kind: "toggle" as const, current, description });
const choice = (id: string, label: string, current: number, options: { value: number; label: string }[]) =>
  ({ id: PREFIX + id, label, kind: "choice" as const, current, options });
import type { Section } from "./controls";

const timer = (seconds: number | null) => seconds === null ? "Never" : String(seconds);
const hex = (color: LogitechRgbColor) => `#${[color.red, color.green, color.blue].map(v => v.toString(16).padStart(2, "0")).join("")}`;

function color(value: string): LogitechRgbColor {
  if (!/^#[a-f\d]{6}$/i.test(value)) throw new Error("Use a color in #RRGGBB format.");
  const rgb = Number.parseInt(value.slice(1), 16);
  return { red: rgb >> 16, green: rgb >> 8 & 255, blue: rgb & 255 };
}

function parseTimer(value: string): number | null {
  if (value.toLowerCase() === "never") return null;
  if (!/^\d+$/.test(value) || Number(value) < 1 || Number(value) > 65534) {
    throw new Error("Enter a whole number of seconds from 1 to 65534, or Never.");
  }
  return Number(value);
}

function parseEffect(value: string): LogitechOnboardLightingChange | { animationSlot: 0 | 1 } {
  const [name, ...args] = value.toLowerCase().split(/\s+/);
  if (name === "animation" && args.length === 1 && (args[0] === "8" || args[0] === "9")) {
    return { animationSlot: args[0] === "8" ? 0 : 1 };
  }
  const mode = effects[name as keyof typeof effects] as LogitechRgbMode | undefined;
  if (!Object.hasOwn(effects, name) || !mode) throw new Error("Enter Off, Static, Breathing, Cycle, Wave or Ripple.");
  const change: LogitechOnboardLightingChange = { mode };
  if (mode === "Static" || mode === "Breathing single" || mode === "Ripple") change.color = color(args.shift() ?? "");
  if (mode !== "Off" && mode !== "Static" && args.length) {
    const period = args.shift()!;
    if (!/^\d+$/.test(period)) throw new Error("Enter the period in milliseconds.");
    change.periodMs = Number(period);
  }
  if (args.length) throw new Error("Remove extra values after the effect settings.");
  return change;
}

function showEffect(effect: LogitechOnboardMemory["profiles"][number]["effects"][LogitechOnboardLightingTarget]): string {
  if (effect.animationSlot === 0 || effect.animationSlot === 1) return `Animation ${8 + effect.animationSlot}`;
  const mode = protocol.logitechRgbMode(effect.effectId);
  const label = Object.entries(effects).find(([, wire]) => wire === mode)?.[0];
  return label ? [label, effect.color && hex(effect.color), effect.periodMs].filter(value => value != null).join(" ") : "";
}

const keyUsages = new Map([
  ...Array.from({ length: 0x100 }, (_, usage): [string, number] => [logitechHidKeyName(usage), usage]),
  ...Object.entries({ ...NAMED, "-": NAMED.Minus, "=": NAMED.Equal }),
].flatMap(([name, usage]): [string, number][] => [[name.toLowerCase(), usage], [name.toLowerCase().replace(/ /g, ""), usage]]));
const modifierBits = new Map(Object.entries(MODIFIER_BITS).map(([name, bit]) => [name.toLowerCase(), bit]));

function keyUsage(name: string): number {
  const usage = keyUsages.get(name.trim().toLowerCase());
  if (usage === undefined) throw new Error(`The key ${name} can't be used here.`);
  return usage;
}

function keyShortcut(value: string): { modifiers: number; usage: number } {
  const [, held, key = value] = /^(?:(.*)\+)?([^+]+\+?)$/.exec(value) ?? [];
  const modifiers = (held?.split("+") ?? []).reduce((bits, name) => {
    const bit = modifierBits.get(name.trim().toLowerCase());
    if (bit === undefined) throw new Error(`Unknown modifier ${name}.`);
    return bits | bit;
  }, 0);
  return { modifiers, usage: keyUsage(key) };
}

const rgbLocation = (location: number) => location === 1 ? "Keys" : location === 2 ? "Logo" : location === 5 ? "Combined" : `Zone ${location}`;

function effectExamples(zone: { effects: readonly { id: number }[] }): string[] {
  const modes = zone.effects.map(effect => protocol.logitechRgbMode(effect.id));
  return ["Off", "Static #ffffff", "Breathing #ffffff 3000", "Cycle 3000", "Wave 3000", "Ripple #ffffff 50"]
    .filter(example => modes.includes(effects[example.split(" ")[0].toLowerCase() as keyof typeof effects]));
}

function disabledKeys(value: string): number[] {
  if (value.toLowerCase() === "none") return [];
  // Use the driver's physical key map once the package version that exposes it is installed.
  const controls = Reflect.get(protocol, "G915_X_TKL_GAME_MODE_KEYS") as ReadonlyMap<number, number> | undefined;
  return value.split(/[\s,]+/).map(name => {
    const id = controls?.get(keyUsage(name));
    if (id === undefined) throw new Error(`The key ${name} is unavailable for Game Mode.`);
    return id;
  });
}

function assignmentBinding(button: number, value: string) {
  const entry = value.trim();
  if (entry.toLowerCase() === "disabled") return { kind: "action" as const, action: "Disabled" as const };
  if (entry.toLowerCase() === "original") {
    return { kind: "keyboard" as const, key: hidUsage(`F${button + 1}`), modifiers: 0 };
  }
  try {
    const { usage, modifiers } = keyShortcut(entry);
    return { kind: "keyboard" as const, key: usage, modifiers };
  } catch {
    throw new Error("Enter a key or shortcut such as Ctrl+B, Disabled, or Original.");
  }
}

function legacyProfileSection(profile: { formatId: number; currentSector: number; buttonCount: number; mode: string; sector: Uint8Array }): Section | null {
  if (profile.formatId !== 5 || profile.currentSector >= 0x100) return null;
  const decoded = decodeOnboardProfile(profile.sector, profile.formatId, { sector: profile.currentSector, enabled: true }, true);
  if (!decoded.crcValid) return null;
  const maxName = capabilitiesForFormat(profile.formatId).maxNameLength ?? 23;
  const assignments = decoded.buttonAssignments.slice(0, Math.min(profile.buttonCount, decoded.buttonAssignments.length));
  const controls: any[] = [
    ...(profile.mode === "Host" ? [{ ...info("legacy.mode", "Keyboard mode", "Host"), description: "This profile applies only in Onboard mode." }] : []),
    text("legacy.name", "Profile name", decoded.name ?? "", `Up to ${maxName} characters.`),
  ];
  for (const assignment of assignments) {
    controls.push(text(
      `legacy.key.${assignment.button}`,
      `F${assignment.button + 1} assignment`,
      (assignment.label ?? assignment.action ?? "").replace(/\bMeta\b/, "Win"),
      "A key or shortcut such as Ctrl+B, Disabled, or Original.",
    ));
  }
  return { title: "Onboard profile", controls };
}

export async function logitechKeyboardSections(client: LogitechKeyboardHidClient, key: string, state: LogitechKeyboardState, scope: string) {
  if (!state) return [];
  const sections: Section[] = [];
  const memory = state.onboardMemory && typeof client.readOnboardMemory === "function" ? await client.readOnboardMemory() : null;
  if (memory) {
    const options = memory.profiles.map(profile => ({ value: profile.slot, label: profile.name || `Slot ${profile.slot}` }));
    const slot = selected.get(key) ?? memory.activeSlot;
    const profile = memory.profiles.find(item => item.slot === slot) ?? memory.profiles[0];
    if (profile) {
      const profileId = `profile.${profile.slot}.`;
      const controls = [
        text(profileId + "name", "Profile name", profile.name, "Up to 12 characters."),
        ...Object.entries(targets).map(([field, label]) => {
          const target = field as LogitechOnboardLightingTarget;
          const primary = target === "keys" || target === "idleKeys";
          const modes = primary ? "Off, Static #ffffff, Breathing #ffffff 3000, Cycle 3000, Wave 3000" : "Off, Static #ffffff, Breathing #ffffff 3000, Cycle 3000";
          const examples = target === "keys" ? `${modes}, Ripple #ffffff 50, Animation 8 or Animation 9.` : `${modes}.`;
          return text(profileId + field, label, showEffect(profile.effects[target]), examples);
        }),
        text(profileId + fields[0], "Dim after", timer(profile.dimAfterSeconds), "Seconds or Never."),
        text(profileId + fields[1], "Turn off after", timer(profile.offAfterSeconds), "Seconds or Never."),
      ];
      if (state.gameMode) {
        controls.push(text(profileId + "game", "Store Game Mode keys", "", "Type key names separated by commas, such as A, F5. Use None for factory keys only."));
        if (profile.bindings) controls.push(text(profileId + "binding", "Store key assignment", "", "For example F5 = Ctrl+B, or F5 = Original. Fn+F1 toggles key assignments."));
      }
      sections.push({ title: "Onboard memory", controls: [
        choice("active", "Active profile", memory.enabled ? memory.activeSlot : 0, [{ value: 0, label: "Software mode" }, ...options]),
        choice("slot", "Edit profile", profile.slot, options),
      ] });
      sections.push({ title: profile.name || `Profile ${profile.slot}`, controls });
    }
  }
  if (protocol.isLogitechProXTkl(state.productId) && state.legacyProfile && typeof client.readLegacyOnboardProfile === "function") {
    const section = await client.readLegacyOnboardProfile().then(profile => profile && legacyProfileSection(profile), () => ({
      title: "Onboard profile",
      controls: [{ ...info("legacy.status", "Status", "Unknown"), description: "The profile could not be read. Reconnect the keyboard to try again." }],
    }));
    if (section) sections.push(section);
  }
  if (state.gameMode) sections.push({ title: "Game Mode", controls: [
    info("gameStatus", "Game Mode", state.gameMode.active ? "On" : "Off"),
    text("game", "Disable additional keys", liveGameKeys.get(key) ?? "", "Type key names separated by commas, or None for factory keys only."),
  ] });
  if (state.fnInversion != null && typeof client.setFnInversion === "function") {
    sections.push({ title: "Function keys", controls: [
      toggle("fnInversion", "Media keys are primary", state.fnInversion, "On: media/special functions work without Fn. Off: F1-F12 are primary."),
    ] });
  }
  if (state.disabledKeys?.supported?.length && typeof client.setDisabledKeys === "function") {
    sections.push({ title: "Disabled keys", controls: state.disabledKeys.supported.map(name =>
      toggle(`disable.${name}`, disabledKeyLabels[name] ?? name, state.disabledKeys!.disabled.includes(name)),
    ) });
  }
  if (state.analog) {
    const controls: any[] = [];
    if (state.analog.rapidTrigger !== null && typeof client.setAnalogRapidTrigger === "function") {
      controls.push(toggle("analog.rapidTrigger", "Rapid trigger", state.analog.rapidTrigger));
    }
    if (state.analog.keyPriority !== null && typeof client.setAnalogKeyPriority === "function") {
      controls.push(toggle("analog.keyPriority", "Snap Tap", state.analog.keyPriority));
    }
    if (controls.length) sections.push({ title: "Analog switches", controls });
  }
  // A wired G915 X TKL applies live effects inside a host session that closes
  // with this one-shot client, so only advertise effects that stay on after it closes.
  if (!state.onboardMemory && !protocol.isLogitechG915XTkl(state.productId) && state.lighting?.rgbZones?.length && typeof client.setRgbEffect === "function") {
    const controls = state.lighting.rgbZones
      .filter(zone => effectExamples(zone).length > 0)
      .map(zone => text(
        `effect.${zone.index}`,
        `${rgbLocation(zone.location)} lighting`,
        liveEffects.get(scope)?.get(zone.index) ?? "",
        `Available: ${effectExamples(zone).join(", ")}. An effect lasts only until the keyboard is switched off. The keyboard does not report its current effect, so this shows the last one set here.`,
      ));
    if (controls.length) sections.push({ title: "Lighting effects", controls });
  }
  if (!state.onboardMemory && state.lighting?.timers && typeof client.setRgbTimers === "function") {
    sections.push({ title: "Lighting timeout", controls: [
      text("timers.dim", "Dim after", timer(state.lighting.timers.dimAfterSeconds), "Seconds or Never."),
      text("timers.off", "Turn off after", timer(state.lighting.timers.offAfterDimSeconds), "Seconds or Never."),
    ] });
  }
  if (state.lighting?.startup) {
    const startup = state.lighting.startup;
    sections.push({ title: "Startup lighting", controls: [
      toggle("startup.enabled", "Play startup effect", startup.enabled),
      text("startup.primary", "Primary color", hex(startup.primary), "Use #RRGGBB."),
      text("startup.secondary", "Secondary color", hex(startup.secondary), "Use #RRGGBB."),
    ] });
  }
  if (memory?.animations?.some(item => item.name)) sections.push({ title: "Stored animations", controls: memory.animations.map(item =>
    info(`animation.${item.slot}`, `Brightness + ${8 + item.slot}`, item.name || "Empty"),
  ) });
  return sections;
}

export async function writeLogitechKeyboard(client: LogitechKeyboardHidClient, key: string, action: string, value: unknown, scope: string): Promise<void> {
  const id = action.slice(`control:${PREFIX}`.length);
  if (id === "fnInversion") {
    if (typeof value !== "boolean") throw new Error("Invalid Fn-inversion setting.");
    await client.setFnInversion(value);
    return;
  }
  if (id.startsWith("disable.")) {
    if (typeof value !== "boolean") throw new Error("Invalid disabled-key setting.");
    const name = id.slice("disable.".length);
    const current = (await client.readStatus()).logitech?.disabledKeys;
    if (!current) throw new Error("This keyboard does not expose disabled-key settings.");
    const next = new Set(current.disabled);
    if (value) next.add(name as (typeof current.supported)[number]);
    else next.delete(name as (typeof current.supported)[number]);
    await client.setDisabledKeys([...next]);
    return;
  }
  if (id.startsWith("analog.")) {
    if (typeof value !== "boolean") throw new Error("Invalid analog-switch setting.");
    if (id === "analog.rapidTrigger") await client.setAnalogRapidTrigger(value);
    else if (id === "analog.keyPriority") await client.setAnalogKeyPriority(value);
    else throw new Error("Unknown analog-switch control.");
    return;
  }
  if (id.startsWith("effect.")) {
    if (typeof value !== "string") throw new Error("Enter a lighting effect.");
    const zoneIndex = Number(id.slice("effect.".length));
    if (!Number.isInteger(zoneIndex)) throw new Error("Unknown lighting zone.");
    const effect = parseEffect(value.trim());
    if ("animationSlot" in effect) throw new Error("Stored animations are only available in onboard profiles.");
    await client.setRgbEffect(effect.mode, effect.color, effect.periodMs, { cluster: zoneIndex });
    liveEffects.set(scope, (liveEffects.get(scope) ?? new Map<number, string>()).set(zoneIndex, value.trim()));
    return;
  }
  if (id.startsWith("timers.")) {
    if (typeof value !== "string") throw new Error("Enter a lighting timeout.");
    const status = await client.readStatus();
    const timers = status.logitech?.lighting?.timers;
    if (!timers) throw new Error("This keyboard does not report lighting timers.");
    const seconds = parseTimer(value.trim());
    await client.setRgbTimers(id === "timers.dim"
      ? { ...timers, dimAfterSeconds: seconds }
      : { ...timers, offAfterDimSeconds: seconds });
    return;
  }
  if (id === "game") {
    if (typeof value !== "string") throw new Error("Enter a value for this control.");
    const entry = value.trim();
    await client.setGameModeDisabledKeys(disabledKeys(entry));
    liveGameKeys.set(key, entry);
    return;
  }
  if (id.startsWith("legacy.")) {
    if (typeof value !== "string") throw new Error("Enter a value for this control.");
    const entry = value.trim();
    if (typeof client.readLegacyOnboardProfile !== "function" || typeof client.writeLegacyOnboardProfile !== "function") {
      throw new Error("Onboard profiles are unavailable on this connection.");
    }
    const profile = await client.readLegacyOnboardProfile();
    if (!profile) throw new Error("This keyboard did not report an onboard profile.");
    const unchanged = legacyProfileSection(profile)?.controls.some(control => control.id === PREFIX + id && control.current === entry);
    let updated = profile.sector;
    if (!unchanged && id === "legacy.name") {
      updated = encodeProfileName(updated, profile.formatId, entry);
    } else if (!unchanged) {
      const match = /^legacy\.key\.(\d+)$/.exec(id);
      if (!match) throw new Error("Unknown Logitech keyboard control.");
      const button = Number(match[1]);
      if (!Number.isInteger(button) || button < 0 || button >= profile.buttonCount) {
        throw new Error("That key is not assignable on this profile.");
      }
      const shortcut = assignmentBinding(button, entry);
      updated = encodeButtonAssignment(updated, profile.formatId, "primary", button, shortcut);
    }
    if (!unchanged) await client.writeLegacyOnboardProfile(profile.currentSector, updated);
    if (profile.mode === "Host") return;
    try {
      if (typeof client.setLegacyOnboardProfile === "function") await client.setLegacyOnboardProfile(profile.currentSector);
    } catch (error) {
      throw new Error(`The onboard profile in sector ${profile.currentSector} was saved. Select that profile again to apply the changes: ${String(error)}`);
    }
    return;
  }
  if (id.startsWith("startup.")) {
    const startup = (await client.readStatus()).logitech?.lighting?.startup;
    if (!startup) throw new Error("This keyboard did not report startup lighting.");
    if (id === "startup.enabled" && typeof value === "boolean") {
      await client.setStartupLighting({ ...startup, enabled: value });
    } else if ((id === "startup.primary" || id === "startup.secondary") && typeof value === "string") {
      await client.setStartupLighting({ ...startup, [id.slice(8)]: color(value.trim()) });
    } else throw new Error("Invalid startup lighting setting.");
    return;
  }
  if (typeof client.readOnboardMemory !== "function") throw new Error("Onboard profiles are unavailable on this connection.");
  const memory = await client.readOnboardMemory();
  if (id === "slot" || id === "active") {
    if (id === "active" && value === 0) {
      await client.leaveOnboardMemory();
      return;
    }
    const profile = memory.profiles.find(item => item.slot === value);
    if (!profile) throw new Error("Unknown onboard profile slot.");
    if (id === "active") await client.activateOnboardProfile(profile.slot);
    selected.set(key, profile.slot);
    return;
  }
  if (typeof value !== "string") throw new Error("Enter a value for this control.");
  const entry = value.trim();
  const [, slot, field] = /^profile\.(\d+)\.(\w+)$/.exec(id) ?? [];
  const profile = memory.profiles.find(item => item.slot === Number(slot));
  if (!profile) throw new Error("Unknown onboard profile slot.");
  let changes: LogitechOnboardProfileChanges;
  if (field === "name") changes = { name: entry };
  else if (field === fields[0] || field === fields[1]) changes = { [field]: parseTimer(entry) };
  else if (field === "game") changes = { gameModeDisabledKeys: disabledKeys(entry) };
  else if (field === "binding") {
    const parts = /^([^=]+)\s*=\s*([^=]+)$/.exec(entry);
    if (!parts) throw new Error("Enter an assignment such as F5 = Ctrl+B or F5 = Original.");
    const sourceUsage = keyUsage(parts[1].trim());
    const target = parts[2].trim();
    const shortcut = target.toLowerCase() === "original" ? { usage: null, modifiers: 0 } : keyShortcut(target);
    changes = { binding: { sourceUsage, targetUsage: shortcut.usage, modifiers: shortcut.modifiers } };
  } else if (Object.hasOwn(targets, field)) {
    const effect = parseEffect(entry);
    if ("animationSlot" in effect && field !== "keys") throw new Error("Stored animations are available for active keys.");
    changes = "animationSlot" in effect ? effect : { lightingByTarget: { [field]: effect } };
  } else throw new Error("Unknown Logitech keyboard control.");
  const saved = await client.saveOnboardProfile(profile.slot, profile.revision, changes);
  const current = await client.readOnboardMemory();
  if (current.profiles.find(item => item.slot === saved.slot)?.revision !== saved.revision) {
    throw new Error("The keyboard did not retain the saved profile.");
  }
  if (current.enabled && current.activeSlot === profile.slot) {
    try {
      await client.activateOnboardProfile(profile.slot);
    } catch (error) {
      throw new Error(`The profile was saved. Select it again to apply the changes: ${String(error)}`);
    }
  }
}
