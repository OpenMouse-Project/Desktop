import assert from "node:assert/strict";
import test from "node:test";

import { viaWantedCode } from "./keyboard-via";

const via = { protocolVersion: 12, layerCount: 4 };

test("a key picked with a hold layer or modifier becomes a layer tap or mod tap", () => {
  assert.equal(viaWantedCode({ code: 4 }, via), 0x0004);
  assert.equal(viaWantedCode({ code: 4, hold: { layer: 1 } }, via), 0x4104);
  assert.equal(viaWantedCode({ code: 4, hold: { mods: 0x01 } }, via), 0x2104);
  assert.equal(viaWantedCode({ code: 4, hold: { mods: 0x12 } }, via), 0x3204);
  assert.equal(viaWantedCode({ code: 4, hold: { mods: 0x01 } }, { ...via, protocolVersion: 9 }), 0x6104);
});

test("a typed keycode is read the way VIA writes it", () => {
  assert.equal(viaWantedCode({ text: "LT(1,KC_A)" }, via), 0x4104);
  assert.equal(viaWantedCode({ text: "MT(MOD_LCTL,KC_A)" }, via), 0x2104);
  assert.equal(viaWantedCode({ text: "LCTL(KC_A)" }, via), 0x0104);
  assert.equal(viaWantedCode({ text: "0x4104" }, via), 0x4104);
});

test("keycodes the keyboard cannot use are refused", () => {
  assert.throws(() => viaWantedCode({ text: "LT(banana)" }, via), /not a keycode/);
  assert.throws(() => viaWantedCode({ text: "LT(7,KC_A)" }, via), /doesn't have that layer/);
  assert.throws(() => viaWantedCode({ code: 4, hold: { layer: 4 } }, via), /doesn't have that layer/);
  assert.throws(() => viaWantedCode({ code: 0x5101, hold: { layer: 1 } }, via), /Only ordinary keys/);
  assert.throws(() => viaWantedCode({ code: 1, hold: { layer: 1 } }, via), /Only ordinary keys/);
});
