export { containedVideoRect, mapClientPointToRemote } from "./viewport.ts";
export { ControlKey } from "./scancodes.ts";
import { CODE_TO_CONTROL_KEY, ControlKey, lookupPlatformCode } from "./scancodes.ts";

export const MOUSE_TYPE_MOVE = 0;
export const MOUSE_TYPE_DOWN = 1;
export const MOUSE_TYPE_UP = 2;
export const MOUSE_TYPE_WHEEL = 3;

export const MOUSE_BUTTON_LEFT = 1;
export const MOUSE_BUTTON_RIGHT = 2;
export const MOUSE_BUTTON_MIDDLE = 4;
export const MOUSE_BUTTON_BACK = 8;
export const MOUSE_BUTTON_FORWARD = 16;

export type KeyboardInputMode = "map" | "text";
export type TargetPlatform = "windows" | "macos" | "linux";

export interface MouseCmdPayload {
  type: "mouse";
  mask: number;
  x: number;
  y: number;
  modifiers?: number[];
}

export interface KeyCmdPayload {
  type: "key";
  down?: boolean;
  press?: boolean;
  control_key?: number;
  chr?: number;
  unicode?: number;
  seq?: string;
  modifiers?: number[];
  /** 0=Legacy, 1=Map (physical hardware scancodes), 2=Translate */
  mode?: number;
}

export function normalizeTargetPlatform(platform?: string): TargetPlatform {
  const lower = (platform ?? "").toLowerCase();
  if (lower.includes("mac") || lower.includes("darwin") || lower.includes("osx")) {
    return "macos";
  }
  if (lower.includes("linux") || lower.includes("ubuntu") || lower.includes("debian")) {
    return "linux";
  }
  return "windows";
}

export function mapBrowserMouseButton(button: number): number {
  switch (button) {
    case 0:
      return MOUSE_BUTTON_LEFT;
    case 1:
      return MOUSE_BUTTON_MIDDLE;
    case 2:
      return MOUSE_BUTTON_RIGHT;
    case 3:
      return MOUSE_BUTTON_BACK;
    case 4:
      return MOUSE_BUTTON_FORWARD;
    default:
      return 0;
  }
}

export function isMacBrowser(): boolean {
  if (typeof navigator === "undefined") return false;
  return /Mac|iPhone|iPad|iPod/i.test(navigator.platform || navigator.userAgent);
}

export function isModifierCode(code: string): boolean {
  return (
    code === "ShiftLeft" ||
    code === "ShiftRight" ||
    code === "ControlLeft" ||
    code === "ControlRight" ||
    code === "AltLeft" ||
    code === "AltRight" ||
    code === "MetaLeft" ||
    code === "MetaRight"
  );
}

function maybeSwapCmdCtrlCode(code: string, swap: boolean): string {
  if (!swap) return code;
  if (code === "MetaLeft") return "ControlLeft";
  if (code === "MetaRight") return "ControlRight";
  if (code === "ControlLeft") return "MetaLeft";
  if (code === "ControlRight") return "MetaRight";
  return code;
}

export function extractEventModifiers(
  e: {
    ctrlKey: boolean;
    shiftKey: boolean;
    altKey: boolean;
    metaKey: boolean;
    getModifierState?: (key: "CapsLock" | "NumLock" | "AltGraph") => boolean;
  },
  swapCmdCtrl = false,
): number[] {
  const mods: number[] = [];
  const altGraph = typeof e.getModifierState === "function" && e.getModifierState("AltGraph");
  const ctrlPressed = swapCmdCtrl ? e.metaKey : e.ctrlKey;
  const metaPressed = swapCmdCtrl ? e.ctrlKey : e.metaKey;
  // On Windows keyboards, AltGr sets both ctrlKey and altKey simultaneously; emit RAlt cleanly.
  if (altGraph) {
    mods.push(ControlKey.RAlt);
  } else {
    if (ctrlPressed) mods.push(ControlKey.Control);
    if (e.altKey) mods.push(ControlKey.Alt);
  }
  if (e.shiftKey) mods.push(ControlKey.Shift);
  if (metaPressed) mods.push(ControlKey.Meta);
  if (typeof e.getModifierState === "function") {
    if (e.getModifierState("CapsLock")) mods.push(ControlKey.CapsLock);
    if (e.getModifierState("NumLock")) mods.push(ControlKey.NumLock);
  }
  return mods;
}

export function buildMouseMoveCmd(x: number, y: number): MouseCmdPayload {
  return { type: "mouse", mask: MOUSE_TYPE_MOVE, x, y };
}

export function buildMouseButtonCmd(
  browserButton: number,
  down: boolean,
  x: number,
  y: number,
  modifiers: number[],
): MouseCmdPayload | null {
  const btn = mapBrowserMouseButton(browserButton);
  if (!btn) return null;
  const mask = (btn << 3) | (down ? MOUSE_TYPE_DOWN : MOUSE_TYPE_UP);
  return {
    type: "mouse",
    mask,
    x,
    y,
    modifiers: modifiers.length > 0 ? modifiers : undefined,
  };
}

export interface WheelAccumulator {
  x: number;
  y: number;
}

const WHEEL_PX_PER_NOTCH = 100;

export function buildMouseWheelCmd(
  deltaX: number,
  deltaY: number,
  deltaMode = 0,
  modifiers: number[] = [],
  accum?: WheelAccumulator,
): MouseCmdPayload | null {
  // Normalize DOM_DELTA_LINE (1) and DOM_DELTA_PAGE (2) to pixel units
  const unitScale = deltaMode === 1 ? 40 : deltaMode === 2 ? 400 : 1;
  const pxX = deltaX * unitScale;
  const pxY = deltaY * unitScale;

  let stepX = 0;
  let stepY = 0;

  if (accum) {
    // Reset fractional remainder if scroll direction reversed
    if ((pxX > 0 && accum.x < 0) || (pxX < 0 && accum.x > 0)) accum.x = 0;
    if ((pxY > 0 && accum.y < 0) || (pxY < 0 && accum.y > 0)) accum.y = 0;

    accum.x += pxX;
    accum.y += pxY;

    // RustDesk wire protocol: positive y scrolls up, positive x scrolls left (negated DOM deltas)
    const rawNotchesX = Math.trunc(-accum.x / WHEEL_PX_PER_NOTCH);
    const rawNotchesY = Math.trunc(-accum.y / WHEEL_PX_PER_NOTCH);
    if (rawNotchesX !== 0) {
      accum.x += rawNotchesX * WHEEL_PX_PER_NOTCH;
      stepX = Math.max(-6, Math.min(6, rawNotchesX));
    }
    if (rawNotchesY !== 0) {
      accum.y += rawNotchesY * WHEEL_PX_PER_NOTCH;
      stepY = Math.max(-6, Math.min(6, rawNotchesY));
    }
  } else {
    stepY =
      pxY === 0
        ? 0
        : Math.max(-6, Math.min(6, Math.round(-pxY / WHEEL_PX_PER_NOTCH) || (pxY > 0 ? -1 : 1)));
    stepX =
      pxX === 0
        ? 0
        : Math.max(-6, Math.min(6, Math.round(-pxX / WHEEL_PX_PER_NOTCH) || (pxX > 0 ? -1 : 1)));
  }

  if (stepX === 0 && stepY === 0) return null;
  return {
    type: "mouse",
    mask: MOUSE_TYPE_WHEEL,
    x: stepX,
    y: stepY,
    modifiers: modifiers.length > 0 ? modifiers : undefined,
  };
}

/**
 * Translate keydown only. Keyup releases the stored command via releaseKey.
 *
 * - **`map` mode (default, `KeyboardMode::Map = 1`)**: sends native hardware scancodes
 *   for the target platform (Windows AT Set 1 / Linux X11 / macOS kVK) so typing,
 *   key repeat, hotkeys, terminals, and remote OS IME behave 100% natively without
 *   local browser IME conflict.
 * - **`text` mode (`KeyboardMode::Legacy = 0`)**: sends local IME composed strings
 *   via `seq` and translated characters via `chr`/`unicode` for remote hosts without
 *   a local IME installed.
 */
export function buildKeyDownCmd(
  e: KeyboardEvent,
  inputMode: KeyboardInputMode,
  platform: TargetPlatform,
  swapCmdCtrl = false,
): KeyCmdPayload | null {
  const mappedCode = maybeSwapCmdCtrlCode(e.code, swapCmdCtrl);
  if (inputMode === "map") {
    const hwCode = lookupPlatformCode(mappedCode, platform);
    if (hwCode !== undefined) {
      const lockMods: number[] = [];
      if (e.getModifierState("CapsLock")) lockMods.push(ControlKey.CapsLock);
      if (e.getModifierState("NumLock")) lockMods.push(ControlKey.NumLock);
      return {
        type: "key",
        down: true,
        chr: hwCode,
        modifiers: lockMods.length > 0 ? lockMods : undefined,
        mode: 1, // KeyboardMode::Map
      };
    }
    // Fall back to ControlKey if an uncommon key isn't in hardware map
    const fallbackCk = CODE_TO_CONTROL_KEY[mappedCode];
    if (fallbackCk !== undefined) {
      return {
        type: "key",
        down: true,
        control_key: fallbackCk,
        mode: 0,
      };
    }
    return null;
  }

  // `text` mode (Local IME / translated character input)
  if (e.isComposing || e.key === "Process" || e.keyCode === 229) {
    return null;
  }

  const mods = extractEventModifiers(e, swapCmdCtrl);
  const ck = CODE_TO_CONTROL_KEY[mappedCode];
  if (ck !== undefined) {
    const filteredMods = mods.filter((m) => m !== ck);
    return {
      type: "key",
      down: true,
      control_key: ck,
      modifiers: filteredMods.length > 0 ? filteredMods : undefined,
      mode: 0,
    };
  }

  const hasHotkey = e.ctrlKey || e.altKey || e.metaKey;
  // When Ctrl/Alt/Meta is held, resolve physical Key/Digit codes first so macOS Option+key
  // and non-Latin keyboard layouts still trigger standard hotkeys cleanly.
  if (hasHotkey) {
    if (mappedCode.startsWith("Key") && mappedCode.length === 4) {
      const ch = mappedCode.charAt(3).toLowerCase().charCodeAt(0);
      return {
        type: "key",
        down: true,
        chr: ch,
        modifiers: mods.length > 0 ? mods : undefined,
        mode: 0,
      };
    }
    if (mappedCode.startsWith("Digit") && mappedCode.length === 6) {
      const ch = mappedCode.charAt(5).charCodeAt(0);
      return {
        type: "key",
        down: true,
        chr: ch,
        modifiers: mods.length > 0 ? mods : undefined,
        mode: 0,
      };
    }
  }

  if (e.key && e.key.length === 1) {
    const code = e.key.charCodeAt(0);
    if (code >= 0x20 && code <= 0x7e) {
      // The translated character already reflects Shift.
      const charMods = hasHotkey
        ? mods
        : mods.filter((m) => m !== ControlKey.Shift && m !== ControlKey.RShift);
      return {
        type: "key",
        down: true,
        chr: code,
        modifiers: charMods.length > 0 ? charMods : undefined,
        mode: 0,
      };
    }
    return { type: "key", press: true, unicode: code, mode: 0 };
  }

  if (mappedCode.startsWith("Key") && mappedCode.length === 4) {
    const ch = mappedCode.charAt(3).toLowerCase().charCodeAt(0);
    return {
      type: "key",
      down: true,
      chr: ch,
      modifiers: mods.length > 0 ? mods : undefined,
      mode: 0,
    };
  }
  if (mappedCode.startsWith("Digit") && mappedCode.length === 6) {
    const ch = mappedCode.charAt(5).charCodeAt(0);
    return {
      type: "key",
      down: true,
      chr: ch,
      modifiers: mods.length > 0 ? mods : undefined,
      mode: 0,
    };
  }

  return null;
}

/** Release the exact scancode or character that was pressed, even if the
 * keyboard layout or active modifiers have changed since keydown. */
export function releaseKey(down: KeyCmdPayload): KeyCmdPayload {
  return { ...down, down: false, modifiers: down.mode === 1 ? down.modifiers : undefined };
}

export function buildTextSequenceCmd(text: string): KeyCmdPayload | null {
  if (!text) return null;
  return {
    type: "key",
    press: true,
    seq: text,
    mode: 0,
  };
}

export type RemoteShortcutId =
  | "ctrl_alt_del"
  | "win"
  | "alt_tab"
  | "ctrl_shift_esc"
  | "lock_screen"
  | "cmd_space"
  | "cmd_tab"
  | "cmd_opt_esc";

export function buildShortcutSequence(id: RemoteShortcutId): KeyCmdPayload[] {
  switch (id) {
    case "ctrl_alt_del":
      return [{ type: "key", press: true, control_key: ControlKey.CtrlAltDel, mode: 0 }];
    case "lock_screen":
      return [{ type: "key", press: true, control_key: ControlKey.LockScreen, mode: 0 }];
    case "win":
      return [
        { type: "key", down: true, control_key: ControlKey.Meta, mode: 0 },
        { type: "key", down: false, control_key: ControlKey.Meta, mode: 0 },
      ];
    case "alt_tab":
      return [
        { type: "key", down: true, control_key: ControlKey.Alt, mode: 0 },
        {
          type: "key",
          down: true,
          control_key: ControlKey.Tab,
          modifiers: [ControlKey.Alt],
          mode: 0,
        },
        {
          type: "key",
          down: false,
          control_key: ControlKey.Tab,
          modifiers: [ControlKey.Alt],
          mode: 0,
        },
        { type: "key", down: false, control_key: ControlKey.Alt, mode: 0 },
      ];
    case "ctrl_shift_esc":
      return [
        { type: "key", down: true, control_key: ControlKey.Control, mode: 0 },
        { type: "key", down: true, control_key: ControlKey.Shift, mode: 0 },
        {
          type: "key",
          down: true,
          control_key: ControlKey.Escape,
          modifiers: [ControlKey.Control, ControlKey.Shift],
          mode: 0,
        },
        {
          type: "key",
          down: false,
          control_key: ControlKey.Escape,
          modifiers: [ControlKey.Control, ControlKey.Shift],
          mode: 0,
        },
        { type: "key", down: false, control_key: ControlKey.Shift, mode: 0 },
        { type: "key", down: false, control_key: ControlKey.Control, mode: 0 },
      ];
    case "cmd_space":
      return [
        { type: "key", down: true, control_key: ControlKey.Meta, mode: 0 },
        {
          type: "key",
          down: true,
          control_key: ControlKey.Space,
          modifiers: [ControlKey.Meta],
          mode: 0,
        },
        {
          type: "key",
          down: false,
          control_key: ControlKey.Space,
          modifiers: [ControlKey.Meta],
          mode: 0,
        },
        { type: "key", down: false, control_key: ControlKey.Meta, mode: 0 },
      ];
    case "cmd_tab":
      return [
        { type: "key", down: true, control_key: ControlKey.Meta, mode: 0 },
        {
          type: "key",
          down: true,
          control_key: ControlKey.Tab,
          modifiers: [ControlKey.Meta],
          mode: 0,
        },
        {
          type: "key",
          down: false,
          control_key: ControlKey.Tab,
          modifiers: [ControlKey.Meta],
          mode: 0,
        },
        { type: "key", down: false, control_key: ControlKey.Meta, mode: 0 },
      ];
    case "cmd_opt_esc":
      return [
        { type: "key", down: true, control_key: ControlKey.Meta, mode: 0 },
        { type: "key", down: true, control_key: ControlKey.Alt, mode: 0 },
        {
          type: "key",
          down: true,
          control_key: ControlKey.Escape,
          modifiers: [ControlKey.Meta, ControlKey.Alt],
          mode: 0,
        },
        {
          type: "key",
          down: false,
          control_key: ControlKey.Escape,
          modifiers: [ControlKey.Meta, ControlKey.Alt],
          mode: 0,
        },
        { type: "key", down: false, control_key: ControlKey.Alt, mode: 0 },
        { type: "key", down: false, control_key: ControlKey.Meta, mode: 0 },
      ];
  }
}

export function buildReleaseAllModifiers(): KeyCmdPayload[] {
  return [
    ControlKey.Control,
    ControlKey.RControl,
    ControlKey.Shift,
    ControlKey.RShift,
    ControlKey.Alt,
    ControlKey.RAlt,
    ControlKey.Meta,
    ControlKey.RWin,
  ].map((ck) => ({ type: "key", down: false, control_key: ck, mode: 0 }));
}
