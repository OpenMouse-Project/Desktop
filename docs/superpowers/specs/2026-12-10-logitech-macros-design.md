# Logitech macros in Desktop

Date: 2026-12-10. Status: draft for approval.

## Why

Logitech owners expect macros the way G HUB and Options+ give them. Desktop already has a macro editor (Buttons tab, `gpui/src/app/macro_panel.rs` + `gpui/js/macros.ts`), but Logitech is not one of its brands. The user wants to test macros on Logitech mice now.

## What the user decided

- **Device tab:** the normal macro editor works for every Logitech mouse.
  - If the mouse can store macros (onboard profiles with macro storage, `macroFormatId != 0`), saving writes the macro into the onboard profile. It then works without Desktop.
  - If it cannot, Desktop keeps the macro and takes the button over itself whenever Desktop is running, and plays the macro.
- **Game profiles:** a game profile can carry button macros. While that game runs, Desktop takes those buttons over (also on onboard-capable mice) and plays them; when the game ends the buttons are handed back and any device tab macro applies again.
- **Playback modes (option B):** a macro Desktop plays has a mode: play once, repeat while held, or toggle. Onboard macros stay plain replay (the mouse runs them).
- **Approach 1:** Desktop does it all by itself. No Bridge involvement.

## Goals

- Record, save, and play macros on Logitech mice from the device tab and from game profiles.
- Buttons are never left dead: anything Desktop takes over is handed back when its reason ends (game exit, Desktop quit, macro removed).
- Works on Windows first (the user tests there); macOS and Linux key pressing is ported in the same change but only type-checked.

## Non-goals

- Text typing, app launching, mouse clicks or mouse movement inside macros (option C, later).
- Bridge playing macros, or sharing code between Bridge and Desktop.
- Other brands' macros (they keep the existing editor paths).
- Logitech keyboards.

## Anti-goals

- A save button that looks like it worked but does nothing on a mouse that cannot store macros.
- A button that stays taken over after Desktop or the game is gone (except the crash case below, which has a manual fix).
- Erasing other onboard macros or profile data the user did not touch.

## How it works

### Which path a mouse takes

| Mouse | Device tab macro | Game profile macro |
| --- | --- | --- |
| Onboard profiles with macro storage (G502, G Pro and similar) | written to the onboard profile | Desktop takes over via Host mode + button listener |
| Divertable buttons via 0x1B04 (MX, Lift, newer G and office mice) | Desktop takes over via 0x1B04 diversion | Desktop takes over via 0x1B04 diversion |
| Neither | editor explains macros are not possible on this mouse | same |

A mouse that has onboard storage uses onboard for the device tab and Host mode Back/Forward in game profiles. 0x1B04 diversion on such a mouse is left out: its stored button rows have no known mapping to 0x1B04 control ids, so the game profile editor could not offer a macro on any row.

Host mode limit (from Bridge's `src/buttons.rs`): in Host mode a G mouse stops sending only its side buttons as clicks; other buttons keep their normal action. So Host mode take-over only offers the side buttons. Onboard writes go to the active onboard profile only.

### mouse-protocol (new, small)

- `divertButtons(controlIds)` on the HID++ client: sets the 0x1B04 temporary divert flag for each control and confirms it by reading reporting back. Temporary only, never persistent divert, so a power cycle or reconnect also frees the button.
- Diverted-button notifications: 0x1B04 event 0 (`divertedButtonsEvent`, up to four held control ids) routed to listeners, same pattern as the existing `onButtonChange` for the Host mode listener. Expose press and release per control.
- `clearButtonDiversion()` already exists and is the release path.
- The onboard path needs no protocol change: `writeActiveProfile({ buttonMacros })` already writes macro sectors and the button assignment, with rollback.

### Desktop: device tab

- `gpui/js/macros.ts` gains a Logitech brand entry. `panel()` reports per mouse: onboard storage (with slot/button choices and step limit from the sector size) or take-over (buttons from 0x1B04 `readButtons()` that are divertable). Its `note` says which one: "Stored on the mouse" or "Plays while OpenMouse is running".
- Onboard write: map the editor's press/release steps to `LogitechMacroStep` chords (key + modifier mask + delay before), call `writeActiveProfile({ buttonMacros })`. Steps that cannot be expressed as chords (a key held across another key's press, mouse buttons) are refused in the editor with a clear message.
- Take-over macros: saved in Desktop's config next to game profiles (new file `logitech-macros.json` in `<config_dir>/openmouse/`, keyed by device id then control id), with steps and mode.
- The editor gains a mode picker (once / repeat while held / toggle), shown only for take-over macros.

### Desktop: game profiles

- `GameProfile` (`gpui/src/profiles.rs`, `gpui/js/lib/game-profiles.ts`) gains `button_macros`: control id or button number to `{ steps, mode }`.
- When the game watcher activates a profile with button macros, the macro runner takes those buttons over; on game exit it releases them and re-applies device tab take-overs.

### Desktop: macro runner (new)

- Lives in the Rust app and runs while Desktop runs (the tray keeps it alive with the window closed).
- Keeps one HID++ session per taken-over mouse open through the existing JS client in QuickJS, starts the right take-over (0x1B04 divert or Host mode + `startButtonListener`), and receives press/release events.
- Plays steps with a key injector ported from Bridge's `src/buttons.rs` family (Windows `SendInput`, macOS `CGEvent`, Linux uinput), copied, not shared.
- Modes: once (play on press), repeat while held (loop until release, a release mid-macro finishes the current pass then stops), toggle (press starts looping, next press stops).
- Releases on: game exit, macro deleted, mouse disconnected, Desktop quit (tray Quit and window close-to-quit). On release it presses up any key it still holds.
- Coexists with the HID open lock (`js/native-hid/hid-open-lock.ts`) so settings writes from the UI and the runner do not fight over the receiver.

### Crash case

If Desktop crashes, a diverted button stays diverted until the mouse reconnects or power cycles (temporary divert), and a Host mode mouse stays in Host mode. The existing "restore buttons" control (`more-controls.ts`, `clearButtonDiversion`) fixes diversion; Desktop also clears stale diversion and returns Host mode to Onboard at start for mice with no take-over macros.

## Approaches considered

1. **Desktop does it itself (picked).** Works for any Desktop user without Bridge; costs porting Bridge's key pressing.
2. Desktop edits, Bridge plays. Less new code, but many Desktop users do not run Bridge, and both apps would open the same receiver.
3. Shared crate for key pressing. Cleaner on paper, but Bridge and Desktop are separate repos, so every change lands twice.

## Testing

- mouse-protocol: unit tests for divert/notification encoding and decoding with a fake device.
- Desktop: unit tests for step-to-chord conversion, the mode state machine (once/hold/toggle with presses and releases in every order), and release-on-exit bookkeeping.
- Hardware: the user tests on Windows with a local dev build (no CI artifacts, no merge or release for testing).

## Left to the builder

- Exact config file shape and where the runner's state lives in `app.rs`.
- How the editor shows a button that a game profile currently has taken over.
- Repeat pacing: a pass's own delays only, plus the last step's delay before looping (builder's call).

## Calls I made (not discussed)

- Temporary divert only, never persistent.
- Take-over macros stored in a new `logitech-macros.json`, not in the game profiles file.
- Steps that do not fit onboard chords are refused rather than silently rewritten.
- Device tab and game profile macros on the same button: the game profile wins while the game runs.
- Windows first; macOS/Linux injector ported but untested.

## macOS and Linux (untested, 2026-12-10)

Built and compile-checked only; nobody has run them yet.

- macOS: keys are pressed with CGEventPost; Toggle trigger keys are watched with a CGEventTap. Both need Accessibility access, which the Macro tab asks for and explains. macOS has no F21-F24, so the toggle key pool there is F13-F20 (8 keys).
- Linux: keys are pressed through a uinput virtual keyboard ("OpenMouse macro keyboard"). Toggle trigger keys are read by grabbing the keyboard-side event node of a Logitech USB device that has a mouse interface; every other key on it is passed on through the virtual keyboard. The udev rule now also opens /dev/uinput and those event nodes; Fix permissions shows when macros are set and /dev/uinput is closed.

Test checklist per OS: a No repeat macro on the mouse; a Toggle on the mouse (starts and stops, the F-key never reaches other apps); an app-played macro on an MX-style mouse; a game-profile macro on Back/Forward; macOS first-run Accessibility prompt; Linux Fix permissions then a macro without re-login.
