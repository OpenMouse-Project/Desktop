// A fake Finalmouse Starlight X for looking at the UI without hardware
// (OPENMOUSE_MOCK=slx, ulx, x3, g502x or mag; a trailing "!" hides the real devices). Nothing here talks to a device: writes are accepted
// and only the in-memory status changes.

export const isMockKey = (key: string) => key.startsWith("mock:");

/** Which fake devices OPENMOUSE_MOCK asked for ("slx", "ulx", "x3", or a comma list). */
export const mockCandidates = (wanted: string) => [
  ...(wanted.includes("slx") ? [{
    info: { key: "mock:slx", vendorId: 0x361d, productId: 0x0100, productString: "Starlight X (mock)", manufacturerString: "Finalmouse", collections: [] },
    brands: ["Finalmouse"],
  }] : []),
  ...(wanted.includes("ulx") ? [{
    info: { key: "mock:ulx", vendorId: 0x361d, productId: 0x0100, productString: "Finalmouse UltralightX (mock)", manufacturerString: "Finalmouse", collections: [] },
    brands: ["Finalmouse"],
  }] : []),
  ...(wanted.includes("mag") ? [{
    info: { key: "mock:mag", vendorId: 0x373b, productId: 0x1000, productString: "Magnetic mouse (mock)", manufacturerString: "Lamzu", collections: [] },
    brands: ["Lamzu"],
  }] : []),
  ...(wanted.includes("kb") ? [{
    info: { key: "mock:kb", vendorId: 0x1ca6, productId: 0x1b10, productString: "Keyboard (mock)", manufacturerString: "Wuque Studio", collections: [] },
    brands: ["Wuque Studio"],
    kind: "keyboard",
  }] : []),
  ...(wanted.includes("mchose") ? [{
    info: { key: "mock:mchose", vendorId: 0x3837, productId: 0x3024, productString: "Ace 68 V2-III (mock)", manufacturerString: "MCHOSE", collections: [] },
    brands: ["MCHOSE"],
    kind: "keyboard",
  }] : []),
  ...(wanted.includes("x3") ? [{
    info: { key: "mock:x3", vendorId: 0x046d, productId: 0xc0a9, productString: "PRO X 3 Superstrike (mock)", manufacturerString: "Logitech", collections: [] },
    brands: ["Logitech"],
  }] : []),
  ...(wanted.includes("g502x") ? [{
    info: { key: "mock:g502x", vendorId: 0x046d, productId: 0xc095, productString: "G502 X PLUS (mock)", manufacturerString: "Logitech", collections: [] },
    brands: ["Logitech"],
  }] : []),
];

export const mockKeyboard = (key = "mock:kb") => ({
  brand: key === "mock:mchose" ? "MCHOSE" : "Wuque Studio",
  name: key === "mock:mchose" ? "Ace 68 V2 III" : "Mock keyboard",
  connectionType: "Wired",
  firmwareVersion: "1.0.0.0",
  serial: "KB-0001",
  activeProfile: 0,
  pollingRateHz: 1000,
  supportedPollingRates: [1000, 4000, 8000],
});


/** The backlight of the fake MCHOSE keyboard; changes are kept for the session. */
const mockEffect = (value: number, name: string, speed: boolean, colour: boolean, directions: [string, string] | null = null) =>
  ({ value, name, speed, direction: directions !== null, colour, directions });
const mockMchoseLights = {
  on: true, effect: 6, brightness: 100, speed: 2, speedMax: 4, direction: 0, rainbow: false, rgb: [255, 0, 255],
  effects: [
    mockEffect(0, "Custom", false, false),
    mockEffect(6, "Horiz Wave", true, true, ["Left to right", "Right to left"]),
    mockEffect(7, "Vert Wave", true, true, ["Top to bottom", "Bottom to top"]),
    mockEffect(8, "Center Spread", true, true, ["Outward", "Inward"]),
    mockEffect(4, "Breath", true, true),
    mockEffect(1, "RainbowCycle", true, false),
    mockEffect(3, "Constant On", false, true),
  ] as unknown[],
};

/** The keys of the fake MCHOSE keyboard and their colours. */
const mockMchoseKeys = [
  { row: 0, col: 26, x: 0, y: 0, w: 1, label: "Esc", standard: 0x100029, standardLabel: "Esc", colour: [0, 0, 0] },
  { row: 0, col: 64, x: 1, y: 0, w: 1, label: "1", standard: 0x10001e, standardLabel: "1", colour: [255, 0, 86] },
  { row: 0, col: 22, x: 2, y: 0, w: 1, label: "2", standard: 0x10001f, standardLabel: "2", colour: [0, 0, 0] },
  { row: 1, col: 66, x: 0, y: 1, w: 1.5, label: "Tab", standard: 0x10002b, standardLabel: "Tab", colour: [0, 0, 0] },
  { row: 1, col: 4, x: 1.5, y: 1, w: 1, label: "Q", standard: 0x100014, standardLabel: "Q", colour: [0, 0, 0] },
  { row: 2, col: 63, x: 0, y: 2, w: 4, label: "Space", standard: 0x10002c, standardLabel: "Space", colour: [0, 0, 0] },
];

/** Codes put on keys of the fake keyboard by layer, and the names of the codes it knows. */
const mockMchoseCodes: Record<number, Record<number, number>> = {};
const mockMchoseLabels: Record<number, string> = { 0x100004: "A", 0x100005: "B", 0x100068: "F13", 0x700000: "Macro 1", 0xe10100: "Toggle Ctrl" };
const mockMchoseLabel = (code: number, col: number) =>
  mockMchoseLabels[code] ?? mockMchoseKeys.find((k) => k.col === col && k.standard === code)?.standardLabel ?? "?";
const mockMchoseSettings = new Map<string, unknown>();

export function mockMchoseWrite(action: string, value: unknown): unknown {
  mockMchoseSettings.set(action.replace(/^control:/, ""), value);
  return value;
}
const mockMchoseActuation: Record<number, Record<string, number>> = Object.fromEntries(
  mockMchoseKeys.map((k) => [k.col, { travel: 0.75, rtPress: 0.75, rtRelease: 0.75, deadPress: 0.15, deadRelease: 0.15, mode: 2 }]),
);

/** Settings sections of the fake MCHOSE keyboard, the way the real adapter lists them. */
export const mockMchoseSections = () => mockMchoseSectionList().map((section) => ({
  ...section,
  controls: section.controls.map((control: any) => mockMchoseSettings.has(control.id) ? { ...control, current: mockMchoseSettings.get(control.id) } : control),
}));

const mockMchoseSectionList = (): { title: string; controls: any[] }[] => [
  { title: "Profile", controls: [{ id: "mchose.kb.profile", label: "Active profile", kind: "choice", current: 0,
    options: [{ value: 0, label: "Profile 1" }, { value: 1, label: "Profile 2" }, { value: 2, label: "Profile 3" }] },
    { id: "mchose.kb.name", label: "Profile name", kind: "text", current: "MAIN", description: "Up to 15 characters." },
    { id: "mchose.kb.deleteprofile", label: "Delete profile", kind: "choice", current: -1,
      options: [{ value: -1, label: "Choose…" }, { value: 1, label: "Profile 2" }, { value: 2, label: "Profile 3" }] },
    { id: "mchose.kb.resetprofile", label: "Reset profile", kind: "choice", current: -1,
      options: [{ value: -1, label: "Choose…" }, { value: 1, label: "Profile 2" }, { value: 2, label: "Profile 3" }] }] },
  { title: "Opposing keys", controls: [
    { id: "mchose.kb.pair.wasd-ad", label: "A / D", kind: "choice", current: -1, options: [{ value: -1, label: "Off" }, { value: 1, label: "SOCD: first key wins" }, { value: 10, label: "Rapid snap" }] }] },
  { title: "Calibration", controls: [
    { id: "mchose.kb.calibrate", label: "Calibrate keys", kind: "choice", current: -1, options: [{ value: -1, label: "Choose…" }, { value: 0, label: "Start" }] }] },
  { title: "Macros", controls: [
    { id: "mchose.kb.macro.0", label: "Macro 1", kind: "text", current: "", description: "Keys by name: +Ctrl presses, -Ctrl releases, A taps, a number waits that many ms." },
    { id: "mchose.kb.macromode.0", label: "Macro 1 plays", kind: "choice", current: 1, options: [{ value: 1, label: "Play once" }, { value: 0, label: "Repeat while held" }] }] },
  { title: "Performance", controls: [
    { id: "mchose.kb.polling", label: "Polling rate", kind: "choice", current: 8000, options: [1000, 2000, 4000, 8000].map((hz) => ({ value: hz, label: `${hz} Hz` })) },
    { id: "mchose.kb.debounce", label: "Debounce optimisation", kind: "toggle", current: true },
  ] },
  { title: "Locks", controls: [{ id: "mchose.kb.lockwin", label: "Lock the Windows key", kind: "toggle", current: false }] },
];

/** A made-up two-row board for the keyboard pages. Nothing is remembered. */
export const mockKeyboardOp = (op: string, args: any, device = "mock:kb"): unknown => {
  if (device === "mock:mchose") {
    if (op === "setLighting") Object.assign(mockMchoseLights, args);
    if (op === "keys") {
      const fields = [
        { id: "travel", name: "Actuation point", hint: "How far a key goes down before it registers.", min: 0.1, max: 3.4 },
        { id: "rtPress", name: "Rapid trigger: press", hint: "How far back down it registers again.", min: 0.02, max: 3.4 },
        { id: "rtRelease", name: "Rapid trigger: release", hint: "How far up it lets go.", min: 0.02, max: 3.4 },
        { id: "deadPress", name: "Top dead zone", hint: "Travel at the top that does not count.", min: 0, max: 0.5 },
        { id: "deadRelease", name: "Bottom dead zone", hint: "Travel at the bottom that does not count.", min: 0, max: 0.5 },
      ];
      const layer = Number.isInteger(args.layer) ? args.layer : 0;
      return {
        layer, layers: 4, layerNames: ["Windows", "Windows Fn", "Mac", "Mac Fn"], width: 5, stored: true, fields,
        categories: [{ name: "Keys", keys: [{ code: 0x100004, label: "A" }, { code: 0x100005, label: "B" }, { code: 0x100068, label: "F13" }] },
          { name: "Macros", keys: [{ code: 0x700000, label: "Macro 1" }] }, { name: "Toggle", keys: [{ code: 0xe10100, label: "Toggle Ctrl" }] }],
        modes: [{ value: 0, label: "Off" }, { value: 1, label: "Quick trigger" }, { value: 2, label: "Quick + rapid trigger" }],
        keys: mockMchoseKeys.map((k) => ({ ...k, code: mockMchoseCodes[layer]?.[k.col] ?? k.standard, label: mockMchoseLabel(mockMchoseCodes[layer]?.[k.col] ?? k.standard, k.col), actuation: mockMchoseActuation[k.col] })),
      };
    }
    if (op === "setKey") {
      (mockMchoseCodes[args.layer] ??= {})[args.col] = args.code;
      return { row: args.row, col: args.col, code: args.code, label: mockMchoseLabel(args.code, args.col) };
    }
    if (op === "setActuation") {
      return args.keys.map(([row, col]: number[]) => {
        mockMchoseActuation[col] = { ...mockMchoseActuation[col], ...args.patch };
        return { row, col, actuation: mockMchoseActuation[col] };
      });
    }
    if (op === "keyColours") return { layer: 0, layers: 1, width: 5, categories: [], keys: mockMchoseKeys };
    if (op === "setKeyColours") {
      for (const key of mockMchoseKeys) if (args.keys.includes(key.col)) key.colour = args.rgb;
      mockMchoseLights.effect = 0;
      mockMchoseLights.on = true;
      return { keys: args.keys.map((col: number) => ({ col, colour: args.rgb })), lights: mockMchoseLights };
    }
    return mockMchoseLights;
  }
  const actuation = { travel: 1.5, rtPress: 0.3, rtRelease: 0.3, deadPress: 0.2, deadRelease: 0.2 };
  const key = (row: number, col: number, x: number, w: number, code: number, label: string) =>
    ({ row, col, x, y: row, w, code, label, standard: code, standardLabel: label, actuation });
  if (op === "keys") {
    return {
      layer: args.layer, layers: 4, width: 4,
      keys: [key(0, 0, 0, 1, 20, "Q"), key(0, 1, 1, 1, 26, "W"), key(0, 2, 2, 2, 8, "E"), key(1, 0, 0, 4, 44, "Space")],
      categories: [{ name: "Keys", keys: [{ code: 4, label: "A" }, { code: 5, label: "B" }] }],
    };
  }
  if (op === "setActuation") return args.keys.map(([row, col]: number[]) => ({ row, col, actuation: { ...actuation, ...args.patch } }));
  if (op === "setKey") return { row: args.row, col: args.col, code: args.code, label: args.code === 4 ? "A" : "B" };
  if (op === "lighting") return { on: true, effect: 1, brightness: 80, speed: 40, colour: 7, palette: [[255, 0, 0], [0, 255, 0]] };
  if (op === "setLighting") return { ...args, palette: [[255, 0, 0], [0, 255, 0]] };
  return true;
};

/** A slow press and release on each button, for looking at the travel graph. */
export const mockDepths = () => {
  const now = Date.now();
  const press = (offset: number) => Math.max(0, Math.sin(now / 400 + offset)) * 100;
  return [{ ageMs: 0, depths: [press(0), press(2)] }];
};

export const mockBrand = (key: string) => (key === "mock:x3" || key === "mock:g502x" ? "Logitech" : key === "mock:mag" ? "Lamzu" : "Finalmouse");

export const mockStatus = (key: string) => (key === "mock:x3" ? mockX3() : key === "mock:g502x" ? mockG502X() : key === "mock:mag" ? mockMag() : key === "mock:ulx" ? mockUlx() : mockSlx());

// Ultralight X as FinalmouseHidClient.readStatus() reports it: the whole
// polling ladder and Motion Sync are adjustable, lift-off is the legacy 1/2 mm
// pair, and none of the SLX-only click/TMR/PAW/profile fields are present.
const mockUlx = () => ({
  brand: "Finalmouse",
  name: "Finalmouse UltralightX",
  ui: { family: "finalmouse-ulx", defaultDisplayName: "Finalmouse UltralightX", hideUnsupportedPollingRates: true, forceShowBattery: true },
  batteryPercent: 91,
  batteryVoltageMv: 4080,
  batteryState: "Discharging",
  dpi: 1600,
  pollingRateHz: 2000,
  supportedPollingRates: [500, 1000, 2000, 4000, 8000],
  activeProfile: null,
  unitId: "ULX-0A1B2C3D",
  connectionType: "Wireless",
  connectionDetail: "2.4 GHz receiver · -52 dBm",
  motionSync: true,
  signalStrength: 3,
  liftOffDistance: "Medium",
  supportedLiftOffDistances: ["Medium", "High"],
  liftOffScale: null,
  finalmouseIsSlx: false,
  finalmouseDongleLedMode: 1,
  finalmouseTournamentScrollMode: 0,
  finalmouseTournamentScrollTimeoutMs: 500,
  firmware: ["Mouse 1.0.8", "Dongle RF 1.0.3", "Dongle USB 1.0.5"],
});

// A Hall-effect mouse as the Lamzu driver reports it: per-button trigger and
// release travel, rapid trigger in ms with no switch of its own, selectable
// switch type, and a sensor angle.
const mockMag = () => ({
  brand: "Lamzu",
  name: "Magnetic mouse",
  batteryPercent: 77,
  batteryState: "Discharging",
  connectionType: "Wireless",
  dpi: 1600,
  pollingRateHz: 1000,
  supportedPollingRates: [500, 1000, 2000, 4000],
  activeProfile: 1,
  angleTuning: 5,
  mockAngleTuningWritable: true,
  keychronMouse: { dynamicDpi: { enabled: false, mode: 0, points: [0, 10, 20, 50, 80].map((speed) => ({ speed, gain: 16 })) } },
  dpiStages: [400, 800, 1600, 3200],
  dpiStagesY: [400, 800, 1600, 3200],
  dpiStageColors: ["#ff0000", "#00ff00", "#0000ff", "#ffff00"],
  activeDpiStage: 2,
  ui: { dpiStageEditor: { maxStages: 6, countEditable: true, minDpi: 50, maxDpi: 30000, stepDpi: 50 } },
  magneticButtons: {
    buttons: [
      { switchType: "magnetic", triggerPoint: 3, releasePoint: 3, rapidTrigger: 4, rapidTriggerEnabled: true },
      { switchType: "magnetic", triggerPoint: 5, releasePoint: null, rapidTrigger: null, rapidTriggerEnabled: false },
    ],
    triggerPointRange: { min: 1, max: 10 },
    liveDepth: true,
    releasePointRange: { min: 1, max: 10 },
    rapidTriggerRange: { min: 1, max: 15 },
    rapidTriggerUnit: "ms",
    rapidTriggerSwitch: false,
    canChooseSwitchType: true,
    calibration: "calibrated",
  },
});

const mockX3 = () => ({
  brand: "Logitech",
  name: "PRO X 3 Superstrike",
  batteryPercent: 64,
  batteryState: "Discharging",
  connectionType: "Wireless",
  dpi: 1600,
  pollingRateHz: 4000,
  supportedPollingRates: [125, 250, 500, 1000, 2000, 4000, 8000],
  firmware: ["MPM 4.1.18", "BL1 3.0.4"],
  unitId: "3EC2C515",
  supportsSeparateDpiAxes: false,
  liftOffDistance: "Low",
  supportedLiftOffDistances: ["Low", "Medium", "High"],
  gamingSurfaceMode: "Auto",
  deviceMode: "Onboard",
  onboardProfileFormat: { supported: true, id: 8, formatId: 8, writable: true },
  activeProfile: 1,
  analogButtonTuning: {
    maxActuation: 10,
    maxRapidTrigger: 5,
    maxHaptics: 5,
    buttons: [
      { actuation: 5, rapidTrigger: 2, haptics: 3, rapidTriggerEnabled: false },
      { actuation: 5, rapidTrigger: 2, haptics: 3, rapidTriggerEnabled: true },
    ],
  },
});

const mockStrip = (zone: string, modes: string[], extra = {}) => ({
  zone, modes, mode: null, color: "#00ff00", color2: null, colorModes: modes.filter((mode) => mode === "Static" || mode === "Breathing single"), dualColorModes: [],
  reactiveModes: modes.filter((mode) => mode !== "Off" && mode !== "Static"), speeds: [1000, 2000, 3000, 5000, 10000], speed: 5000, writeOnly: true, ...extra,
});

const mockG502X = () => {
  const strip = mockStrip("Combined", ["Off", "Static", "Cycling", "Wave", "Breathing single"], { mode: "Static", color: "#ff00d8" });
  const leds = Array.from({ length: 8 }, (_, i) => mockStrip(`LED ${i + 1}`, ["Off", "Static"], { hardwareZoneId: i + 1 }));
  return { ...mockX3(), name: "G502 X PLUS", pollingRateHz: 1000, supportedPollingRates: [125, 250, 500, 1000], analogButtonTuning: undefined, lighting: strip, lightingZones: [strip, ...leds] };
};

const mockSlx = () => ({
  brand: "Finalmouse",
  name: "Starlight X",
  batteryPercent: 82,
  batteryState: "Discharging",
  connectionType: "Wireless",
  dpi: 800,
  pollingRateHz: 1000,
  // PerfectPolling: fixed rate, nothing selectable (as the real driver reports it).
  supportedPollingRates: [] as number[],
  ui: { family: "finalmouse-slx", hideUnsupportedPollingRates: true, forceShowBattery: true, pollingReadOnly: true, hideMotionSync: true },
  finalmouseIsSlx: true,
  finalmouseDongleLedMode: 1,
  finalmouseClickModeL: 1,
  finalmouseClickModeR: 0,
  finalmouseClickReleaseL: 0,
  finalmouseClickReleaseR: 2,
  finalmouseTmrThrL: 15,
  finalmouseTmrThrR: 20,
  finalmouseTmrHystL: 200,
  finalmouseTmrHystR: 180,
  finalmouseTmrMspL: 420,
  finalmouseTmrMspR: 435,
  finalmousePawLodMm: 1.1,
  finalmousePawLodCustom: true,
  finalmouseProfileCount: 4,
  finalmouseProfileActive: 1,
  finalmouseProfileEnabledMask: 0b0111,
  finalmouseProfileNames: { 0: "FPS", 1: "Desktop", 2: "Tarkov" },
});

/** Stored profiles of the fake Superstrike, so the Profiles and Buttons tabs have something to show. */
let mockCurrent = 1;
let mockMode = "Onboard";
const actions = ["Left click", "Right click", "Middle click", "Back", "Keyboard: Ctrl+C"];
const g502XActions = ["Left click", "Right click", "Middle click", "Back", "DPI Shift", "Forward", "Tilt left", "Tilt right", "Cycle profiles", "Next DPI", "Previous DPI"];
export const mockOnboard = (allActions: string[], key = "mock:x3") => ({
  profiles: [1, 2, 3].map((sector) => ({
    sector,
    enabled: true,
    isCurrent: sector === mockCurrent,
    name: ["Default", "Valorant", "Desktop"][sector - 1],
    dpiStages: [{ dpi: 400 }, { dpi: 800 }, { dpi: 1600 }, { dpi: 3200 }],
    defaultDpiIndex: 2,
    reportRateWireless: key === "mock:g502x" ? 1000 : [4000, 8000, 1000][sector - 1],
    reportRateWired: key === "mock:g502x" ? 1000 : 8000,
    buttonAssignments: (key === "mock:g502x" ? g502XActions : actions).map((action) => ({ layer: "primary", button: 0, action })),
    gShiftAssignments: (key === "mock:g502x" ? g502XActions : actions).map((_, button) => ({ layer: "g-shift", button, action: button === 3 ? "Keyboard: Alt+Tab" : "Disabled" })),
  })),
  actions: allActions,
});
export const mockOnboardAction = (action: string, value: any) => {
  if (action === "useProfile") { mockCurrent = Number(value); mockMode = "Onboard"; } else mockMode = value;
  return value;
};
