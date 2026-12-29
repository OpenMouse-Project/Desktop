import assert from "node:assert/strict";
import test from "node:test";
import { TauriHidDevice, type HidInterfaceInfo } from "./native-hid/tauri-hid-device";

test("input routes follow open listeners and share a physical receiver", async (t) => {
  const host = (globalThis as any).__host;
  t.after(() => { (globalThis as any).__host = host; });
  let routes: string[][] = [];
  (globalThis as any).__host = {
    invoke: async () => "",
    setInputListeners: (next: string[][]) => { routes = next; },
  };
  const info = { key: "receiver" } as HidInterfaceInfo;
  const mouse = new TauriHidDevice(info);
  mouse.inputProtocol = "hidpp";
  const keyboard = new TauriHidDevice({ ...info, key: "receiver/keyboard", receiverKey: info.key });
  const received: string[] = [];
  const onMouse = () => received.push("mouse");
  keyboard.addEventListener("inputreport", () => received.push("keyboard"));
  await mouse.open();
  assert.deepEqual(routes, []);
  mouse.addEventListener("inputreport", onMouse);
  await keyboard.open();
  assert.deepEqual(routes, [["receiver", "hidpp"], ["receiver", "all"]]);
  const dispatch = (globalThis as any).__dispatchInputReport;
  dispatch("other", 0x10, new Uint8Array());
  dispatch("receiver", 0x10, new Uint8Array());
  assert.deepEqual(received, ["mouse", "keyboard"]);
  mouse.removeEventListener("inputreport", onMouse);
  assert.deepEqual(routes, [["receiver", "all"]]);
  await keyboard.close();
  assert.deepEqual(routes, []);
  await mouse.close();
});
