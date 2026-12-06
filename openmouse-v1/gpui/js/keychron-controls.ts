// Keychron mouse and receiver settings.
import { KEYCHRON_RECEIVER_KEYS } from '@openmouse/protocol/keychron';
import { callClientMethod } from './generic-write';
import type { Control, Section } from './controls';
import type { HidInterfaceInfo } from './native-hid/tauri-hid-device';

export function keychronControls(s: any): { receiver: Section[]; performance: Section[]; advanced: Section[] } {
  const receiver: Section[] = [], performance: Section[] = [], advanced: Section[] = [];
  const r = s.keychronReceiver;
  if (r) {
    receiver.push({ title: r.name, controls: [
      { id: 'keychron.info.firmware', label: 'Receiver firmware', kind: 'info', current: r.firmware },
      ...Object.entries(r.buttonMappings).map(([button, action]): Control => ({
        id: `keychron.button/${button}`, label: button, kind: 'choice', current: String(action),
        options: [...new Set([...r.buttonOptions, ...KEYCHRON_RECEIVER_KEYS.map(([key]) => `Keyboard: ${key}`), String(action)])].map(value => ({ value, label: value })),
      })),
    ] });
    const l = r.lighting;
    const controls: Control[] = [];
    const choice = (field: string, label: string, values: any[]) => {
      if (l[field] == null || !values?.length) return;
      controls.push({ id: `keychron.light/${field}`, label, kind: 'choice', current: l[field], options: values.map(value => ({ value, label: field === 'brightness' ? `${value}%` : String(value) })) });
    };
    choice('mode', 'Lighting effect', l.modes);
    choice('brightness', 'Brightness', l.brightnessLevels);
    choice('speed', 'Effect speed', l.speeds);
    // Any colour: the app shows a picker for it.
    if (l.color && l.colorModes.includes(l.mode)) controls.push({ id: 'keychron.light/color', label: 'Colour', kind: 'info', current: l.color });
    receiver.push({ title: 'Receiver lighting', controls });
  }
  const pairing = s.keychronMouse?.pairing;
  if (pairing) advanced.push({ title: 'Pairing shortcut', controls: [
    ...['Left button', 'Middle button', 'Right button', 'Forward', 'Back'].map((label, i): Control => ({
      id: `keychron.pair/${i}`, label, description: 'Hold one to three selected buttons to pair.', kind: 'toggle', current: !!(pairing.mask & (1 << i)),
    })),
    { id: 'keychron.hold', label: 'Hold time', kind: 'number', min: 1, max: 15, unit: 's', current: pairing.holdTime },
  ] });
  const d = s.keychronMouse?.dynamicDpi;
  if (d) performance.push({ title: 'Dynamic sensitivity', controls: [
    { id: 'keychron.dynamic/enabled', label: 'Dynamic sensitivity', kind: 'toggle', current: d.enabled },
    { id: 'keychron.dynamic/mode', label: 'Curve', kind: 'choice', current: d.mode, options: ['Custom', 'Classic', 'Natural', 'Jump'].map((label, value) => ({ value, label })) },
    ...d.points.flatMap((p: any, i: number): Control[] => [
      { id: `keychron.point/${i}/speed`, label: `Point ${i + 1} speed`, kind: 'number', min: 0, max: 200, unit: 'IPS', current: p.speed, disabled: d.mode !== 0 },
      { id: `keychron.point/${i}/gain`, label: `Point ${i + 1} gain`, kind: 'number', min: 0, max: 3.5, step: 0.0625, decimals: 4, current: p.gain / 16, disabled: d.mode !== 0 },
    ]),
  ] });
  if (s.keychronMouse?.factoryReset) advanced.push({ title: 'Factory reset', controls: [
    { id: 'keychron.factoryReset', label: 'Reset all mouse settings', description: 'Returns the mouse to its factory settings.', kind: 'choice', current: null, options: [{ value: 'reset', label: 'Factory reset' }] },
  ] });
  return { receiver, performance, advanced };
}

export async function writeKeychron(info: HidInterfaceInfo, s: any, id: string, value: any) {
  if (id.startsWith('keychron.button/')) {
    const button = id.slice('keychron.button/'.length);
    await callClientMethod(info, 'setKeychronReceiverButton', { button, action: String(value) });
    s.keychronReceiver.buttonMappings[button] = String(value);
  } else if (id.startsWith('keychron.light/')) {
    const lighting = { ...s.keychronReceiver.lighting, [id.split('/')[1]]: value };
    await callClientMethod(info, 'setKeychronReceiverLighting', lighting);
    s.keychronReceiver.lighting = lighting;
  } else if (id.startsWith('keychron.pair/') || id === 'keychron.hold') {
    const p = { ...s.keychronMouse.pairing };
    if (id === 'keychron.hold') p.holdTime = Number(value);
    else p.mask = value ? p.mask | (1 << Number(id.split('/')[1])) : p.mask & ~(1 << Number(id.split('/')[1]));
    const count = p.mask.toString(2).replaceAll('0', '').length;
    if (count < 1 || count > 3) throw new Error('Select one to three buttons for pairing.');
    await callClientMethod(info, 'setKeychronPairingShortcut', p);
    s.keychronMouse.pairing = p;
  } else if (id === 'keychron.curve' || id.startsWith('keychron.dynamic/') || id.startsWith('keychron.point/')) {
    const d = JSON.parse(JSON.stringify(s.keychronMouse.dynamicDpi));
    if (id === 'keychron.curve') {
      // Gain is stored in sixteenths.
      d.points = (value as [number, number][]).map(([speed, gain]) => ({ speed, gain: Math.round(gain * 16) }));
    } else if (id.startsWith('keychron.point/')) {
      const [, index, field] = id.split('/');
      d.points[Number(index)][field] = Number(value) * (field === 'gain' ? 16 : 1);
    } else {
      const field = id.split('/')[1];
      d[field] = value;
      const presets = [null, [[0,16],[40,24],[80,32],[140,44],[200,56]], [[0,16],[20,48],[80,48],[120,48],[200,48]], [[0,16],[14,16],[30,48],[95,48],[200,48]]];
      if (field === 'mode' && Number(value) > 0) d.points = presets[Number(value)]!.map(([speed, gain]) => ({ speed, gain }));
    }
    if (!d.points.every((p: any, i: number) => Number.isInteger(p.speed) && p.speed >= 0 && p.speed <= 200 && Number.isInteger(p.gain) && p.gain >= 0 && p.gain <= 56 && (i === 0 || p.speed > d.points[i - 1].speed))) throw new Error('Curve speeds must increase, between 0 and 200 IPS; gain must be between 0 and 3.5.');
    await callClientMethod(info, 'setKeychronDynamicDpi', d);
    s.keychronMouse.dynamicDpi = d;
  } else if (id === 'keychron.factoryReset') {
    await callClientMethod(info, 'resetKeychronMouse');
  } else throw new Error(`Unknown Keychron control ${id}`);
}
