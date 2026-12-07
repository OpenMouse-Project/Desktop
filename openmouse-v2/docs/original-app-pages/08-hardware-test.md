# Hardware Test Page (`/test`) — Specification & Feature-Parity Gap Analysis

> **Target Output Path**: `/home/marvin/codes/Desktop/openmouse-v2/docs/original-app-pages/08-hardware-test.md`  
> **Source App**: Original OpenMouse (`/home/marvin/codes/Desktop/openmouse/`)  
> **Target App**: OpenMouse v2 (`/home/marvin/codes/Desktop/openmouse-v2/`, using `rune` / `rune-kit`)

---

## 1. Page Overview & Entry Points

### Exact Purpose
The **Hardware Test Page (`/test`)** in the original OpenMouse web app is the automated driver-verification suite run on a connected mouse. It serves as the definitive certification evidence used to promote a test-needed model to fully supported status on the [Supported Devices](https://control.openmouse.app/supported) page. Rather than relying on anecdotal user reports, running the Hardware Test suite executes a strict read, write, round-trip verify, polling sampling, and safe-restore sequence, outputting a structured JSON verification report (`HardwareTestReport`) that users can download and submit via Discord.

### Live `v2.0.052` Observations vs Local Source
- **Navigation & Access**: Accessible via the main navigation sidebar (`/test` route) or direct link shortcuts from device overview cards when a mouse is flagged as needing driver verification.
- **Conceptual Distinction**: 
  - **v1 Hardware Test (`HardwareTestPage.tsx`)**: A sequential, automated **write-verify-restore diagnostic suite** that interacts with device EEPROM/flash registers to verify driver compliance, sampling stability, and protocol round-trip integrity.
  - **v2 Hardware Lab (`lab.rs`)**: An interactive, real-time telemetry lab featuring a polling rate oscilloscope (`lab_polling.rs`), switch debounce/double-click detector histogram (`lab_switches.rs`), and a DPI calibrator (`lab_calibrator.rs`). Note that v2's Lab is purely observational and interactive, whereas v1's Hardware Test is a rigorous compliance testing harness.

---

## 2. Visual Layout & Hierarchy

The `HardwareTestPage` UI adapts across four distinct lifecycle states:

1. **Idle / No Device**: Prompts the user to connect a compatible WebHID or OpenMouse Bridge device. Displays the "Connect Device" button and an explanatory card detailing the certification purpose.
2. **Ready**: Displays a connected device card (brand, name, firmware, transport, battery), the primary **"Start test"** action button, and a disabled **"Download log"** button.
3. **Running**: Renders a live step-by-step checklist (`TestStage` items transitioning from `running` to `pass`/`fail`/`skip`), a determinate 5-second progress bar during polling rate sampling with a live Hz readout (`rollingLiveHz`), and status badges.
4. **Completed (Pass / Fail / Aborted)**: Shows the final composite verdict badge (`PASS`, `FAIL`, or `INCOMPLETE`), expandable step logs with detailed diagnostics, an enabled **"Download log"** button (`.json`), a Discord submission link, and privacy/redaction guarantees.

### ASCII Layout Diagram

```text
┌────────────────────────────────────────────────────────────────────────┐
│ OpenMouse Control Panel                                   v2.0.052     │
├────────────────────────────────────────────────────────────────────────┤
│ ◄ Back to Overview          Hardware Test & Verification Suite         │
├────────────────────────────────────────────────────────────────────────┤
│ [ Connected Device Card ]                                              │
│   Razer DeathAdder V3 Pro (WebHID) · FW: v1.02 · Battery: 84% [990Hz]  │
├────────────────────────────────────────────────────────────────────────┤
│ [ ▶ Start test ]                     [ ⬇ Download log (Disabled) ]    │
├────────────────────────────────────────────────────────────────────────┤
│ Test Progress:                                                         │
│   ✓ Test started                                                       │
│   ✓ Device connection & WebHID interface check                         │
│   ✓ Driver family & capability read-back                               │
│   ⊙ Polling rate sampling (5,000ms active capture)                     │
│       └─ Live Readout: 1,000 Hz (Stable: 98.4%, Jitter: 1.2%, Drop: 0) │
│   ○ EEPROM flash write-verify round-trip (DPI, Poll, LOD)              │
├────────────────────────────────────────────────────────────────────────┤
│ Supported Devices Crosscheck:                                          │
│   Status: QUALIFIED for promotion to "Supported"                       │
└────────────────────────────────────────────────────────────────────────┘
```

---

## 3. Complete Controls & Interactions Inventory

| Component / Action | Target / Handler | State / Condition | Description |
| :--- | :--- | :--- | :--- |
| **Connect Device** | `connectDevice()` | Idle state | Opens browser WebHID / Bridge selector to attach target mouse. |
| **Start Test** | `startTest()` | Ready state | Initializes test sequence, locks baseline snapshot, and resets stage list. |
| **Abort / Stop Test** | `endTest()` | Running state | Gracefully halts active test legs and triggers safety restoration of original settings. |
| **Download Log** | `downloadReport()` | Completed state | Generates and downloads `[device-name]hardwaretest.json` report blob. |
| **Brand-Specific Checks** | `brandChecks(info)` | Automatic stage | Executes vendor-specific compliance assertions (`hardware-brand-checks.ts`). |
| **Polling Rate Sample** | `computeResults()` | Interactive stage | Captures `pointermove` coalesced events over 5,000ms, calculates avg/peak Hz, jitter, and dropouts. |
| **Flash Round-Trip** | `runFlashLeg()` | Flash write stage | Safely modifies DPI, polling rate, and LOD, verifies read-back, and guarantees restoration. |

---

## 4. Modals, Popovers & Sub-Flows

### Test Suite Execution State Machine
1. **Initialization (`start`)**: Captures baseline snapshot (`control.getSnapshot()`), validates active device ownership, and checks X11 settings if applicable (`loadX11Settings()`).
2. **Automatic Read-Back Checks (`check`)**: Validates connection, WebHID interfaces (`hidInterfacesSummary`), firmware versions, battery status, and driver capabilities.
3. **Brand Compliance Checks**: Runs vendor-specific validation rules (`hardware-brand-checks.ts`).
4. **Interactive Polling Sampling (`sampling`)**: 
   - Attaches window `pointermove` listener (utilizing `getCoalescedEvents()`).
   - Measures inter-packet intervals (`delta` in ms, filtered to `0.05ms – 1000ms`).
   - Updates determinate progress bar over 5,000 ms and live Hz readout (`rollingLiveHz`).
   - Computes final stability percentage, jitter, and dropouts (`computeResults`).
5. **Flash Write Round-Trip (`flash`)**:
   - Validates that no unapplied draft changes or pending settings exist.
   - **Step A (DPI)**: Writes alternate DPI target $\rightarrow$ reads back via device status $\rightarrow$ asserts match $\rightarrow$ restores original DPI (`force: true`).
   - **Step B (Polling Rate)**: Writes alternate polling rate target $\rightarrow$ reads back $\rightarrow$ asserts match $\rightarrow$ restores original rate.
   - **Step C (Lift-Off Distance)**: Writes alternate LOD target $\rightarrow$ reads back $\rightarrow$ asserts match $\rightarrow$ restores original LOD.
6. **Failure & Abort Recovery (`stopReason`)**: If device disconnects or user cancels, execution halts immediately; pending write legs trigger emergency state restoration to prevent leaving device in modified test state.
7. **Report Generation & Community Verification**: Assembles `HardwareTestReport` JSON, runs `crosscheckSupportedDevices`, enables **Download log**, and provides a direct Discord submission link (`DISCORD_URL`).

---

## 5. State, Data Model & Persistence

### Key Source Files & Symbols
- `src/features/hardware-test/HardwareTestPage.tsx`: Main React component managing lifecycle, stage progression, and canvas/sampling event loops.
- `src/features/hardware-test/hardware-test-report.ts`: Defines `HardwareTestReport`, `HardwareDeviceInfo`, `HardwareTestResult`, and report formatting helpers.
- `src/features/hardware-test/polling-stats.ts`: Implements `computeResults()`, `rollingLiveHz()`, and stability/jitter scoring algorithms.
- `src/features/hardware-test/hardware-brand-checks.ts`: Vendor-specific test assertions.
- `src/features/hardware-test/supported-devices-crosscheck.ts`: Cross-checks test run against mirrored supported devices database.

### Report JSON Schema (`HardwareTestReport`)
```ts
export interface HardwareTestReport {
  device: HardwareDeviceInfo;
  results: HardwareTestResult[];
  verdict: "pass" | "fail" | "incomplete";
  durationMs: number;
  runAt: string; // ISO timestamp
  build: string; // e.g. "v2.0.052"
  supportedPage?: SupportedDevicesCrosscheck | null;
}
```

### Polling Statistics Math (`polling-stats.ts`)
- **Average Hz**: $\text{avgHz} = \frac{\text{filtered.length} \times 1000}{\sum \text{intervals}}$
- **Stability %**: Percentage of intervals falling within $\pm 50\%$ of the median interval ($\text{medianInterval} \pm \text{tolerance}$).
- **Jitter**: $\text{jitter} = \text{round}(\max(0, 100 - \text{stability}) \times 10) / 10$
- **Dropouts**: Count of intervals where $\text{ms} > \text{medianInterval} \times 2.5$.

---

## 6. OpenMouse v2 Feature Parity Gap Analysis

### Side-by-Side Comparison: v1 Hardware Test vs. v2 Hardware Lab

| Capability / Feature | Original OpenMouse (`v1`) | OpenMouse v2 (`rune` / `rune-kit`) | Status / Gap |
| :--- | :--- | :--- | :--- |
| **Real-time Polling Telemetry** | Basic 5s rolling live Hz readout (`polling-stats.ts`) | Advanced Polling Oscilloscope (`lab_polling.rs`) | **v2 Exceeds v1** (Interactive canvas graph) |
| **Switch Bounce / Double-Click** | Not present | Switch Debounce Histogram (`lab_switches.rs`) | **v2 Exceeds v1** (Advanced telemetry) |
| **DPI Calibration** | Not present | Interactive DPI Calibrator (`lab_calibrator.rs`) | **v2 Exceeds v1** (Physical travel calibration) |
| **Automated Write-Verify Suite** | Full EEPROM flash round-trip test (`HardwareTestPage.tsx`) | Missing | **Critical Gap in v2** (No automated verification harness) |
| **Brand Compliance Checks** | `hardware-brand-checks.ts` | Missing | **Gap in v2** |
| **Supported Devices Crosscheck** | `supported-devices-crosscheck.ts` | Missing | **Gap in v2** |
| **Structured JSON Report Export** | `hardware-test-report.ts` (`.json` download) | Missing | **Gap in v2** |

### Concrete Recommendation & Implementation Checklist for v2

To achieve complete feature parity and maintain the hardware promotion pipeline in `openmouse-v2`:
1. **Port Hardware Test Harness**: Implement a `lab_verification.rs` module `(proposed new module)` in `crates/openmouse-ui/src/view/` mirroring `HardwareTestPage.tsx` logic.
2. **Implement Safe EEPROM Write-Verify-Restore**: Enforce transaction safety with automatic rollback on cancel/disconnect.
3. **Structured Report Exporter**: Add JSON report serialization matching `HardwareTestReport` schema for community Discord verification and submission.
4. **Supported Devices Cross-Check**: Integrate `supported-devices-crosscheck` logic to qualify connected devices directly within the UI.
