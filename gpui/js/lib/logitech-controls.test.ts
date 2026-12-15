import assert from "node:assert/strict";
import test from "node:test";

import { DPI_PRESETS, presetsOnGrid } from "./logitech-controls";

test("presetsOnGrid keeps only presets the driver's list can hold", () => {
  const bytech = [400, 800, 1200, 1600, 2400, 3200, 6400, 12000, 26000, 42000];
  assert.deepEqual(presetsOnGrid(DPI_PRESETS, bytech), [400, 800, 1600, 3200, 6400]);
  assert.deepEqual(presetsOnGrid([400, 800, 1600, 3200, 6400, 12800, 22000], [400, 800, 1600, 3200, 6400, 12000]), [400, 800, 1600, 3200, 6400, 12000]);
});

test("presetsOnGrid snaps onto an uneven grid without repeats", () => {
  const g402 = Array.from({ length: 46 }, (_, step) => 252 + step * 84);
  assert.deepEqual(presetsOnGrid(DPI_PRESETS, g402), [420, 840, 1596, 3192]);
  assert.deepEqual(presetsOnGrid([1500, 1510], [1500]), [1500]);
});

test("presetsOnGrid leaves the presets alone without a list", () => {
  assert.deepEqual(presetsOnGrid(DPI_PRESETS, []), DPI_PRESETS);
});
