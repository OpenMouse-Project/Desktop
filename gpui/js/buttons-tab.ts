// Everything about the buttons and the wheel belongs on the Buttons tab,
// whichever part of the app builds the control. This moves them there from the
// Performance and Advanced tabs and puts the tab in a steady order: what each
// button does, how it clicks, then the wheel.

import type { Control, Section } from "./controls";

export type DeviceTabs = { performance: Section[]; buttons: Section[]; advanced: Section[] };

/** Generic settings (`gen.set/<field>/…`) that are about the wheel or a switch. */
const WHEEL_FIELDS = ["wheelMode", "smartShiftThreshold", "hiResScroll", "invertScroll", "thumbWheelInverted", "scrollDirection"];
const SWITCH_FIELDS = ["lightforceSwitchMode", "hapticEnabled", "hapticIntensity", "hapticBatterySaving", "buttonCombination"];

type Group = "remap" | "magnetic" | "click" | "wheel" | "keys";
const ORDER: Group[] = ["remap", "magnetic", "click", "wheel", "keys"];

const RULES: [RegExp, Group][] = [
  [/^(mag|hits)\./, "magnetic"],
  [/^slx\.(link|mode|rel|thr|rt|info\.msp)|^x\.fm\.msp\./, "magnetic"],
  [/^(pulsar\.wheel|fm\.scroll|x\.hit\.scroll|x\.razer\.scroll)/, "wheel"],
  [new RegExp(`^gen\\.set/(${WHEEL_FIELDS.join("|")})/`), "wheel"],
  [/^(perf\.debounce|perf\.primaryButton|lf\.(debounce|guard|bottom|buttonRate)|egg\.(slamclick|spdt)|x\.ot\.slamClick)/, "click"],
  [/^(nin\.(hyperclick|slamclick)|x\.hit\.(spdt|time)|atk\.antiMistouch|incott\.fire|x\.ss\.button6|x\.lg\.force\.)/, "click"],
  [new RegExp(`^gen\\.set/(${SWITCH_FIELDS.join("|")})/`), "click"],
  [/^(keychron\.(pair|hold)|x\.nape\.(edit|orientation|key|wheel))/, "keys"],
];

const groupOf = (control: Control): Group | null => RULES.find(([rule]) => rule.test(control.id))?.[1] ?? null;

/** Names for controls that leave a catch-all section behind. */
const RENAMED: Record<string, string> = { "More settings": "Clicking" };
const WHEEL_TITLE = "Scroll wheel";

export function gatherButtons(tabs: DeviceTabs): DeviceTabs {
  const moved: { group: Group; title: string; control: Control }[] = [];
  const sift = (sections: Section[]) =>
    sections
      .map((section) => ({
        ...section,
        controls: section.controls.filter((control) => {
          const group = groupOf(control);
          if (!group) return true;
          const title = group === "wheel" ? WHEEL_TITLE : RENAMED[section.title] ?? section.title;
          moved.push({ group, title, control });
          return false;
        }),
      }))
      .filter((section) => section.controls.length > 0);
  const performance = sift(tabs.performance);
  const advanced = sift(tabs.advanced);

  // What was already on the tab is remapping, unless a rule says otherwise.
  const kept = sift(tabs.buttons);
  const placed: { group: Group; title: string; control: Control }[] = [
    ...kept.flatMap((s) => s.controls.map((control) => ({ group: "remap" as Group, title: s.title, control }))),
    ...moved,
  ];
  const buttons: Section[] = [];
  for (const group of ORDER) {
    for (const item of placed.filter((p) => p.group === group)) {
      const section = buttons.find((s) => s.title === item.title);
      if (section) section.controls.push(item.control);
      else buttons.push({ title: item.title, controls: [item.control] });
    }
  }
  return { performance, buttons, advanced };
}
