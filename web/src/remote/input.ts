import type { RemoteDisplayInfo } from "../api/remote";

/**
 * Clean-room RustDesk wire ControlKey enum values.
 */
export const ControlKey = {
  Alt: 1,
  Backspace: 2,
  CapsLock: 3,
  Control: 4,
  Delete: 5,
  DownArrow: 6,
  End: 7,
  Escape: 8,
  F1: 9,
  F10: 10,
  F11: 11,
  F12: 12,
  F2: 13,
  F3: 14,
  F4: 15,
  F5: 16,
  F6: 17,
  F7: 18,
  F8: 19,
  F9: 20,
  Home: 21,
  LeftArrow: 22,
  Meta: 23,
  PageDown: 25,
  PageUp: 26,
  Return: 27,
  RightArrow: 28,
  Shift: 29,
  Space: 30,
  Tab: 31,
  UpArrow: 32,
  Numpad0: 33,
  Numpad1: 34,
  Numpad2: 35,
  Numpad3: 36,
  Numpad4: 37,
  Numpad5: 38,
  Numpad6: 39,
  Numpad7: 40,
  Numpad8: 41,
  Numpad9: 42,
  Pause: 46,
  Snapshot: 57,
  Insert: 58,
  Scroll: 62,
  NumLock: 63,
  RWin: 64,
  Apps: 65,
  Multiply: 66,
  Add: 67,
  Subtract: 68,
  Decimal: 69,
  Divide: 70,
  NumpadEnter: 72,
  RShift: 73,
  RControl: 74,
  RAlt: 75,
  CtrlAltDel: 100,
  LockScreen: 101,
} as const;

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

// =============================================================================
// Physical hardware scancode / keycode tables for KeyboardMode::Map (mode = 1)
// W3C KeyboardEvent.code -> Target OS native hardware keycode
// =============================================================================

/** IBM PC/AT Set 1 Scan Codes (extended keys carry 0xE000 prefix) for Windows peers */
const WIN_SCANCODE_MAP: Record<string, number> = {
  Escape: 0x0001,
  Digit1: 0x0002,
  Digit2: 0x0003,
  Digit3: 0x0004,
  Digit4: 0x0005,
  Digit5: 0x0006,
  Digit6: 0x0007,
  Digit7: 0x0008,
  Digit8: 0x0009,
  Digit9: 0x000a,
  Digit0: 0x000b,
  Minus: 0x000c,
  Equal: 0x000d,
  Backspace: 0x000e,
  Tab: 0x000f,
  KeyQ: 0x0010,
  KeyW: 0x0011,
  KeyE: 0x0012,
  KeyR: 0x0013,
  KeyT: 0x0014,
  KeyY: 0x0015,
  KeyU: 0x0016,
  KeyI: 0x0017,
  KeyO: 0x0018,
  KeyP: 0x0019,
  BracketLeft: 0x001a,
  BracketRight: 0x001b,
  Enter: 0x001c,
  ControlLeft: 0x001d,
  KeyA: 0x001e,
  KeyS: 0x001f,
  KeyD: 0x0020,
  KeyF: 0x0021,
  KeyG: 0x0022,
  KeyH: 0x0023,
  KeyJ: 0x0024,
  KeyK: 0x0025,
  KeyL: 0x0026,
  Semicolon: 0x0027,
  Quote: 0x0028,
  Backquote: 0x0029,
  ShiftLeft: 0x002a,
  Backslash: 0x002b,
  KeyZ: 0x002c,
  KeyX: 0x002d,
  KeyC: 0x002e,
  KeyV: 0x002f,
  KeyB: 0x0030,
  KeyN: 0x0031,
  KeyM: 0x0032,
  Comma: 0x0033,
  Period: 0x0034,
  Slash: 0x0035,
  ShiftRight: 0x0036,
  NumpadMultiply: 0x0037,
  AltLeft: 0x0038,
  Space: 0x0039,
  CapsLock: 0x003a,
  F1: 0x003b,
  F2: 0x003c,
  F3: 0x003d,
  F4: 0x003e,
  F5: 0x003f,
  F6: 0x0040,
  F7: 0x0041,
  F8: 0x0042,
  F9: 0x0043,
  F10: 0x0044,
  NumLock: 0x0045,
  ScrollLock: 0x0046,
  Numpad7: 0x0047,
  Numpad8: 0x0048,
  Numpad9: 0x0049,
  NumpadSubtract: 0x004a,
  Numpad4: 0x004b,
  Numpad5: 0x004c,
  Numpad6: 0x004d,
  NumpadAdd: 0x004e,
  Numpad1: 0x004f,
  Numpad2: 0x0050,
  Numpad3: 0x0051,
  Numpad0: 0x0052,
  NumpadDecimal: 0x0053,
  IntlBackslash: 0x0056,
  F11: 0x0057,
  F12: 0x0058,
  // Extended Set 1 scan codes (0xE0 prefix)
  NumpadEnter: 0xe01c,
  ControlRight: 0xe01d,
  NumpadDivide: 0xe035,
  PrintScreen: 0xe037,
  AltRight: 0xe038,
  Home: 0xe047,
  ArrowUp: 0xe048,
  PageUp: 0xe049,
  ArrowLeft: 0xe04b,
  ArrowRight: 0xe04d,
  End: 0xe04f,
  ArrowDown: 0xe050,
  PageDown: 0xe051,
  Insert: 0xe052,
  Delete: 0xe053,
  MetaLeft: 0xe05b,
  MetaRight: 0xe05c,
  ContextMenu: 0xe05d,
};

/** X11 / Xorg evdev keycodes (Linux evdev code + 8) for Linux peers */
const LINUX_X11_KEYCODE_MAP: Record<string, number> = {
  Escape: 9,
  Digit1: 10,
  Digit2: 11,
  Digit3: 12,
  Digit4: 13,
  Digit5: 14,
  Digit6: 15,
  Digit7: 16,
  Digit8: 17,
  Digit9: 18,
  Digit0: 19,
  Minus: 20,
  Equal: 21,
  Backspace: 22,
  Tab: 23,
  KeyQ: 24,
  KeyW: 25,
  KeyE: 26,
  KeyR: 27,
  KeyT: 28,
  KeyY: 29,
  KeyU: 30,
  KeyI: 31,
  KeyO: 32,
  KeyP: 33,
  BracketLeft: 34,
  BracketRight: 35,
  Enter: 36,
  ControlLeft: 37,
  KeyA: 38,
  KeyS: 39,
  KeyD: 40,
  KeyF: 41,
  KeyG: 42,
  KeyH: 43,
  KeyJ: 44,
  KeyK: 45,
  KeyL: 46,
  Semicolon: 47,
  Quote: 48,
  Backquote: 49,
  ShiftLeft: 50,
  Backslash: 51,
  KeyZ: 52,
  KeyX: 53,
  KeyC: 54,
  KeyV: 55,
  KeyB: 56,
  KeyN: 57,
  KeyM: 58,
  Comma: 59,
  Period: 60,
  Slash: 61,
  ShiftRight: 62,
  NumpadMultiply: 63,
  AltLeft: 64,
  Space: 65,
  CapsLock: 66,
  F1: 67,
  F2: 68,
  F3: 69,
  F4: 70,
  F5: 71,
  F6: 72,
  F7: 73,
  F8: 74,
  F9: 75,
  F10: 76,
  NumLock: 77,
  ScrollLock: 78,
  Numpad7: 79,
  Numpad8: 80,
  Numpad9: 81,
  NumpadSubtract: 82,
  Numpad4: 83,
  Numpad5: 84,
  Numpad6: 85,
  NumpadAdd: 86,
  Numpad1: 87,
  Numpad2: 88,
  Numpad3: 89,
  Numpad0: 90,
  NumpadDecimal: 91,
  IntlBackslash: 94,
  F11: 95,
  F12: 96,
  NumpadEnter: 104,
  ControlRight: 105,
  NumpadDivide: 106,
  PrintScreen: 107,
  AltRight: 108,
  Home: 110,
  ArrowUp: 111,
  PageUp: 112,
  ArrowLeft: 113,
  ArrowRight: 114,
  End: 115,
  ArrowDown: 116,
  PageDown: 117,
  Insert: 118,
  Delete: 119,
  Pause: 127,
  MetaLeft: 133,
  MetaRight: 134,
  ContextMenu: 135,
};

/** macOS Carbon kVK_* hardware virtual keycodes */
const MACOS_KEYCODE_MAP: Record<string, number> = {
  KeyA: 0x00,
  KeyS: 0x01,
  KeyD: 0x02,
  KeyF: 0x03,
  KeyH: 0x04,
  KeyG: 0x05,
  KeyZ: 0x06,
  KeyX: 0x07,
  KeyC: 0x08,
  KeyV: 0x09,
  IntlBackslash: 0x0a,
  KeyB: 0x0b,
  KeyQ: 0x0c,
  KeyW: 0x0d,
  KeyE: 0x0e,
  KeyR: 0x0f,
  KeyY: 0x10,
  KeyT: 0x11,
  Digit1: 0x12,
  Digit2: 0x13,
  Digit3: 0x14,
  Digit4: 0x15,
  Digit6: 0x16,
  Digit5: 0x17,
  Equal: 0x18,
  Digit9: 0x19,
  Digit7: 0x1a,
  Minus: 0x1b,
  Digit8: 0x1c,
  Digit0: 0x1d,
  BracketRight: 0x1e,
  KeyO: 0x1f,
  KeyU: 0x20,
  BracketLeft: 0x21,
  KeyI: 0x22,
  KeyP: 0x23,
  Enter: 0x24,
  KeyL: 0x25,
  KeyJ: 0x26,
  Quote: 0x27,
  KeyK: 0x28,
  Semicolon: 0x29,
  Backslash: 0x2a,
  Comma: 0x2b,
  Slash: 0x2c,
  KeyN: 0x2d,
  KeyM: 0x2e,
  Period: 0x2f,
  Tab: 0x30,
  Space: 0x31,
  Backquote: 0x32,
  Backspace: 0x33,
  Escape: 0x35,
  MetaRight: 0x36,
  MetaLeft: 0x37,
  ShiftLeft: 0x38,
  CapsLock: 0x39,
  AltLeft: 0x3a,
  ControlLeft: 0x3b,
  ShiftRight: 0x3c,
  AltRight: 0x3d,
  ControlRight: 0x3e,
  NumpadDecimal: 0x41,
  NumpadMultiply: 0x43,
  NumpadAdd: 0x45,
  NumLock: 0x47,
  NumpadDivide: 0x4b,
  NumpadEnter: 0x4c,
  NumpadSubtract: 0x4e,
  Numpad0: 0x52,
  Numpad1: 0x53,
  Numpad2: 0x54,
  Numpad3: 0x55,
  Numpad4: 0x56,
  Numpad5: 0x57,
  Numpad6: 0x58,
  Numpad7: 0x59,
  Numpad8: 0x5b,
  Numpad9: 0x5c,
  F5: 0x60,
  F6: 0x61,
  F7: 0x62,
  F3: 0x63,
  F8: 0x64,
  F9: 0x65,
  F11: 0x67,
  F10: 0x6d,
  F12: 0x6f,
  Insert: 0x72,
  Home: 0x73,
  PageUp: 0x74,
  Delete: 0x75,
  F4: 0x76,
  End: 0x77,
  F2: 0x78,
  PageDown: 0x79,
  F1: 0x7a,
  ArrowLeft: 0x7b,
  ArrowRight: 0x7c,
  ArrowDown: 0x7d,
  ArrowUp: 0x7e,
};

function lookupPlatformCode(code: string, platform: TargetPlatform): number | undefined {
  switch (platform) {
    case "macos":
      return MACOS_KEYCODE_MAP[code];
    case "linux":
      return LINUX_X11_KEYCODE_MAP[code];
    default:
      return WIN_SCANCODE_MAP[code];
  }
}

const CODE_TO_CONTROL_KEY: Record<string, number> = {
  AltLeft: ControlKey.Alt,
  AltRight: ControlKey.RAlt,
  Backspace: ControlKey.Backspace,
  CapsLock: ControlKey.CapsLock,
  ControlLeft: ControlKey.Control,
  ControlRight: ControlKey.RControl,
  Delete: ControlKey.Delete,
  ArrowDown: ControlKey.DownArrow,
  End: ControlKey.End,
  Escape: ControlKey.Escape,
  F1: ControlKey.F1,
  F2: ControlKey.F2,
  F3: ControlKey.F3,
  F4: ControlKey.F4,
  F5: ControlKey.F5,
  F6: ControlKey.F6,
  F7: ControlKey.F7,
  F8: ControlKey.F8,
  F9: ControlKey.F9,
  F10: ControlKey.F10,
  F11: ControlKey.F11,
  F12: ControlKey.F12,
  Home: ControlKey.Home,
  ArrowLeft: ControlKey.LeftArrow,
  MetaLeft: ControlKey.Meta,
  MetaRight: ControlKey.RWin,
  PageDown: ControlKey.PageDown,
  PageUp: ControlKey.PageUp,
  Enter: ControlKey.Return,
  ArrowRight: ControlKey.RightArrow,
  ShiftLeft: ControlKey.Shift,
  ShiftRight: ControlKey.RShift,
  Space: ControlKey.Space,
  Tab: ControlKey.Tab,
  ArrowUp: ControlKey.UpArrow,
  Pause: ControlKey.Pause,
  PrintScreen: ControlKey.Snapshot,
  Insert: ControlKey.Insert,
  ScrollLock: ControlKey.Scroll,
  NumLock: ControlKey.NumLock,
  ContextMenu: ControlKey.Apps,
  Numpad0: ControlKey.Numpad0,
  Numpad1: ControlKey.Numpad1,
  Numpad2: ControlKey.Numpad2,
  Numpad3: ControlKey.Numpad3,
  Numpad4: ControlKey.Numpad4,
  Numpad5: ControlKey.Numpad5,
  Numpad6: ControlKey.Numpad6,
  Numpad7: ControlKey.Numpad7,
  Numpad8: ControlKey.Numpad8,
  Numpad9: ControlKey.Numpad9,
  NumpadMultiply: ControlKey.Multiply,
  NumpadAdd: ControlKey.Add,
  NumpadSubtract: ControlKey.Subtract,
  NumpadDecimal: ControlKey.Decimal,
  NumpadDivide: ControlKey.Divide,
  NumpadEnter: ControlKey.NumpadEnter,
};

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

/**
 * Maps browser client pointer coordinates onto the remote virtual desktop space,
 * using the decoded video aspect ratio for letterbox calculation and the logical
 * display dimensions (`display.width`, `display.height`) + origin (`display.x`, `display.y`)
 * for target coordinate scaling.
 */
export function mapClientPointToRemote(
  clientX: number,
  clientY: number,
  surfaceRect: DOMRect,
  videoWidth: number,
  videoHeight: number,
  display?: RemoteDisplayInfo,
): { x: number; y: number } | null {
  const aspectW = videoWidth || display?.width || 0;
  const aspectH = videoHeight || display?.height || 0;
  const targetW = display && display.width > 0 ? display.width : aspectW;
  const targetH = display && display.height > 0 ? display.height : aspectH;
  if (
    aspectW <= 0 ||
    aspectH <= 0 ||
    targetW <= 0 ||
    targetH <= 0 ||
    surfaceRect.width <= 0 ||
    surfaceRect.height <= 0
  ) {
    return null;
  }

  // Compute rendered video box inside the element (handles object-contain letterboxing)
  const elemRatio = surfaceRect.width / surfaceRect.height;
  const videoRatio = aspectW / aspectH;
  let drawW = surfaceRect.width;
  let drawH = surfaceRect.height;
  let offsetX = 0;
  let offsetY = 0;

  if (Math.abs(elemRatio - videoRatio) > 0.002) {
    if (elemRatio > videoRatio) {
      drawW = surfaceRect.height * videoRatio;
      offsetX = (surfaceRect.width - drawW) / 2;
    } else {
      drawH = surfaceRect.width / videoRatio;
      offsetY = (surfaceRect.height - drawH) / 2;
    }
  }

  const relX = (clientX - surfaceRect.left - offsetX) / drawW;
  const relY = (clientY - surfaceRect.top - offsetY) / drawH;
  const clampedX = Math.max(0, Math.min(1, relX));
  const clampedY = Math.max(0, Math.min(1, relY));

  const originX = display?.x ?? 0;
  const originY = display?.y ?? 0;

  return {
    x: originX + Math.round(clampedX * (targetW - 1)),
    y: originY + Math.round(clampedY * (targetH - 1)),
  };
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
 * Translates a browser `KeyboardEvent` into a RustDesk `KeyEvent` command:
 *
 * - **`map` mode (default, `KeyboardMode::Map = 1`)**: sends native hardware scancodes
 *   for the target platform (Windows AT Set 1 / Linux X11 / macOS kVK) so typing,
 *   key repeat, hotkeys, terminals, and remote OS IME behave 100% natively without
 *   local browser IME conflict.
 * - **`text` mode (`KeyboardMode::Legacy = 0`)**: sends local IME composed strings
 *   via `seq` and translated characters via `chr`/`unicode` for remote hosts without
 *   a local IME installed.
 */
export function buildKeyEventCmd(
  e: KeyboardEvent,
  down: boolean,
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
        down,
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
        down,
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
      down,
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
        down,
        chr: ch,
        modifiers: mods.length > 0 ? mods : undefined,
        mode: 0,
      };
    }
    if (mappedCode.startsWith("Digit") && mappedCode.length === 6) {
      const ch = mappedCode.charAt(5).charCodeAt(0);
      return {
        type: "key",
        down,
        chr: ch,
        modifiers: mods.length > 0 ? mods : undefined,
        mode: 0,
      };
    }
  }

  if (e.key && e.key.length === 1) {
    const code = e.key.charCodeAt(0);
    if (code >= 0x20 && code <= 0x7e) {
      // In text mode on Windows/macOS, only send normal printable chars on keydown
      // without Shift held in modifiers (the char itself already reflects Shift).
      const charMods = hasHotkey
        ? mods
        : mods.filter((m) => m !== ControlKey.Shift && m !== ControlKey.RShift);
      if (!hasHotkey && !down) {
        return null;
      }
      return {
        type: "key",
        down,
        chr: code,
        modifiers: charMods.length > 0 ? charMods : undefined,
        mode: 0,
      };
    }
    if (down) {
      const cp = e.key.codePointAt(0);
      if (cp !== undefined) {
        return {
          type: "key",
          press: true,
          unicode: cp,
          mode: 0,
        };
      }
    }
    return null;
  }

  if (mappedCode.startsWith("Key") && mappedCode.length === 4) {
    const ch = mappedCode.charAt(3).toLowerCase().charCodeAt(0);
    return {
      type: "key",
      down,
      chr: ch,
      modifiers: mods.length > 0 ? mods : undefined,
      mode: 0,
    };
  }
  if (mappedCode.startsWith("Digit") && mappedCode.length === 6) {
    const ch = mappedCode.charAt(5).charCodeAt(0);
    return {
      type: "key",
      down,
      chr: ch,
      modifiers: mods.length > 0 ? mods : undefined,
      mode: 0,
    };
  }

  return null;
}

export function buildReleasePressedCodes(
  codes: Iterable<string>,
  platform: TargetPlatform,
  inputMode: KeyboardInputMode = "map",
  swapCmdCtrl = false,
): KeyCmdPayload[] {
  const out: KeyCmdPayload[] = [];
  for (const rawCode of codes) {
    const code = maybeSwapCmdCtrlCode(rawCode, swapCmdCtrl);
    if (inputMode === "map") {
      const hwCode = lookupPlatformCode(code, platform);
      if (hwCode !== undefined) {
        out.push({ type: "key", down: false, chr: hwCode, mode: 1 });
        continue;
      }
    }
    const ck = CODE_TO_CONTROL_KEY[code];
    if (ck !== undefined) {
      out.push({ type: "key", down: false, control_key: ck, mode: 0 });
    } else if (code.startsWith("Key") && code.length === 4) {
      out.push({
        type: "key",
        down: false,
        chr: code.charAt(3).toLowerCase().charCodeAt(0),
        mode: 0,
      });
    } else if (code.startsWith("Digit") && code.length === 6) {
      out.push({
        type: "key",
        down: false,
        chr: code.charAt(5).charCodeAt(0),
        mode: 0,
      });
    }
  }
  return out;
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
