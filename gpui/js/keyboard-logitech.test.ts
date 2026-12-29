import assert from "node:assert/strict";
import test, { type TestContext } from "node:test";
import { DEVICE_DRIVERS } from "@openmouse/keyboard-protocol/drivers/registry";
import { applyCrc, encodeButtonAssignment, encodeProfileName } from "@openmouse/protocol/drivers/logitech/onboard-profiles";
import { logitechHidKeyName } from "@openmouse/protocol/logitech";
import { connectKeyboard, listKeyboards, writeKeyboard } from "./keyboards";

const PRO_X_TKL = 0xc352;
const G915_X_TKL = 0x40b6;
const G713 = 0xc348;

const hidpp = (usage: number, reportId: number) =>
  ({ usagePage: 0xff00, usage, children: [], inputReports: [], outputReports: [{ reportId }], featureReports: [] });
const info: any = {
  key: "board", vendorId: 0x046d, productId: PRO_X_TKL, productString: "", manufacturerString: "", connectionToken: "a",
  collections: [hidpp(1, 0x10), hidpp(2, 0x11)],
};
const effect = { effectId: 1, color: { red: 1, green: 2, blue: 3 }, periodMs: null };

function fakeKeyboard(t: TestContext, productId = PRO_X_TKL, state: any = {}) {
  const driver = DEVICE_DRIVERS.find(d => d.supports(info));
  assert.equal(driver?.brand, "Logitech");
  let sector = encodeProfileName(new Uint8Array(255).fill(0xff), 5, "Main");
  for (let button = 0; button < 12; button += 1) {
    sector = encodeButtonAssignment(sector, 5, "primary", button, { kind: "keyboard", key: 0x3a + button, modifiers: 0 });
  }
  const profile = { formatId: 5, currentSector: 1, buttonCount: 12, mode: "Onboard", sector };
  const status = {
    brand: "Logitech", ui: { settingsReady: false, statusNote: "not tested" },
    pollingRateHz: 1000, supportedPollingRates: [500, 1000], brightness: { value: 100, min: 0, max: 100 },
    logitech: {
      productId, transport: [], onboardMemory: productId === G915_X_TKL, legacyProfile: productId === PRO_X_TKL,
      gameMode: { active: false }, fnInversion: true,
      lighting: {
        timers: { dimAfterSeconds: 300, offAfterDimSeconds: 600 },
        rgbZones: [{ index: 0, location: 1, effects: [0, 1, 0x0a, 0x15, 0x16, 0x17].map(id => ({ id })) }],
        startup: productId === G915_X_TKL ? { enabled: true, primary: effect.color, secondary: effect.color } : null,
      },
      ...state,
    },
  };
  const memory = {
    enabled: true, activeSlot: 1, animations: [{ slot: 0, name: "Rain" }],
    profiles: [{
      slot: 1, name: "One", revision: 1, dimAfterSeconds: 60, offAfterSeconds: null, bindings: [],
      effects: { keys: effect, logo: effect, idleKeys: effect, idleLogo: effect },
    }],
  };
  const client = {
    profile, status,
    open: t.mock.fn(async () => {}),
    close: async () => {},
    identify: async () => ({ productId, name: "Keyboard" }),
    readStatus: async () => structuredClone(status),
    readOnboardMemory: t.mock.fn(async () => structuredClone(memory)),
    readLegacyOnboardProfile: t.mock.fn(async () => ({ ...profile })),
    writeLegacyOnboardProfile: t.mock.fn(async (_sector: number, bytes: Uint8Array) => { profile.sector = bytes; }),
    setLegacyOnboardProfile: t.mock.fn(async () => {}),
    setPollingRate: t.mock.fn(async (hz: number) => { status.pollingRateHz = hz; }),
    setBrightness: async (value: number) => (status.brightness.value = value - value % 25),
    setFnInversion: async () => true,
    setRgbEffect: t.mock.fn(async (..._args: unknown[]) => {}),
    setRgbTimers: async () => {},
  };
  t.mock.method(driver!, "create", () => client);
  return client;
}

const sectionsOf = (page: any) => page.tabs.advanced as { title: string; controls: any[] }[];
const titles = (page: any) => sectionsOf(page).map(section => section.title);
const control = (page: any, id: string) => sectionsOf(page).flatMap(section => section.controls).find(c => c.id === `logi.keyboard.${id}`);
const write = (id: string, value: unknown, device = info) => writeKeyboard(device, `control:logi.keyboard.${id}`, value);

test("the polling rate is set by the driver in every mode and profile format", async t => {
  for (const change of [{ mode: "Host" }, { formatId: 4 }, {}]) {
    const client = fakeKeyboard(t);
    Object.assign(client.profile, change);
    assert.equal(await writeKeyboard(info, "pollingRate", 500), 500);
    assert.deepEqual(client.setPollingRate.mock.calls.map(call => call.arguments), [[500]]);
    assert.equal(client.writeLegacyOnboardProfile.mock.callCount(), 0);
  }
});

test("only a keyboard whose onboard memory was read loses the not tested notice", async t => {
  const notice = async (productId: number) => {
    fakeKeyboard(t, productId);
    const { ui } = (await connectKeyboard(info) as any).status;
    assert.equal(ui.settingsReady, true);
    return ui.statusNote;
  };
  assert.equal(await notice(G713), "not tested");
  assert.equal(await notice(G915_X_TKL), undefined);
});

test("a failed onboard memory read fails the read instead of dropping sections", async t => {
  const client = fakeKeyboard(t, G915_X_TKL);
  client.readOnboardMemory.mock.mockImplementation(async () => { throw new Error("no answer"); });
  await assert.rejects(connectKeyboard(info), /no answer/);
  assert.deepEqual(await writeKeyboard(info, "control:kb.shared.brightness", 60), { value: 50 });
  await assert.rejects(write("fnInversion", true), /no answer/);
});

test("a failed profile read keeps the other sections and says so", async t => {
  const client = fakeKeyboard(t);
  const complete = titles(await connectKeyboard(info));
  client.readLegacyOnboardProfile.mock.mockImplementation(async () => { throw new Error("no answer"); });
  const page = await connectKeyboard(info);
  assert.deepEqual(titles(page), complete);
  assert.match(control(page, "legacy.status").description, /could not be read/);
});

test("a brightness write reports the applied value and the complete page", async t => {
  fakeKeyboard(t);
  const page = await connectKeyboard(info);
  const written = await writeKeyboard(info, "control:kb.shared.brightness", 60) as any;
  assert.equal(written.value, 50);
  assert.deepEqual(titles(written), titles(page));
});

test("the onboard profile is shown only where it can be saved", async t => {
  const shown = async (productId: number, change = {}, state = {}) => {
    const client = fakeKeyboard(t, productId, state);
    Object.assign(client.profile, change);
    return titles(await connectKeyboard(info)).includes("Onboard profile");
  };
  assert.equal(await shown(PRO_X_TKL), true);
  assert.equal(await shown(PRO_X_TKL, { formatId: 4 }), false);
  assert.equal(await shown(PRO_X_TKL, { currentSector: 0x101 }), false);
  assert.equal(await shown(0xc33e, {}, { legacyProfile: true }), false);
});

test("the onboard profile says in Host mode that it applies only in Onboard mode", async t => {
  const client = fakeKeyboard(t);
  assert.equal(control(await connectKeyboard(info), "legacy.mode"), undefined);
  client.profile.mode = "Host";
  assert.match(control(await connectKeyboard(info), "legacy.mode").description, /only in Onboard mode/);
});

test("the lighting effect help lists exactly the words that are accepted", async t => {
  const client = fakeKeyboard(t);
  const { description } = control(await connectKeyboard(info), "effect.0");
  assert.match(description, /only until the keyboard is switched off/);
  const listed: string[] = description.split(". ")[0].replace("Available: ", "").split(", ");
  assert.deepEqual(listed.map(entry => entry.split(" ")[0]), ["Off", "Static", "Breathing", "Cycle", "Wave", "Ripple"]);
  for (const entry of listed) await write("effect.0", entry);
  assert.deepEqual(client.setRgbEffect.mock.calls.map(call => call.arguments[0]),
    ["Off", "Static", "Breathing single", "Cycling", "Wave", "Ripple"]);
  client.status.logitech.lighting.rgbZones[0].effects = [{ id: 0 }, { id: 1 }];
  assert.match(control(await connectKeyboard(info), "effect.0").description, /^Available: Off, Static #ffffff\. /);
});

test("the last effect text is dropped once the keyboard was gone", async t => {
  const client = fakeKeyboard(t);
  const shown = async (device = info) => control(await connectKeyboard(device), "effect.0").current;
  await write("effect.0", "Static #ff0000");
  assert.equal(await shown(), "Static #ff0000");

  assert.equal(await shown({ ...info, connectionToken: "b" }), "");

  let release = () => {};
  client.open.mock.mockImplementationOnce(() => new Promise<void>(resolve => { release = resolve; }));
  const reading = connectKeyboard(info);
  await assert.rejects(connectKeyboard(info), /busy/);
  release();
  await reading;
  assert.equal(await shown(), "Static #ff0000");

  client.open.mock.mockImplementationOnce(async () => { throw new Error("no answer"); });
  await assert.rejects(connectKeyboard(info), /no answer/);
  assert.equal(await shown(), "");

  await write("effect.0", "Static #00ff00");
  let present = [info];
  (globalThis as any).__host = { invoke: async (command: string) => JSON.stringify(command === "hid_list_interfaces" ? present : []) };
  await listKeyboards(new Set(), new Map());
  assert.equal(await shown(), "Static #00ff00");
  present = [];
  await listKeyboards(new Set(), new Map());
  assert.equal(await shown(), "");
});

test("every key name the profile shows can be saved again", async t => {
  const client = fakeKeyboard(t);
  const binding = (button: number) => [...client.profile.sector.slice(0x20 + button * 4, 0x24 + button * 4)];
  for (let usage = 0; usage < 0x100; usage += 1) {
    for (const modifiers of [0, 0x09, 0xf0]) {
      client.profile.sector = encodeButtonAssignment(client.profile.sector, 5, "primary", 0, { kind: "keyboard", key: usage, modifiers });
      const shown = control(await connectKeyboard(info), "legacy.key.0").current;
      assert.ok(shown.endsWith(logitechHidKeyName(usage)), shown);
      await write("legacy.key.1", shown);
      assert.deepEqual(binding(1), [0x80, 2, modifiers, usage], shown);
    }
  }
});

test("key names are compared without regard to case", async t => {
  const client = fakeKeyboard(t);
  for (const [entry, modifiers, usage] of [
    ["numlock", 0, 0x53], ["NUM LOCK", 0, 0x53], ["menu", 0, 0x65], ["esc", 0, 0x29], ["escape", 0, 0x29], ["page up", 0, 0x4b],
    ["PageUp", 0, 0x4b], ["-", 0, 0x2d], ["=", 0, 0x2e], ["ctrl + numpad +", 1, 0x57], ["WIN+d", 8, 0x07], ["rmeta+arrowleft", 0x80, 0x50],
    ["original", 0, 0x45],
  ] as const) {
    await write("legacy.key.11", entry);
    assert.deepEqual([...client.profile.sector.slice(0x4c, 0x50)], [0x80, 2, modifiers, usage], entry);
  }
  for (const entry of ["", "Ctrl", "Ctrl+", "Foo+A", "F1 2"]) await assert.rejects(write("legacy.key.11", entry), /Enter a key or shortcut/, entry);
});

test("an unchanged profile entry is not written again", async t => {
  const client = fakeKeyboard(t);
  client.profile.sector.set([0x80, 3, 0, 0xe9], 0x20);
  client.profile.sector.set([0, 5, 0, 0], 0x24);
  applyCrc(client.profile.sector).forEach((byte, index) => { client.profile.sector[index] = byte; });
  const page = await connectKeyboard(info);
  for (const id of ["legacy.name", "legacy.key.0", "legacy.key.1", "legacy.key.2"]) await write(id, control(page, id).current);
  assert.equal(client.writeLegacyOnboardProfile.mock.callCount(), 0);
  assert.equal(client.setLegacyOnboardProfile.mock.callCount(), 4);
  await write("legacy.name", "Other");
  assert.equal(client.writeLegacyOnboardProfile.mock.callCount(), 1);
});

test("a profile saved in Host mode is not selected", async t => {
  const client = fakeKeyboard(t);
  client.profile.mode = "Host";
  await write("legacy.key.4", "Ctrl+B");
  assert.equal(client.writeLegacyOnboardProfile.mock.callCount(), 1);
  assert.equal(client.setLegacyOnboardProfile.mock.callCount(), 0);
});

test("saving again after a failed select selects the profile", async t => {
  const client = fakeKeyboard(t);
  const select = client.setLegacyOnboardProfile;
  select.mock.mockImplementationOnce(async () => { throw new Error("offline"); });
  await assert.rejects(write("legacy.key.4", "Ctrl+B"), /was saved.*offline/);
  await write("legacy.key.4", "Ctrl+B");
  assert.equal(client.writeLegacyOnboardProfile.mock.callCount(), 1);
  assert.equal(select.mock.callCount(), 2);
});

test("the G915 X TKL keeps the order of its onboard sections", async t => {
  fakeKeyboard(t, G915_X_TKL);
  const main = ["Onboard memory", "One", "Game Mode", "Startup lighting", "Stored animations"];
  assert.deepEqual(titles(await connectKeyboard(info)).filter(title => main.includes(title)), main);
});
