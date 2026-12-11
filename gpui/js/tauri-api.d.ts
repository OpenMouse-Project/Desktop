/**
 * The two Tauri modules the JS host exposes. `@tauri-apps/api` is not a
 * dependency of this repo — the app injects it at runtime — so `tsc` needs these
 * declarations to type-check `gpui/js` without the package installed.
 */
declare module "@tauri-apps/api/core" {
  export function invoke<T = unknown>(command: string, args?: Record<string, unknown>): Promise<T>;
}

declare module "@tauri-apps/api/event" {
  export interface Event<T> {
    event: string;
    id: number;
    payload: T;
  }
  export type UnlistenFn = () => void;
  export function listen<T>(event: string, handler: (event: Event<T>) => void): Promise<UnlistenFn>;
  export function emit<T>(event: string, payload?: T): Promise<void>;
}
