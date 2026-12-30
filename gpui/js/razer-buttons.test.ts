import assert from "node:assert/strict";
import test from "node:test";

import { razerDecodeAction, razerEncodeAction, razerFormatAction, razerKeyLabel } from "@openmouse/protocol/razer";

import { describeControls } from "./controls";
import { NUMPAD } from "./keys";
import { moreControls } from "./more-controls";

/** A Naga X side button as `readLayoutButtonActions` reports it after a remap to right click. */
const remapped = {
  driverName: "RazerHidClient",
  methods: ["setButtonAction"],
  razerLayoutButtons: [{ control: { id: 0x40, label: "Side Button 1" }, action: { kind: "mouse", button: 2 }, label: "Right Click" }],
};

test("a remapped MMO side button can be given its factory key back", () => {
  const options = moreControls(remapped, {}).buttons[0]!.controls[0]!.options!;
  const keys = options.filter((o) => String(o.value).startsWith("keyboard:0:"));
  // What the mouse calls each written key is what the option promises.
  const written = keys.map(({ value }) => {
    const usage = Number(String(value).split(":")[2]);
    const bytes = razerEncodeAction({ kind: "keyboard", mods: 0, usage });
    return razerFormatAction(razerDecodeAction(Uint8Array.from([1, 0x40, 0, ...bytes])));
  });
  for (const key of [..."1234567890", "Minus", "Equals", "Numpad 1", "Numpad 9", "Numpad 0", "Numpad +", "Numpad ."]) {
    assert.ok(written.includes(key), `${key} is not offered`);
  }
  assert.equal(new Set(options.map((o) => o.value)).size, options.length, "two options share a value");
});

test("a numpad key on an older Razer mouse is offered and shows as the picked one", () => {
  for (const { name, usage } of NUMPAD) {
    const status = (mods: number) => ({
      driverName: "RazerHidClient",
      methods: ["setKeyboardMapping"],
      razerButtonControls: ["back"],
      razerButtonMappings: { back: razerKeyLabel({ kind: "keyboard", mods, usage }) },
    });
    const choice = (mods: number) => describeControls("Razer", status(mods), {} as any).buttons.flatMap((section) => section.controls).find((c) => c.id.endsWith(".back") && c.options)!;
    assert.equal(choice(0).current, `key:0:${usage}`, name);
    assert.equal(choice(1).options!.find((o) => o.value === choice(1).current)?.label, `Keyboard: Ctrl+${name}`);
  }
});
